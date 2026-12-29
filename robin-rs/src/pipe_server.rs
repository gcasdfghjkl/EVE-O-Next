//! Named pipe IPC server (`\\.\pipe\EveoRobin_<MainWindowHandle>`)
//! 100% binary compatible with EVE-O Preview / EVE-O Next Robin protocol.

use crate::audio_mute::{self, audio_log, MAX_MUTED_IDS};
use crate::dx_hook;
use crate::sha256;
use crate::state::{self, FocusType};
use crate::win32::{
    self, DWORD, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, FILE_FLAG_FIRST_PIPE_INSTANCE,
    FILE_FLAG_OVERLAPPED, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, HANDLE, HWND, INVALID_HANDLE_VALUE, OVERLAPPED,
    PIPE_ACCESS_DUPLEX, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT, PSECURITY_DESCRIPTOR,
    SDDL_REVISION_1, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TOKEN_USER_INFO_CLASS,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use core::ffi::c_void;
use core::mem::{size_of, zeroed};
use core::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const PIPE_BUFFER_SIZE: DWORD = 8192;
const CONNECTION_TIMEOUT: Duration = Duration::from_millis(1000);
const MAX_CONSECUTIVE_FAILURES: u32 = 100;

static PIPE_RUNNING: AtomicBool = AtomicBool::new(true);
static INITIAL_PIPE_HANDLE: AtomicIsize = AtomicIsize::new(INVALID_HANDLE_VALUE);
static BUILD_IDENTITY: OnceLock<String> = OnceLock::new();

pub fn build_identity() -> &'static str {
    BUILD_IDENTITY.get_or_init(|| {
        let hash = compute_self_dll_sha256().unwrap_or_else(|| "unavailable".to_string());
        format!("{}-rust-native; SHA256={hash}", env!("CARGO_PKG_VERSION"))
    })
}

fn compute_self_dll_sha256() -> Option<String> {
    unsafe {
        let mut hmod = 0isize;
        let ok = win32::GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            compute_self_dll_sha256 as *const c_void,
            &mut hmod,
        );
        if ok == 0 || hmod == 0 {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let len = win32::GetModuleFileNameW(hmod, buf.as_mut_ptr(), buf.len() as DWORD) as usize;
        if len == 0 || len >= buf.len() {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len]);
        let bytes = std::fs::read(&path).ok()?;
        Some(sha256::sha256_hex_upper(&bytes))
    }
}

fn pipe_name_for_hwnd(hwnd: HWND) -> Vec<u16> {
    win32::to_wide_null(&format!(r"\\.\pipe\EveoRobin_{hwnd}"))
}

/// Build a security descriptor granting FullControl exclusively to the current user SID.
/// Returns `None` if token/SID lookup fails (caller falls back to default ACL).
struct OwnedSecurityDescriptor {
    sd: PSECURITY_DESCRIPTOR,
}

impl OwnedSecurityDescriptor {
    fn for_current_user() -> Option<Self> {
        unsafe {
            let mut token: HANDLE = 0;
            if win32::OpenProcessToken(win32::GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return None;
            }
            let mut needed: DWORD = 0;
            win32::GetTokenInformation(token, TOKEN_USER_INFO_CLASS, null_mut(), 0, &mut needed);
            if needed == 0 {
                win32::CloseHandle(token);
                return None;
            }
            let mut buf = vec![0u8; needed as usize];
            let ok = win32::GetTokenInformation(
                token,
                TOKEN_USER_INFO_CLASS,
                buf.as_mut_ptr() as *mut c_void,
                needed,
                &mut needed,
            );
            win32::CloseHandle(token);
            if ok == 0 {
                return None;
            }
            let token_user = core::ptr::read_unaligned(buf.as_ptr() as *const TOKEN_USER);
            let mut sid_wide: *mut u16 = null_mut();
            if win32::ConvertSidToStringSidW(token_user.User.Sid, &mut sid_wide) == 0
                || sid_wide.is_null()
            {
                return None;
            }
            let mut sid_len = 0usize;
            while *sid_wide.add(sid_len) != 0 {
                sid_len += 1;
            }
            let sid_str = String::from_utf16_lossy(core::slice::from_raw_parts(sid_wide, sid_len));
            win32::LocalFree(sid_wide as *mut c_void);

            let sddl = win32::to_wide_null(&format!("D:(A;;GA;;;{sid_str})"));
            let mut sd: PSECURITY_DESCRIPTOR = null_mut();
            if win32::ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                null_mut(),
            ) == 0
                || sd.is_null()
            {
                return None;
            }
            Some(Self { sd })
        }
    }
}

