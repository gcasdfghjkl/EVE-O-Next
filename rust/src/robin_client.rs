use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{FreeLibrary, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LoadLibraryExW, DONT_RESOLVE_DLL_REFERENCES,
};
use windows_sys::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows_sys::Win32::System::Pipes::{SetNamedPipeHandleState, WaitNamedPipeW, PIPE_READMODE_BYTE};
use windows_sys::Win32::System::ProcessStatus::{
    K32EnumProcessModulesEx, K32GetModuleBaseNameW, LIST_MODULES_64BIT,
};
use windows_sys::Win32::System::Threading::{
    CreateRemoteThread, OpenProcess, WaitForSingleObject, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};

use crate::config::{AudioConfig, FpsConfig};
use crate::win32_util::{exe_dir, from_wide, to_wide, OwnedHandle};

/// Known EVE Wwise event IDs (from CONTRACT.md).
pub const JUMP_GATE_TUNNEL_IDS: [u32; 3] = [3689163958, 1537508544, 1768044352];
pub const LOCATION_BANNER_IDS: [u32; 2] = [2377891014, 3090840445];

/// Build the complete deduplicated muted audio event ID list from `AudioConfig`.
pub fn build_muted_audio_ids(audio: &AudioConfig) -> Vec<u32> {
    let mut ids = Vec::new();
    if audio.mute_jump_gate_tunnel {
        ids.extend_from_slice(&JUMP_GATE_TUNNEL_IDS);
    }
    if audio.mute_location_banner {
        ids.extend_from_slice(&LOCATION_BANNER_IDS);
    }
    for &id in &audio.custom_muted_event_ids {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// Embedded native Rust x64 `Eve-O-Preview.Robin.dll` (285 KB) — extracted lazily to
/// `%LOCALAPPDATA%\EVE-O Next\runtime\` ONLY when FPS limiter or Wwise audio mute is enabled.
pub const EMBEDDED_ROBIN_DLL: &[u8] = include_bytes!("../../robin-rs/Eve-O-Preview.Robin.dll");

fn fnv1a64_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

/// Locate an adjacent `Eve-O-Preview.Robin.dll` override if present; otherwise lazily extract
/// the embedded native Rust Robin DLL to the first writable runtime directory
/// (`<exeDir>\Runtime` -> `%LOCALAPPDATA%\EVE-O Next\runtime` -> `%TEMP%\EVE-O Next\runtime`).
pub fn resolve_or_extract_robin_dll() -> Option<PathBuf> {
    let adjacent = exe_dir().join("Eve-O-Preview.Robin.dll");
    if adjacent.is_file() {
        return Some(adjacent);
    }
    if EMBEDDED_ROBIN_DLL.is_empty() {
        return None;
    }
    let tag = &fnv1a64_hex(EMBEDDED_ROBIN_DLL)[..12];
    let file_name = format!("Eve-O-Preview.Robin-{}.dll", tag);

    let mut dirs = vec![exe_dir().join("Runtime")];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("EVE-O Next").join("runtime"));
    }
    dirs.push(std::env::temp_dir().join("EVE-O Next").join("runtime"));

    for runtime_dir in dirs {
        if std::fs::create_dir_all(&runtime_dir).is_err() {
            continue;
        }
        let target = runtime_dir.join(&file_name);
        let up_to_date = std::fs::metadata(&target)
            .map(|m| m.is_file() && m.len() == EMBEDDED_ROBIN_DLL.len() as u64)
            .unwrap_or(false);
        if up_to_date {
            return Some(target);
        }
        let tmp = runtime_dir.join(format!("robin-{}-{}.tmp", std::process::id(), tag));
        if std::fs::write(&tmp, EMBEDDED_ROBIN_DLL).is_ok() {
            if std::fs::rename(&tmp, &target).is_ok() && target.is_file() {
                return Some(target);
            }
            let _ = std::fs::remove_file(&tmp);
            if target.is_file() {
                return Some(target);
            }
        }
    }
    None
}

