//! Global runtime state: main window handle resolution, QPC timing,
//! host ownership tracking, and owner watchdog thread.

use crate::audio_mute;
use crate::dx_hook;
use crate::win32::{self, BOOL, DWORD, HANDLE, HWND, LPARAM, SYNCHRONIZE, WAIT_TIMEOUT};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FocusType {
    Background = 0,
    Foreground = 1,
    Predicted = 2,
}

impl FocusType {
    #[inline]
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => FocusType::Foreground,
            2 => FocusType::Predicted,
            _ => FocusType::Background,
        }
    }
}

static THIS_CLIENTS_HANDLE: AtomicIsize = AtomicIsize::new(0);
static OWNER_PROCESS_ID: AtomicI32 = AtomicI32::new(-1);
static OWNER_HANDLE: Mutex<HANDLE> = Mutex::new(0);
static WATCHDOG_STARTED: AtomicBool = AtomicBool::new(false);
static QPC_FREQ: AtomicI64 = AtomicI64::new(0);

#[inline]
pub fn qpc_freq() -> i64 {
    let cached = QPC_FREQ.load(Ordering::Relaxed);
    if cached > 0 {
        return cached;
    }
    let mut freq: i64 = 0;
    unsafe {
        win32::QueryPerformanceFrequency(&mut freq);
    }
    if freq <= 0 {
        freq = 10_000_000;
    }
    QPC_FREQ.store(freq, Ordering::Relaxed);
    freq
}

#[inline]
pub fn qpc_now() -> i64 {
    let mut counter: i64 = 0;
    unsafe {
        win32::QueryPerformanceCounter(&mut counter);
    }
    counter
}

#[inline]
pub fn elapsed_ms(since_ticks: i64) -> f64 {
    let delta = qpc_now().saturating_sub(since_ticks);
    (delta as f64) * 1000.0 / (qpc_freq() as f64)
}

#[inline]
pub fn this_clients_handle() -> HWND {
    THIS_CLIENTS_HANDLE.load(Ordering::Acquire)
}

#[inline]
pub fn set_this_clients_handle(hwnd: HWND) {
    THIS_CLIENTS_HANDLE.store(hwnd, Ordering::Release);
}

#[inline]
pub fn owner_process_id() -> i32 {
    OWNER_PROCESS_ID.load(Ordering::Acquire)
}

/// Resolve and cache the current process's primary visible unowned top-level window,
/// matching `discovery.rs` in EVE-O Next (`"EVE"` or `"EVE - <Pilot>"`, non-toolwindow).
pub fn resolve_main_window_handle() -> HWND {
    let existing = THIS_CLIENTS_HANDLE.load(Ordering::Acquire);
    if existing != 0 && is_valid_main_window(existing) {
        return existing;
    }
    refresh_main_window_handle()
}

/// Re-query the current process's primary main window handle and update `THIS_CLIENTS_HANDLE` if changed.
pub fn refresh_main_window_handle() -> HWND {
    let existing = THIS_CLIENTS_HANDLE.load(Ordering::Acquire);
    if existing != 0 && is_eve_titled_main_window(existing) {
        return existing;
    }
    let hwnd = find_main_window_for_pid(unsafe { win32::GetCurrentProcessId() });
    if hwnd != 0 {
        THIS_CLIENTS_HANDLE.store(hwnd, Ordering::Release);
        hwnd
    } else if existing != 0 && is_valid_main_window(existing) {
        existing
    } else {
        THIS_CLIENTS_HANDLE.store(0, Ordering::Release);
        0
    }
}

fn read_window_title(hwnd: HWND) -> String {
    unsafe {
        let len = win32::GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let got = win32::GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if got <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..got as usize])
    }
}

pub fn is_valid_main_window(hwnd: HWND) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe {
        if win32::IsWindow(hwnd) == 0
            || win32::IsWindowVisible(hwnd) == 0
            || win32::GetWindow(hwnd, win32::GW_OWNER) != 0
        {
            return false;
        }
        let ex = win32::GetWindowLongW(hwnd, win32::GWL_EXSTYLE) as u32;
        if (ex & win32::WS_EX_TOOLWINDOW) != 0 {
            return false;
        }
        win32::GetWindowTextLengthW(hwnd) > 0
    }
}

pub fn is_eve_titled_main_window(hwnd: HWND) -> bool {
    if !is_valid_main_window(hwnd) {
        return false;
    }
    let title = read_window_title(hwnd);
    title.starts_with("EVE - ") || title.eq_ignore_ascii_case("EVE")
}

struct EnumCtx {
    target_pid: DWORD,
    preferred_hwnd: HWND,
    fallback_hwnd: HWND,
}

unsafe extern "system" fn enum_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam as *mut EnumCtx);
    let mut pid: DWORD = 0;
    win32::GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != ctx.target_pid || !is_valid_main_window(hwnd) {
        return 1;
    }
    let title = read_window_title(hwnd);
    if title.starts_with("EVE - ") || title.eq_ignore_ascii_case("EVE") {
        ctx.preferred_hwnd = hwnd;
        return 0; // exact EVE main window found
    }
    if ctx.fallback_hwnd == 0 {
        ctx.fallback_hwnd = hwnd;
    }
    1 // continue searching for an EVE-titled window
}

pub fn find_main_window_for_pid(target_pid: DWORD) -> HWND {
    let mut ctx = EnumCtx {
        target_pid,
        preferred_hwnd: 0,
        fallback_hwnd: 0,
    };
    unsafe {
        win32::EnumWindows(enum_windows_cb, (&mut ctx as *mut EnumCtx) as LPARAM);
    }
    if ctx.preferred_hwnd != 0 {
        ctx.preferred_hwnd
    } else {
        ctx.fallback_hwnd
    }
}

/// Claim ownership for `pid`, pinning a SYNCHRONIZE process handle so the watchdog
/// resets FPS/audio state if the host process exits or crashes.
pub fn claim_ownership(pid: i32) -> Result<(), &'static str> {
    if pid <= 0 {
        return Err("An owner PID must be positive.");
    }
    let handle = unsafe { win32::OpenProcess(SYNCHRONIZE, 0, pid as DWORD) };
    if handle == 0 {
        return Err("Owner process is unavailable.");
    }
    {
        let mut guard = OWNER_HANDLE.lock().unwrap_or_else(|e| e.into_inner());
        if *guard != 0 {
            unsafe {
                win32::CloseHandle(*guard);
            }
        }
        *guard = handle;
        OWNER_PROCESS_ID.store(pid, Ordering::Release);
    }
    // If our game window is currently foreground, immediately grant foreground permission.
    if dx_hook::is_currently_foreground() {
        unsafe {
            win32::AllowSetForegroundWindow(pid as DWORD);
        }
    }
    Ok(())
}

/// Start the 1-second owner watchdog thread (idempotent).
pub fn start_owner_watchdog() {
    if WATCHDOG_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("robin-watchdog".into())
        .spawn(|| loop {
            std::thread::sleep(Duration::from_secs(1));
            let mut guard = OWNER_HANDLE.lock().unwrap_or_else(|e| e.into_inner());
            let h = *guard;
            if h == 0 {
                continue;
            }
            let status = unsafe { win32::WaitForSingleObject(h, 0) };
            if status == WAIT_TIMEOUT {
                continue;
            }
            unsafe {
                win32::CloseHandle(h);
            }
            *guard = 0;
            OWNER_PROCESS_ID.store(0, Ordering::Release);
            drop(guard);
            dx_hook::set_fps_targets(0, 0, 0);
            audio_mute::clear_muted_ids();
        });
}