impl Drop for OwnedSecurityDescriptor {
    fn drop(&mut self) {
        if !self.sd.is_null() {
            unsafe {
                win32::LocalFree(self.sd);
            }
        }
    }
}

fn create_named_pipe(hwnd: HWND, first_instance: bool) -> HANDLE {
    let name = pipe_name_for_hwnd(hwnd);
    let owned_sd = OwnedSecurityDescriptor::for_current_user();
    let sa = owned_sd.as_ref().map(|d| SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as DWORD,
        lpSecurityDescriptor: d.sd,
        bInheritHandle: 0,
    });
    let open_mode = PIPE_ACCESS_DUPLEX
        | FILE_FLAG_OVERLAPPED
        | if first_instance {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT;
    unsafe {
        win32::CreateNamedPipeW(
            name.as_ptr(),
            open_mode,
            pipe_mode,
            1,
            PIPE_BUFFER_SIZE,
            PIPE_BUFFER_SIZE,
            0,
            sa.as_ref().map_or(null(), |s| s as *const _),
        )
    }
}

/// Synchronously create the initial named pipe instance in `Initialize()`.
/// Acts as a mutex: fails if another Robin instance already owns `EveoRobin_<HWND>`.
pub fn initialize() -> Result<(), ()> {
    let hwnd = state::resolve_main_window_handle();
    let pipe = create_named_pipe(hwnd, true);
    if pipe == INVALID_HANDLE_VALUE || pipe == 0 {
        return Err(());
    }
    INITIAL_PIPE_HANDLE.store(pipe, Ordering::Release);
    Ok(())
}

/// Spawn the background listener thread.
pub fn start_pipe_server() {
    let _ = std::thread::Builder::new()
        .name("robin-pipe".into())
        .spawn(run_pipe_server_loop);
}

enum AcceptOutcome {
    Connected,
    RebindWindow(HWND),
    Failed,
}