/// Returns true if either an adjacent override DLL exists or the embedded Robin DLL is compiled in.
pub fn has_robin_dll() -> bool {
    !EMBEDDED_ROBIN_DLL.is_empty() || exe_dir().join("Eve-O-Preview.Robin.dll").is_file()
}

/// Low-level NamedPipe client for `\\.\pipe\EveoRobin_<HWND>`.
pub struct RobinPipe {
    hwnd: isize,
}

#[allow(dead_code)]
impl RobinPipe {
    pub fn new(hwnd: isize) -> Self {
        Self { hwnd }
    }

    fn pipe_name(&self) -> String {
        format!(r"\\.\pipe\EveoRobin_{}", self.hwnd)
    }

    fn send_recv(&self, payload: &[u8], expected_reply_len: usize) -> Result<Vec<u8>, String> {
        let wname = to_wide(&self.pipe_name());
        unsafe {
            // Fast open first: avoids an 80ms WaitNamedPipeW stall on unhooked clients!
            let mut h = CreateFileW(
                wname.as_ptr(),
                FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                0,
            );
            if h == INVALID_HANDLE_VALUE || h == 0 {
                let err = GetLastError();
                if err == 231 {
                    // ERROR_PIPE_BUSY: wait briefly and retry once
                    let _ = WaitNamedPipeW(wname.as_ptr(), 80);
                    h = CreateFileW(
                        wname.as_ptr(),
                        FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                        0,
                        ptr::null(),
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL,
                        0,
                    );
                }
                if h == INVALID_HANDLE_VALUE || h == 0 {
                    return Err(format!("CreateFileW failed: {}", GetLastError()));
                }
            }
            let _guard = OwnedHandle(h);
            let mut mode = PIPE_READMODE_BYTE;
            let _ = SetNamedPipeHandleState(h, &mut mode, ptr::null(), ptr::null());

            let mut written = 0u32;
            if WriteFile(h, payload.as_ptr(), payload.len() as u32, &mut written, ptr::null_mut()) == 0 {
                return Err(format!("WriteFile failed: {}", GetLastError()));
            }
            if expected_reply_len == 0 {
                return Ok(Vec::new());
            }
            let mut buf = vec![0u8; expected_reply_len];
            let mut total = 0usize;
            while total < expected_reply_len {
                let mut read = 0u32;
                let ok = ReadFile(
                    h,
                    buf[total..].as_mut_ptr(),
                    (expected_reply_len - total) as u32,
                    &mut read,
                    ptr::null_mut(),
                );
                if ok == 0 || read == 0 {
                    break;
                }
                total += read as usize;
            }
            buf.truncate(total);
            Ok(buf)
        }
    }

    pub fn ping(&self) -> bool {
        self.send_recv(&[0xA1, 0xB2], 1).map(|r| r.first() == Some(&1)).unwrap_or(false)
    }

    pub fn capabilities(&self) -> Option<u8> {
        self.send_recv(&[0xA1, 0xB5], 1).ok().and_then(|r| r.first().copied())
    }

    pub fn hooks_installed(&self) -> bool {
        self.send_recv(&[0xA1, 0xB6], 1).map(|r| r.first() == Some(&1)).unwrap_or(false)
    }

    pub fn audio_monitor_ready(&self) -> bool {
        self.send_recv(&[0xA1, 0xB8], 1).map(|r| r.first() == Some(&1)).unwrap_or(false)
    }

    pub fn claim_ownership(&self, owner_pid: u32) -> bool {
        let mut msg = [0u8; 6];
        msg[0] = 0xA2;
        msg[1] = 0xB4;
        msg[2..6].copy_from_slice(&(owner_pid as i32).to_le_bytes());
        self.send_recv(&msg, 1).map(|r| r.first() == Some(&1)).unwrap_or(false)
    }

    pub fn set_fps_targets(&self, fg: i32, bg: i32, pred: i32) -> bool {
        let mut msg = Vec::with_capacity(16);
        msg.push(0xA2);
        msg.push(0xF1);
        msg.extend_from_slice(&fg.to_le_bytes());
        msg.push(0xF2);
        msg.extend_from_slice(&bg.to_le_bytes());
        msg.push(0xF3);
        msg.extend_from_slice(&pred.to_le_bytes());
        self.send_recv(&msg, 1).map(|r| r.first() == Some(&1)).unwrap_or(false)
    }

