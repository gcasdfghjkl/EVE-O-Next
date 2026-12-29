//! High-resolution waitable timer sleep for sub-millisecond DXGI frame pacing.

use crate::win32::{
    self, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, HANDLE, SYNCHRONIZE, TIMER_MODIFY_STATE,
    WAIT_OBJECT_0,
};
use core::ptr::null_mut;

pub struct PrecisionSleep {
    timer: HANDLE,
}

impl PrecisionSleep {
    pub fn new() -> Self {
        let access = TIMER_MODIFY_STATE | SYNCHRONIZE;
        let mut timer = unsafe {
            win32::CreateWaitableTimerExW(
                null_mut(),
                null_mut(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                access,
            )
        };
        if timer == 0 {
            timer = unsafe { win32::CreateWaitableTimerExW(null_mut(), null_mut(), 0, access) };
        }
        Self { timer }
    }

    pub fn sleep(&self, milliseconds: f64) {
        if milliseconds <= 0.0 {
            return;
        }
        // SetWaitableTimer expects relative due times as negative 100-nanosecond intervals.
        let relative_time: i64 = -((milliseconds * 10_000.0) as i64);
        if self.timer != 0 {
            let timeout_ms = (milliseconds.ceil() as u32).saturating_add(100);
            let armed = unsafe {
                win32::SetWaitableTimer(
                    self.timer,
                    &relative_time,
                    0,
                    null_mut(),
                    null_mut(),
                    0,
                )
            };
            if armed != 0 && unsafe { win32::WaitForSingleObject(self.timer, timeout_ms) } == WAIT_OBJECT_0 {
                return;
            }
        }
        // Fallback ensures timer failures never degrade into a busy-wait loop.
        let fallback_ms = (milliseconds.ceil() as u32).max(1);
        unsafe {
            win32::Sleep(fallback_ms);
        }
    }
}

impl Drop for PrecisionSleep {
    fn drop(&mut self) {
        if self.timer != 0 {
            unsafe {
                win32::CloseHandle(self.timer);
            }
            self.timer = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state;

    #[test]
    fn precision_sleep_waits_approximately_requested_duration() {
        let ps = PrecisionSleep::new();
        let start = state::qpc_now();
        ps.sleep(5.0);
        let elapsed = state::elapsed_ms(start);
        assert!(elapsed >= 2.0, "expected >= 2ms, got {elapsed}ms");
        assert!(elapsed < 200.0, "expected < 200ms, got {elapsed}ms");
    }
}
