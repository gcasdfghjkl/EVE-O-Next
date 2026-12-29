//! EVENT_SYSTEM_FOREGROUND WinEventHook listener running on a dedicated message-pump thread.

use crate::win32::{
    self, DWORD, EVENT_SYSTEM_FOREGROUND, HANDLE, HWND, MSG, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT,
};
use core::mem::zeroed;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicPtr, Ordering};

type ForegroundCallback = fn(HWND);

static CALLBACK: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());
static LAST_HANDLE_CHECKED: AtomicIsize = AtomicIsize::new(0);
static LISTENER_STARTED: AtomicBool = AtomicBool::new(false);

#[inline]
pub fn invalidate_last_handle() {
    LAST_HANDLE_CHECKED.store(0, Ordering::Release);
}

unsafe extern "system" fn on_foreground_changed(
    _h_win_event_hook: HANDLE,
    _event_type: DWORD,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _dw_event_thread: DWORD,
    _dwms_event_time: DWORD,
) {
    if id_object != OBJID_WINDOW {
        return;
    }
    if LAST_HANDLE_CHECKED.load(Ordering::Acquire) == hwnd {
        return;
    }
    LAST_HANDLE_CHECKED.store(hwnd, Ordering::Release);
    let ptr = CALLBACK.load(Ordering::Acquire);
    if !ptr.is_null() {
        let cb: ForegroundCallback = core::mem::transmute(ptr);
        cb(hwnd);
    }
}

pub fn start_listening(callback: ForegroundCallback) {
    CALLBACK.store(callback as *mut (), Ordering::Release);
    if LISTENER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("robin-winevent".into())
        .spawn(|| unsafe {
            let hook = win32::SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                0,
                on_foreground_changed,
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            if hook == 0 {
                return;
            }
            let mut msg: MSG = zeroed();
            while win32::GetMessageW(&mut msg, 0, 0, 0) > 0 {
                win32::TranslateMessage(&msg);
                win32::DispatchMessageW(&msg);
            }
            win32::UnhookWinEvent(hook);
        });
}