    pub fn clear_muted_audio(&self) -> bool {
        self.send_recv(&[0xA2, 0xC1], 1).map(|r| r.first() == Some(&1)).unwrap_or(false)
    }

    pub fn replace_muted_audio(&self, ids: &[u32]) -> bool {
        if ids.is_empty() {
            return self.clear_muted_audio();
        }
        let mut msg = Vec::with_capacity(6 + ids.len() * 4);
        msg.push(0xA2);
        msg.push(0xC6);
        msg.extend_from_slice(&(ids.len() as i32).to_le_bytes());
        for &id in ids {
            msg.extend_from_slice(&id.to_le_bytes());
        }
        self.send_recv(&msg, 1).map(|r| r.first() == Some(&1)).unwrap_or(false)
    }

    pub fn prepare_for_focus(&self) {
        let _ = self.send_recv(&[0xA3, 0xB1], 0);
    }

    pub fn set_predicted_focus(&self, timeout_ms: i32) {
        let mut msg = [0u8; 6];
        msg[0] = 0xA3;
        msg[1] = 0xB3;
        msg[2..6].copy_from_slice(&timeout_ms.to_le_bytes());
        let _ = self.send_recv(&msg, 0);
    }
}

unsafe fn find_remote_module_base(
    h_proc: windows_sys::Win32::Foundation::HANDLE,
    dll_file_name_lower: &str,
) -> usize {
    let mut mods = [0isize; 1024];
    let mut cb_needed = 0u32;
    if K32EnumProcessModulesEx(
        h_proc,
        mods.as_mut_ptr(),
        (mods.len() * std::mem::size_of::<isize>()) as u32,
        &mut cb_needed,
        LIST_MODULES_64BIT,
    ) != 0
    {
        let count = (cb_needed as usize / std::mem::size_of::<isize>()).min(mods.len());
        let mut name_buf = [0u16; 260];
        for &m in &mods[..count] {
            let len = K32GetModuleBaseNameW(h_proc, m, name_buf.as_mut_ptr(), name_buf.len() as u32);
            if len > 0 {
                let n = from_wide(&name_buf[..len as usize]).to_ascii_lowercase();
                if n == dll_file_name_lower {
                    return m as usize;
                }
            }
        }
    }
    0
}

