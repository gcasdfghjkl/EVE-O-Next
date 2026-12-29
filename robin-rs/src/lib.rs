//! Eve-O-Preview.Robin — Pure Native Rust x64 Companion DLL
//! Provides DirectX 11 FPS pacing (`Present` / `Present1`), Wwise `_audio2.dll` event muting,
//! foreground focus authorization (`AllowSetForegroundWindow`), and NamedPipe IPC.

mod audio_mute;
mod dx_hook;
mod pipe_server;
mod precision_sleep;
mod sha256;
mod state;
mod win32;
mod win_event_hook;

use std::sync::atomic::{AtomicBool, Ordering};

static INITIALIZED: AtomicBool = AtomicBool::new(false);

/// Native entry point invoked by the host via `CreateRemoteThread(..., GetProcAddress("Initialize"), 0, ...)`.
/// Idempotent: subsequent invocations immediately return `0`.
/// Returns `0` when DirectX hooks were successfully installed, `1` otherwise.
#[no_mangle]
pub unsafe extern "system" fn Initialize(_param: isize) -> u32 {
    if INITIALIZED.swap(true, Ordering::AcqRel) {
        return 0;
    }

    // Resolve the process's main window handle before naming the pipe.
    let _ = state::resolve_main_window_handle();

    // Create the named pipe synchronously (also acts as a single-instance mutex).
    if pipe_server::initialize().is_err() {
        return 1;
    }

    // Launch background pipe listener and host-owner watchdog threads.
    pipe_server::start_pipe_server();
    state::start_owner_watchdog();

    // Subscribe to EVENT_SYSTEM_FOREGROUND for low-latency focus transitions.
    win_event_hook::start_listening(dx_hook::handle_foreground_changed_event);

    // Install DirectX 11 Present & Present1 vtable hooks (dynamic d3d11.dll load).
    let hooked = dx_hook::install_dx_hook();

    // Install optional Wwise _audio2.dll VEH audio monitor (no-op if _audio2.dll is absent).
    audio_mute::install_audio_monitor();

    if hooked {
        0
    } else {
        1
    }
}