fn run_pipe_server_loop() {
    let event = unsafe { win32::CreateEventW(null_mut(), 1, 0, null()) };
    if event == 0 {
        return;
    }

    let mut bound_hwnd: HWND = state::this_clients_handle();
    let mut pipe = INITIAL_PIPE_HANDLE.swap(INVALID_HANDLE_VALUE, Ordering::AcqRel);
    let mut failures: u32 = 0;

    while PIPE_RUNNING.load(Ordering::Acquire) {
        if pipe == INVALID_HANDLE_VALUE || pipe == 0 {
            let latest_hwnd = state::refresh_main_window_handle();
            if latest_hwnd != 0 {
                bound_hwnd = latest_hwnd;
            }
            pipe = create_named_pipe(bound_hwnd, false);
            if pipe == INVALID_HANDLE_VALUE || pipe == 0 {
                failures += 1;
                if failures >= MAX_CONSECUTIVE_FAILURES {
                    dx_hook::set_fps_targets(0, 0, 0);
                    audio_mute::clear_muted_ids();
                    PIPE_RUNNING.store(false, Ordering::Release);
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        }

        match wait_for_client(pipe, event, bound_hwnd) {
            AcceptOutcome::Connected => {
                failures = 0;
                let deadline = Instant::now() + CONNECTION_TIMEOUT;
                let _ = handle_connection(pipe, event, deadline);
                unsafe {
                    win32::DisconnectNamedPipe(pipe);
                }
                // Check if main window handle transitioned while servicing connection
                let latest = state::refresh_main_window_handle();
                if latest != 0 && latest != bound_hwnd {
                    unsafe {
                        win32::CloseHandle(pipe);
                    }
                    pipe = INVALID_HANDLE_VALUE;
                    bound_hwnd = latest;
                }
            }
            AcceptOutcome::RebindWindow(new_hwnd) => {
                unsafe {
                    win32::CloseHandle(pipe);
                }
                pipe = INVALID_HANDLE_VALUE;
                bound_hwnd = new_hwnd;
                failures = 0;
            }
            AcceptOutcome::Failed => {
                unsafe {
                    win32::CloseHandle(pipe);
                }
                pipe = INVALID_HANDLE_VALUE;
                failures += 1;
                if failures >= MAX_CONSECUTIVE_FAILURES {
                    dx_hook::set_fps_targets(0, 0, 0);
                    audio_mute::clear_muted_ids();
                    PIPE_RUNNING.store(false, Ordering::Release);
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    if pipe != INVALID_HANDLE_VALUE && pipe != 0 {
        unsafe {
            win32::CloseHandle(pipe);
        }
    }
    unsafe {
        win32::CloseHandle(event);
    }
}

fn wait_for_client(pipe: HANDLE, event: HANDLE, bound_hwnd: HWND) -> AcceptOutcome {
    unsafe {
        win32::ResetEvent(event);
        let mut ov: OVERLAPPED = zeroed();
        ov.hEvent = event;
        let connected = win32::ConnectNamedPipe(pipe, &mut ov);
        if connected != 0 {
            return AcceptOutcome::Connected;
        }
        let err = win32::GetLastError();
        if err == ERROR_PIPE_CONNECTED {
            return AcceptOutcome::Connected;
        }
        if err != ERROR_IO_PENDING {
            return AcceptOutcome::Failed;
        }
        loop {
            let wait = win32::WaitForSingleObject(event, 1000);
            if wait == WAIT_OBJECT_0 {
                let mut transferred: DWORD = 0;
                return if win32::GetOverlappedResult(pipe, &mut ov, &mut transferred, 0) != 0 {
                    AcceptOutcome::Connected
                } else {
                    AcceptOutcome::Failed
                };
            }
            if wait != WAIT_TIMEOUT {
                win32::CancelIoEx(pipe, &mut ov);
                let mut transferred: DWORD = 0;
                win32::GetOverlappedResult(pipe, &mut ov, &mut transferred, 1);
                return AcceptOutcome::Failed;
            }
            // Periodically check if the process's main EVE HWND transitioned (e.g. splash -> login/game window)
            let latest = state::refresh_main_window_handle();
            if latest != 0 && latest != bound_hwnd {
                win32::CancelIoEx(pipe, &mut ov);
                let mut transferred: DWORD = 0;
                win32::GetOverlappedResult(pipe, &mut ov, &mut transferred, 1);
                return AcceptOutcome::RebindWindow(latest);
            }
        }
    }
}

fn remaining_ms(deadline: Instant) -> Option<DWORD> {
    let now = Instant::now();
    if now >= deadline {
        return None;
    }
    let ms = deadline.duration_since(now).as_millis();
    Some(ms.clamp(1, u32::MAX as u128) as DWORD)
}

fn read_exact_deadline(pipe: HANDLE, event: HANDLE, buf: &mut [u8], deadline: Instant) -> Result<(), ()> {
    let mut offset = 0usize;
    while offset < buf.len() {
        let timeout = remaining_ms(deadline).ok_or(())?;
        unsafe {
            win32::ResetEvent(event);
            let mut ov: OVERLAPPED = zeroed();
            ov.hEvent = event;
            let mut read: DWORD = 0;
            let ok = win32::ReadFile(
                pipe,
                buf[offset..].as_mut_ptr() as *mut c_void,
                (buf.len() - offset) as DWORD,
                &mut read,
                &mut ov,
            );
            if ok == 0 {
                let err = win32::GetLastError();
                if err != ERROR_IO_PENDING {
                    return Err(());
                }
                let wait = win32::WaitForSingleObject(event, timeout);
                if wait != WAIT_OBJECT_0 {
                    win32::CancelIoEx(pipe, &mut ov);
                    let mut dummy: DWORD = 0;
                    win32::GetOverlappedResult(pipe, &mut ov, &mut dummy, 1);
                    return Err(());
                }
                if win32::GetOverlappedResult(pipe, &mut ov, &mut read, 0) == 0 {
                    return Err(());
                }
            }
            if read == 0 {
                return Err(());
            }
            offset += read as usize;
        }
    }
    Ok(())
}

fn write_all_deadline(pipe: HANDLE, event: HANDLE, buf: &[u8], deadline: Instant) -> Result<(), ()> {
    let mut offset = 0usize;
    while offset < buf.len() {
        let timeout = remaining_ms(deadline).ok_or(())?;
        unsafe {
            win32::ResetEvent(event);
            let mut ov: OVERLAPPED = zeroed();
            ov.hEvent = event;
            let mut written: DWORD = 0;
            let ok = win32::WriteFile(
                pipe,
                buf[offset..].as_ptr() as *const c_void,
                (buf.len() - offset) as DWORD,
                &mut written,
                &mut ov,
            );
            if ok == 0 {
                let err = win32::GetLastError();
                if err != ERROR_IO_PENDING {
                    return Err(());
                }
                let wait = win32::WaitForSingleObject(event, timeout);
                if wait != WAIT_OBJECT_0 {
                    win32::CancelIoEx(pipe, &mut ov);
                    let mut dummy: DWORD = 0;
                    win32::GetOverlappedResult(pipe, &mut ov, &mut dummy, 1);
                    return Err(());
                }
                if win32::GetOverlappedResult(pipe, &mut ov, &mut written, 0) == 0 {
                    return Err(());
                }
            }
            if written == 0 {
                return Err(());
            }
            offset += written as usize;
        }
    }
    Ok(())
}

/// Wait for the client to finish reading our reply and close the pipe (bounded by `deadline`),
/// preventing `DisconnectNamedPipe` from discarding unread response bytes.
fn wait_peer_close_deadline(pipe: HANDLE, event: HANDLE, deadline: Instant) {
    let Some(timeout) = remaining_ms(deadline) else {
        return;
    };
    let mut scratch = [0u8; 1];
    unsafe {
        win32::ResetEvent(event);
        let mut ov: OVERLAPPED = zeroed();
        ov.hEvent = event;
        let mut read: DWORD = 0;
        let ok = win32::ReadFile(
            pipe,
            scratch.as_mut_ptr() as *mut c_void,
            1,
            &mut read,
            &mut ov,
        );
        if ok == 0 && win32::GetLastError() == ERROR_IO_PENDING {
            let wait = win32::WaitForSingleObject(event, timeout);
            if wait != WAIT_OBJECT_0 {
                win32::CancelIoEx(pipe, &mut ov);
                let mut dummy: DWORD = 0;
                win32::GetOverlappedResult(pipe, &mut ov, &mut dummy, 1);
            }
        }
    }
}

fn handle_connection(pipe: HANDLE, event: HANDLE, deadline: Instant) -> Result<(), ()> {
    let mut header = [0u8; 2];
    read_exact_deadline(pipe, event, &mut header, deadline)?;
    let (direction, command) = (header[0], header[1]);

    let initial_payload_len = match (direction, command) {
        (0xA3, 0xB3) | (0xA2, 0xB4) => 4usize,
        (0xA2, 0xF1) => 14usize,
        (0xA2, 0xC2 | 0xC3 | 0xC6) => 4usize,
        (0xA2, 0xC7) => 1usize,
        _ => 0usize,
    };

    let mut payload = vec![0u8; initial_payload_len];
    if initial_payload_len > 0 {
        read_exact_deadline(pipe, event, &mut payload, deadline)?;
    }

    if direction == 0xA2 && matches!(command, 0xC2 | 0xC3 | 0xC6) {
        let count = i32::from_le_bytes(payload[0..4].try_into().unwrap());
        if count < 0 || (count as usize) > MAX_MUTED_IDS {
            return Err(());
        }
        let extra = (count as usize) * 4;
        if extra > 0 {
            payload.resize(4 + extra, 0);
            read_exact_deadline(pipe, event, &mut payload[4..], deadline)?;
        }
    }

    let response = process_command(direction, command, &payload).map_err(|_| ())?;
    if !response.is_empty() {
        write_all_deadline(pipe, event, &response, deadline)?;
        wait_peer_close_deadline(pipe, event, deadline);
    }
    Ok(())
}

/// Pure protocol dispatcher: takes `(direction, command, payload)` and returns the
/// exact response bytes (empty for no-reply commands `0xA3 0xB1` and `0xA3 0xB3`).
pub fn process_command(direction: u8, command: u8, payload: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut out = Vec::new();
    match (direction, command) {
        // Focus notifications (no reply)
        (0xA3, 0xB1) => {
            dx_hook::prepare_for_focus();
            return Ok(out);
        }
        (0xA3, 0xB3) => {
            if payload.len() < 4 {
                return Err("Truncated predicted focus payload.");
            }
            let timeout_ms = i32::from_le_bytes(payload[0..4].try_into().unwrap());
            dx_hook::set_predicted_focus_timeout_ms(timeout_ms);
            dx_hook::set_our_window_in_focus(FocusType::Predicted, false);
            return Ok(out);
        }

        // State-mutating commands (reply u8(1) on success)
        (0xA2, 0xB4) => {
            if payload.len() < 4 {
                return Err("Truncated owner PID payload.");
            }
            let pid = i32::from_le_bytes(payload[0..4].try_into().unwrap());
            state::claim_ownership(pid)?;
        }
        (0xA2, 0xF1) => {
            if payload.len() < 14 {
                return Err("Truncated FPS payload.");
            }
            let fg = i32::from_le_bytes(payload[0..4].try_into().unwrap());
            if payload[4] != 0xF2 {
                return Err("Invalid background FPS marker.");
            }
            let bg = i32::from_le_bytes(payload[5..9].try_into().unwrap());
            if payload[9] != 0xF3 {
                return Err("Invalid predicted FPS marker.");
            }
            let pred = i32::from_le_bytes(payload[10..14].try_into().unwrap());
            dx_hook::set_fps_targets(fg, bg, pred);
        }
        (0xA2, 0xC1) => {
            audio_mute::clear_muted_ids();
        }
        (0xA2, 0xC7) => {
            if payload.is_empty() {
                return Err("Truncated diagnostic flag payload.");
            }
            audio_mute::set_diagnostic_capture(payload[0] != 0);
        }
        (0xA2, 0xC2 | 0xC3 | 0xC6) => {
            if payload.len() < 4 {
                return Err("Truncated audio ID list count.");
            }
            let count = i32::from_le_bytes(payload[0..4].try_into().unwrap());
            if count < 0 || (count as usize) > MAX_MUTED_IDS {
                return Err("Invalid audio list length.");
            }
            let expected_len = 4 + (count as usize) * 4;
            if payload.len() < expected_len {
                return Err("Truncated audio ID list.");
            }
            let mut ids = Vec::with_capacity(count as usize);
            for i in 0..(count as usize) {
                let off = 4 + i * 4;
                ids.push(u32::from_le_bytes(payload[off..off + 4].try_into().unwrap()));
            }
            audio_mute::update_muted_ids(&ids, command == 0xC6, command == 0xC2)?;
        }

        // Read / query commands
        (0xA1, 0xB2) => {
            out.push(1);
            return Ok(out);
        }
        (0xA1, 0xB5) => {
            out.push(2); // Protocol capabilities: atomic audio replacement (0xC6)
            return Ok(out);
        }
        (0xA1, 0xB6) => {
            out.push(if dx_hook::hooks_installed() { 1 } else { 0 });
            return Ok(out);
        }
        (0xA1, 0xB8) => {
            out.push(if audio_mute::is_monitor_ready() { 1 } else { 0 });
            return Ok(out);
        }
        (0xA1, 0xB7) => {
            let id_bytes = build_identity().as_bytes();
            out.extend_from_slice(&(id_bytes.len() as i32).to_le_bytes());
            out.extend_from_slice(id_bytes);
            return Ok(out);
        }
        (0xA1, 0xA1) => {
            let t = dx_hook::targets();
            out.push(0xF1);
            out.extend_from_slice(&t.foreground.to_le_bytes());
            out.push(0xF2);
            out.extend_from_slice(&t.background.to_le_bytes());
            out.push(0xF3);
            out.extend_from_slice(&t.predicted.to_le_bytes());
            out.push(1);
            return Ok(out);
        }
        (0xA1, 0xC4) => {
            let muted = audio_mute::get_muted_ids();
            out.extend_from_slice(&(muted.len() as i32).to_le_bytes());
            for id in muted {
                out.extend_from_slice(&id.to_le_bytes());
            }
            return Ok(out);
        }
        (0xA1, 0xC5) => {
            let history = audio_log::get_ordered_event_history();
            out.extend_from_slice(&(history.len() as i32).to_le_bytes());
            for entry in history {
                out.extend_from_slice(&entry.event_id.to_le_bytes());
                out.extend_from_slice(&entry.game_object_id.to_le_bytes());
                out.extend_from_slice(&entry.timestamp.to_le_bytes());
            }
            return Ok(out);
        }

        // Unknown command
        _ => {
            out.push(0);
            return Ok(out);
        }
    }

    out.push(1);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_commands_roundtrip() {
        // Ping
        assert_eq!(process_command(0xA1, 0xB2, &[]).unwrap(), vec![1]);
        // Capabilities
        assert_eq!(process_command(0xA1, 0xB5, &[]).unwrap(), vec![2]);
        // Build identity
        let id_resp = process_command(0xA1, 0xB7, &[]).unwrap();
        let len = i32::from_le_bytes(id_resp[0..4].try_into().unwrap()) as usize;
        assert_eq!(len, id_resp.len() - 4);
        let id_str = std::str::from_utf8(&id_resp[4..]).unwrap();
        let expected_prefix = format!("{}-rust-native; SHA256=", env!("CARGO_PKG_VERSION"));
        assert!(id_str.starts_with(&expected_prefix));

        // Set FPS & Query FPS
        let mut fps_payload = Vec::new();
        fps_payload.extend_from_slice(&120i32.to_le_bytes());
        fps_payload.push(0xF2);
        fps_payload.extend_from_slice(&25i32.to_le_bytes());
        fps_payload.push(0xF3);
        fps_payload.extend_from_slice(&45i32.to_le_bytes());
        assert_eq!(process_command(0xA2, 0xF1, &fps_payload).unwrap(), vec![1]);

        let q = process_command(0xA1, 0xA1, &[]).unwrap();
        assert_eq!(q.len(), 16);
        assert_eq!(q[0], 0xF1);
        assert_eq!(i32::from_le_bytes(q[1..5].try_into().unwrap()), 120);
        assert_eq!(q[5], 0xF2);
        assert_eq!(i32::from_le_bytes(q[6..10].try_into().unwrap()), 25);
        assert_eq!(q[10], 0xF3);
        assert_eq!(i32::from_le_bytes(q[11..15].try_into().unwrap()), 45);
        assert_eq!(q[15], 1);

        // Invalid FPS marker rejected
        let mut bad_fps = fps_payload.clone();
        bad_fps[4] = 0x00;
        assert!(process_command(0xA2, 0xF1, &bad_fps).is_err());

        // Audio mute commands: replace (0xC6), query (0xC4), remove (0xC2), add (0xC3), clear (0xC1)
        let mut ids_payload = Vec::new();
        ids_payload.extend_from_slice(&2i32.to_le_bytes());
        ids_payload.extend_from_slice(&3689163958u32.to_le_bytes());
        ids_payload.extend_from_slice(&1537508544u32.to_le_bytes());
        assert_eq!(process_command(0xA2, 0xC6, &ids_payload).unwrap(), vec![1]);

        let got = process_command(0xA1, 0xC4, &[]).unwrap();
        assert_eq!(i32::from_le_bytes(got[0..4].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(got[4..8].try_into().unwrap()), 1537508544);
        assert_eq!(u32::from_le_bytes(got[8..12].try_into().unwrap()), 3689163958);

        assert_eq!(process_command(0xA2, 0xC1, &[]).unwrap(), vec![1]);
        let empty = process_command(0xA1, 0xC4, &[]).unwrap();
        assert_eq!(empty, 0i32.to_le_bytes());

        // Diagnostic toggle + log query
        assert_eq!(process_command(0xA2, 0xC7, &[1]).unwrap(), vec![1]);
        audio_log::add(2377891014, 99);
        let hist = process_command(0xA1, 0xC5, &[]).unwrap();
        assert_eq!(i32::from_le_bytes(hist[0..4].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(hist[4..8].try_into().unwrap()), 2377891014);
        assert_eq!(u64::from_le_bytes(hist[8..16].try_into().unwrap()), 99);
        assert_eq!(process_command(0xA2, 0xC7, &[0]).unwrap(), vec![1]);

        // Focus commands return empty (no reply)
        assert!(process_command(0xA3, 0xB1, &[]).unwrap().is_empty());
        assert!(process_command(0xA3, 0xB3, &5000i32.to_le_bytes()).unwrap().is_empty());

        // Claim ownership for current PID succeeds
        let my_pid = unsafe { win32::GetCurrentProcessId() as i32 };
        assert_eq!(process_command(0xA2, 0xB4, &my_pid.to_le_bytes()).unwrap(), vec![1]);

        // Unknown command returns 0
        assert_eq!(process_command(0x99, 0x99, &[]).unwrap(), vec![0]);
    }
}