/// Inject `Eve-O-Preview.Robin.dll` into an EVE process and invoke its exported `Initialize(0)`.
pub fn inject_robin_dll(pid: u32, dll_path: &Path) -> Result<(), String> {
    if !dll_path.is_file() {
        return Err(format!("Robin DLL not found: {}", dll_path.display()));
    }
    let abs_path = std::fs::canonicalize(dll_path).unwrap_or_else(|_| dll_path.to_path_buf());
    // Strip verbatim \\?\ prefix because some loaders dislike it
    let path_str = abs_path.to_string_lossy();
    let clean_path = path_str.strip_prefix(r"\\?\").unwrap_or(&path_str);
    let dll_wide = to_wide(clean_path);
    let dll_file_name = abs_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Eve-O-Preview.Robin.dll")
        .to_ascii_lowercase();

    // Compute RVA of exported `Initialize` locally without executing DllMain
    let init_rva = unsafe {
        let local_mod = LoadLibraryExW(dll_wide.as_ptr(), 0, DONT_RESOLVE_DLL_REFERENCES);
        if local_mod == 0 {
            return Err(format!("Failed to inspect Robin DLL locally: {}", GetLastError()));
        }
        let proc = GetProcAddress(local_mod, b"Initialize\0".as_ptr());
        let rva = proc.map(|p| (p as usize).saturating_sub(local_mod as usize));
        FreeLibrary(local_mod);
        rva.ok_or_else(|| "Robin DLL does not export Initialize".to_string())?
    };

    unsafe {
        let h_proc = OpenProcess(
            PROCESS_CREATE_THREAD | PROCESS_QUERY_INFORMATION | PROCESS_VM_OPERATION | PROCESS_VM_WRITE | PROCESS_VM_READ,
            0,
            pid,
        );
        if h_proc == 0 {
            return Err(format!("OpenProcess({}) failed: {}", pid, GetLastError()));
        }
        let _proc_guard = OwnedHandle(h_proc);

        // Check if Robin DLL is already loaded in this process before spawning LoadLibraryW!
        let mut remote_base = find_remote_module_base(h_proc, &dll_file_name);
        if remote_base == 0 {
            let byte_len = dll_wide.len() * 2;
            let remote_mem = VirtualAllocEx(h_proc, ptr::null(), byte_len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            if remote_mem.is_null() {
                return Err(format!("VirtualAllocEx failed: {}", GetLastError()));
            }
            let mut written = 0usize;
            let ok = WriteProcessMemory(h_proc, remote_mem, dll_wide.as_ptr() as *const _, byte_len, &mut written);
            if ok == 0 {
                VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
                return Err(format!("WriteProcessMemory failed: {}", GetLastError()));
            }

            let k32 = GetModuleHandleW(to_wide("kernel32.dll").as_ptr());
            let load_lib = GetProcAddress(k32, b"LoadLibraryW\0".as_ptr())
                .ok_or_else(|| "LoadLibraryW not found".to_string())?;
            let start_fn: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 =
                std::mem::transmute(load_lib);

            let h_thread = CreateRemoteThread(h_proc, ptr::null(), 0, Some(start_fn), remote_mem, 0, ptr::null_mut());
            if h_thread == 0 {
                VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
                return Err(format!("CreateRemoteThread(LoadLibraryW) failed: {}", GetLastError()));
            }
            let _tguard = OwnedHandle(h_thread);
            let wait_rc = WaitForSingleObject(h_thread, 8000);
            if wait_rc != 0 {
                // SAFETY: NEVER call VirtualFreeEx on `remote_mem` if the remote LoadLibraryW thread
                // timed out while queued/stalled on the loader lock, or it will UAF inside exefile.exe!
                return Err(format!("Remote LoadLibraryW timed out (status=0x{:X})", wait_rc));
            }
            VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);

            remote_base = find_remote_module_base(h_proc, &dll_file_name);
        }

        if remote_base == 0 {
            return Err("Robin DLL loaded but remote module base not found".into());
        }

        // Invoke exported Initialize(0) (idempotent inside Robin DLL)
        let remote_init: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 =
            std::mem::transmute(remote_base + init_rva);
        let h_init = CreateRemoteThread(h_proc, ptr::null(), 0, Some(remote_init), ptr::null_mut(), 0, ptr::null_mut());
        if h_init != 0 {
            let _iguard = OwnedHandle(h_init);
            WaitForSingleObject(h_init, 3000);
        }
    }
    Ok(())
}

/// Manages Robin connections, async DLL injection, FPS targets, and Wwise audio muting across all EVE clients.
pub struct RobinManager {
    pub dll_path: Option<PathBuf>,
    hooked_hwnds: HashSet<isize>,
    inject_attempts: HashMap<u32, Instant>,
    in_flight_pids: Arc<Mutex<HashSet<u32>>>,
    last_fps_key: Option<(bool, i32, i32, i32)>,
    last_audio_ids: Vec<u32>,
    client_synced: HashMap<isize, bool>,
}

impl Default for RobinManager {
    fn default() -> Self {
        Self {
            dll_path: None,
            hooked_hwnds: HashSet::new(),
            inject_attempts: HashMap::new(),
            in_flight_pids: Arc::new(Mutex::new(HashSet::new())),
            last_fps_key: None,
            last_audio_ids: Vec::new(),
            client_synced: HashMap::new(),
        }
    }
}

impl RobinManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_dll_present(&self) -> bool {
        has_robin_dll()
    }

    pub fn is_hooked(&self, hwnd: isize) -> bool {
        self.hooked_hwnds.contains(&hwnd)
    }

    pub fn hooked_count(&self) -> usize {
        self.hooked_hwnds.len()
    }

    /// Synchronize Robin state for the current set of EVE `(hwnd, pid)` clients.
    /// DLL injection runs on a detached background thread so the Win32 UI thread NEVER blocks!
    pub fn sync_clients(&mut self, eve_clients: &[(isize, u32)], fps: &FpsConfig, audio: &AudioConfig) {
        let live_hwnds: HashSet<isize> = eve_clients.iter().map(|(h, _)| *h).collect();
        let live_pids: HashSet<u32> = eve_clients.iter().map(|(_, p)| *p).collect();
        self.hooked_hwnds.retain(|h| live_hwnds.contains(h));
        self.client_synced.retain(|h, _| live_hwnds.contains(h));
        self.inject_attempts.retain(|p, _| live_pids.contains(p));

        let fps_key = (fps.enabled, fps.focused, fps.predicted, fps.background);
        let audio_ids = build_muted_audio_ids(audio);
        let settings_changed = self.last_fps_key != Some(fps_key) || self.last_audio_ids != audio_ids;

        let need_robin = fps.enabled || !audio_ids.is_empty();
        if need_robin && self.dll_path.is_none() {
            self.dll_path = resolve_or_extract_robin_dll();
        }
        let owner_pid = std::process::id();
        let now = Instant::now();

        for &(hwnd, pid) in eve_clients {
            let pipe = RobinPipe::new(hwnd);
            if pipe.ping() {
                let first_time = self.hooked_hwnds.insert(hwnd);
                let ok_owner = if first_time {
                    pipe.claim_ownership(owner_pid)
                } else {
                    true
                };
                if first_time || settings_changed || !self.client_synced.get(&hwnd).copied().unwrap_or(false) {
                    let ok_fps = if fps.enabled {
                        pipe.set_fps_targets(fps.focused, fps.background, fps.predicted)
                    } else {
                        pipe.set_fps_targets(0, 0, 0)
                    };
                    let ok_aud = pipe.replace_muted_audio(&audio_ids);
                    self.client_synced.insert(hwnd, ok_owner && ok_fps && ok_aud);
                }
            } else if need_robin {
                let cooldown_ok = self
                    .inject_attempts
                    .get(&pid)
                    .map(|&t| now.duration_since(t) >= Duration::from_secs(15))
                    .unwrap_or(true);
                if cooldown_ok {
                    if let Some(ref dll) = self.dll_path {
                        let should_spawn = self
                            .in_flight_pids
                            .lock()
                            .map(|mut set| set.insert(pid))
                            .unwrap_or(false);
                        if should_spawn {
                            self.inject_attempts.insert(pid, now);
                            let dll_clone = dll.clone();
                            let in_flight = Arc::clone(&self.in_flight_pids);
                            let _ = std::thread::Builder::new()
                                .name(format!("robin-inject-{}", pid))
                                .spawn(move || {
                                    let _ = inject_robin_dll(pid, &dll_clone);
                                    if let Ok(mut set) = in_flight.lock() {
                                        set.remove(&pid);
                                    }
                                });
                        }
                    }
                }
            }
        }

        self.last_fps_key = Some(fps_key);
        self.last_audio_ids = audio_ids;
    }

    pub fn prepare_for_focus(&self, hwnd: isize) {
        if self.hooked_hwnds.contains(&hwnd) {
            RobinPipe::new(hwnd).prepare_for_focus();
        }
    }

    pub fn set_predicted_focus(&self, hwnd: isize, timeout_ms: i32) {
        if self.hooked_hwnds.contains(&hwnd) {
            RobinPipe::new(hwnd).set_predicted_focus(timeout_ms);
        }
    }

    /// Best-effort reset of FPS limits and muted Wwise events across all hooked EVE clients on shutdown.
    pub fn reset_all(&mut self) {
        for &hwnd in &self.hooked_hwnds {
            let pipe = RobinPipe::new(hwnd);
            let _ = pipe.set_fps_targets(0, 0, 0);
            let _ = pipe.clear_muted_audio();
        }
        self.client_synced.clear();
        self.last_fps_key = None;
        self.last_audio_ids.clear();
    }
}

impl Drop for RobinManager {
    fn drop(&mut self) {
        self.reset_all();
    }
}
