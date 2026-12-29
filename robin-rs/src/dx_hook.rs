//! DirectX 11 DXGI SwapChain vtable hooking (Present & Present1) and adaptive FPS pacing.
//! Dynamically loads `d3d11.dll` at runtime (no static import).

use crate::precision_sleep::PrecisionSleep;
use crate::state::{self, FocusType};
use crate::win32::{
    self, D3D11CreateDeviceAndSwapChainFn, D3D11_SDK_VERSION, D3D_DRIVER_TYPE_HARDWARE,
    D3D_DRIVER_TYPE_WARP, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_MODE_DESC, DXGI_RATIONAL,
    DXGI_SAMPLE_DESC, DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_EFFECT_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, GUID, HRESULT, HWND, PAGE_EXECUTE_READWRITE, WNDCLASSEXW,
    WS_OVERLAPPEDWINDOW,
};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::mem::{size_of, zeroed};
use core::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicPtr, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;

type PresentFn = unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT;
type Present1Fn = unsafe extern "system" fn(*mut c_void, u32, u32, *const c_void) -> HRESULT;
type QueryInterfaceFn =
    unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;

/// IID_IDXGISwapChain1 = {790a45f7-0d42-4876-983a-0a55cfe6f4aa}
const IID_IDXGISWAPCHAIN1: GUID = GUID {
    data1: 0x790a_45f7,
    data2: 0x0d42,
    data3: 0x4876,
    data4: [0x98, 0x3a, 0x0a, 0x55, 0xcf, 0xe6, 0xf4, 0xaa],
};

/// DXGI_PRESENT_TEST (1) | DXGI_PRESENT_DO_NOT_WAIT (8)
const SKIP_THROTTLE_FLAGS: u32 = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FpsTargets {
    pub foreground: i32,
    pub background: i32,
    pub predicted: i32,
}

impl FpsTargets {
    #[inline]
    pub fn enabled(self) -> bool {
        self.foreground > 0 || self.background > 0
    }

    #[inline]
    pub fn interval_ms(self, focus: FocusType) -> f64 {
        let fps = match focus {
            FocusType::Foreground => self.foreground,
            FocusType::Predicted if self.predicted > 0 => self.predicted,
            _ => self.background,
        };
        if self.enabled() && fps > 0 {
            1000.0 / (fps as f64)
        } else {
            0.0
        }
    }

    #[inline]
    fn pack(self) -> u64 {
        (self.foreground as u16 as u64)
            | ((self.background as u16 as u64) << 16)
            | ((self.predicted as u16 as u64) << 32)
    }

    #[inline]
    fn unpack(raw: u64) -> Self {
        Self {
            foreground: (raw & 0xFFFF) as i32,
            background: ((raw >> 16) & 0xFFFF) as i32,
            predicted: ((raw >> 32) & 0xFFFF) as i32,
        }
    }
}

#[inline]
pub fn validate_fps(fps: i32) -> i32 {
    if (1..=1000).contains(&fps) {
        fps
    } else {
        0
    }
}

// Lock-free packed FPS targets: 16 bits each for foreground, background, predicted.
static TARGETS_PACKED: AtomicU64 = AtomicU64::new(0);
static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);

static ORIGINAL_PRESENT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static ORIGINAL_PRESENT1: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

static OUR_FOCUS: AtomicU8 = AtomicU8::new(FocusType::Background as u8);
static FOCUS_CHANGED_AT: AtomicI64 = AtomicI64::new(0);
static PREDICTED_FOCUS_TIMEOUT_MS: AtomicI32 = AtomicI32::new(5000);
static FOCUS_BOOST_UNTIL: AtomicI64 = AtomicI64::new(0);
static FOCUS_LOCK: Mutex<bool> = Mutex::new(false); // holds `ignore_next_lost_focus`

thread_local! {
    static LAST_FRAME_TS: Cell<i64> = const { Cell::new(0) };
    static PRESENT_DEPTH: Cell<i32> = const { Cell::new(0) };
    static PRECISION_SLEEP: RefCell<Option<PrecisionSleep>> = const { RefCell::new(None) };
}

#[inline]
pub fn targets() -> FpsTargets {
    FpsTargets::unpack(TARGETS_PACKED.load(Ordering::Acquire))
}

pub fn set_fps_targets(foreground: i32, background: i32, predicted: i32) {
    let t = FpsTargets {
        foreground: validate_fps(foreground),
        background: validate_fps(background),
        predicted: validate_fps(predicted),
    };
    TARGETS_PACKED.store(t.pack(), Ordering::Release);
}

#[inline]
pub fn hooks_installed() -> bool {
    HOOKS_INSTALLED.load(Ordering::Acquire)
}

#[inline]
pub fn set_predicted_focus_timeout_ms(timeout_ms: i32) {
    PREDICTED_FOCUS_TIMEOUT_MS.store(timeout_ms.clamp(1, 30_000), Ordering::Release);
}

#[inline]
pub fn is_currently_foreground() -> bool {
    FocusType::from_u8(OUR_FOCUS.load(Ordering::Acquire)) == FocusType::Foreground
}

pub fn handle_foreground_changed_event(hwnd: HWND) {
    let focus = if is_this_our_handle(hwnd) {
        FocusType::Foreground
    } else {
        FocusType::Background
    };
    set_our_window_in_focus(focus, false);
}

pub fn set_our_window_in_focus(focus: FocusType, reconcile: bool) {
    {
        let mut ignore_next = FOCUS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if !reconcile && *ignore_next && focus == FocusType::Background {
            *ignore_next = false;
            return;
        }
        *ignore_next = focus == FocusType::Predicted;
        FOCUS_CHANGED_AT.store(state::qpc_now(), Ordering::Release);
        OUR_FOCUS.store(focus as u8, Ordering::Release);
        crate::win_event_hook::invalidate_last_handle();
    }
    let owner_pid = state::owner_process_id();
    if owner_pid > 0 && focus == FocusType::Foreground {
        unsafe {
            win32::AllowSetForegroundWindow(owner_pid as u32);
        }
    }
}

pub fn prepare_for_focus() {
    // Release Present briefly (250ms) even when foreground FPS is configured very low.
    let boost_until = state::qpc_now().saturating_add(state::qpc_freq() / 4);
    FOCUS_BOOST_UNTIL.store(boost_until, Ordering::Release);
    set_our_window_in_focus(FocusType::Foreground, false);
}

#[inline]
pub fn is_this_our_handle(handle_to_check: HWND) -> bool {
    if handle_to_check == 0 {
        return false;
    }
    let cached = state::this_clients_handle();
    if cached != 0 && cached == handle_to_check {
        return true;
    }
    // PID fallback so splash-screen -> game-window transitions never trap client in Background FPS.
    let mut fg_pid: u32 = 0;
    unsafe {
        win32::GetWindowThreadProcessId(handle_to_check, &mut fg_pid);
    }
    let current_pid = unsafe { win32::GetCurrentProcessId() };
    if fg_pid == current_pid {
        // Only update cached main window handle if this foreground HWND is genuinely
        // the primary EVE main window, never an auxiliary modal/tool window.
        if state::is_eve_titled_main_window(handle_to_check)
            || (cached == 0 && state::is_valid_main_window(handle_to_check))
        {
            state::set_this_clients_handle(handle_to_check);
        }
        return true;
    }
    false
}

#[inline]
fn get_our_current_focus() -> FocusType {
    let focus = FocusType::from_u8(OUR_FOCUS.load(Ordering::Acquire));
    let timeout_ms = if focus == FocusType::Predicted {
        PREDICTED_FOCUS_TIMEOUT_MS.load(Ordering::Acquire) as f64
    } else {
        3000.0
    };
    let changed_at = FOCUS_CHANGED_AT.load(Ordering::Acquire);
    if changed_at == 0 || state::elapsed_ms(changed_at) >= timeout_ms {
        let fg_hwnd = unsafe { win32::GetForegroundWindow() };
        let actual = if is_this_our_handle(fg_hwnd) {
            FocusType::Foreground
        } else {
            FocusType::Background
        };
        set_our_window_in_focus(actual, true);
    }
    FocusType::from_u8(OUR_FOCUS.load(Ordering::Acquire))
}

#[inline]
fn current_frame_interval() -> f64 {
    if state::qpc_now() < FOCUS_BOOST_UNTIL.load(Ordering::Acquire) {
        return 0.0;
    }
    targets().interval_ms(get_our_current_focus())
}

fn throttle_the_frame() -> bool {
    let mut interval = current_frame_interval();
    if interval <= 0.0 {
        LAST_FRAME_TS.with(|c| c.set(0));
        return false;
    }
    let last_ts = LAST_FRAME_TS.with(|c| c.get());
    if last_ts == 0 {
        LAST_FRAME_TS.with(|c| c.set(state::qpc_now()));
        return true;
    }
    loop {
        interval = current_frame_interval();
        if interval <= 0.0 {
            LAST_FRAME_TS.with(|c| c.set(0));
            return false;
        }
        let remaining = interval - state::elapsed_ms(last_ts);
        if remaining <= 0.0 {
            break;
        }
        // Recheck focus and disable every <= 15 ms during long waits, then spin for sub-ms remainder.
        if remaining > 1.0 {
            let chunk = (remaining - 0.5).min(15.0);
            PRECISION_SLEEP.with(|cell| {
                let mut opt = cell.borrow_mut();
                let ps = opt.get_or_insert_with(PrecisionSleep::new);
                ps.sleep(chunk);
            });
        } else {
            for _ in 0..10 {
                core::hint::spin_loop();
            }
        }
    }
    LAST_FRAME_TS.with(|c| c.set(state::qpc_now()));
    true
}

struct DepthGuard;
impl Drop for DepthGuard {
    #[inline]
    fn drop(&mut self) {
        PRESENT_DEPTH.with(|c| c.set(c.get() - 1));
    }
}

unsafe extern "system" fn hooked_present(
    swap_chain: *mut c_void,
    sync_interval: u32,
    flags: u32,
) -> HRESULT {
    let orig_ptr = ORIGINAL_PRESENT.load(Ordering::Acquire);
    if orig_ptr.is_null() {
        return 0;
    }
    let original: PresentFn = core::mem::transmute(orig_ptr);
    let depth = PRESENT_DEPTH.with(|c| c.get());
    if depth != 0 || (flags & SKIP_THROTTLE_FLAGS) != 0 {
        return original(swap_chain, sync_interval, flags);
    }
    PRESENT_DEPTH.with(|c| c.set(depth + 1));
    let _guard = DepthGuard;
    let effective_sync = if throttle_the_frame() { 0 } else { sync_interval };
    original(swap_chain, effective_sync, flags)
}

unsafe extern "system" fn hooked_present1(
    swap_chain: *mut c_void,
    sync_interval: u32,
    flags: u32,
    parameters: *const c_void,
) -> HRESULT {
    let orig_ptr = ORIGINAL_PRESENT1.load(Ordering::Acquire);
    if orig_ptr.is_null() {
        return 0;
    }
    let original: Present1Fn = core::mem::transmute(orig_ptr);
    let depth = PRESENT_DEPTH.with(|c| c.get());
    if depth != 0 || (flags & SKIP_THROTTLE_FLAGS) != 0 {
        return original(swap_chain, sync_interval, flags, parameters);
    }
    PRESENT_DEPTH.with(|c| c.set(depth + 1));
    let _guard = DepthGuard;
    let effective_sync = if throttle_the_frame() { 0 } else { sync_interval };
    original(swap_chain, effective_sync, flags, parameters)
}

struct DummyWindow {
    hwnd: HWND,
    class_name: Vec<u16>,
    hinst: isize,
    owns_window: bool,
}

impl DummyWindow {
    fn create() -> Self {
        unsafe {
            let hinst = win32::GetModuleHandleW(null());
            let pid = win32::GetCurrentProcessId();
            let tid = win32::GetCurrentThreadId();
            let class_name = win32::to_wide_null(&format!("EveoRobinDummy_{pid}_{tid}"));
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(win32::DefWindowProcW),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: 0,
                hCursor: 0,
                hbrBackground: 0,
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: 0,
            };
            win32::RegisterClassExW(&wc);
            let hwnd = win32::CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                1,
                1,
                0,
                0,
                hinst,
                null_mut(),
            );
            if hwnd != 0 {
                return Self {
                    hwnd,
                    class_name,
                    hinst,
                    owns_window: true,
                };
            }
            // Fallback to the process main window handle if hidden dummy window creation fails.
            Self {
                hwnd: state::this_clients_handle(),
                class_name,
                hinst,
                owns_window: false,
            }
        }
    }
}

impl Drop for DummyWindow {
    fn drop(&mut self) {
        if self.owns_window {
            unsafe {
                if self.hwnd != 0 {
                    win32::DestroyWindow(self.hwnd);
                }
                win32::UnregisterClassW(self.class_name.as_ptr(), self.hinst);
            }
        }
    }
}

unsafe fn com_release(obj: *mut c_void) {
    if obj.is_null() {
        return;
    }
    let vtable = *(obj as *const *const *mut c_void);
    let release: ReleaseFn = core::mem::transmute(*vtable.add(2));
    release(obj);
}

unsafe fn patch_vtable_slot(
    entry: *mut *mut c_void,
    hook_fn: *mut c_void,
    orig_store: &AtomicPtr<c_void>,
    mark_installed: bool,
) -> bool {
    let current = *entry;
    if current == hook_fn {
        // Already hooked by us.
        if mark_installed {
            HOOKS_INSTALLED.store(true, Ordering::Release);
        }
        return true;
    }
    orig_store.store(current, Ordering::Release);
    let mut old_protect: u32 = 0;
    if win32::VirtualProtect(
        entry as *mut c_void,
        size_of::<usize>(),
        PAGE_EXECUTE_READWRITE,
        &mut old_protect,
    ) == 0
    {
        return false;
    }
    if mark_installed {
        HOOKS_INSTALLED.store(true, Ordering::Release);
    }
    let slot_atomic = &*(entry as *const AtomicPtr<c_void>);
    slot_atomic.swap(hook_fn, Ordering::AcqRel);
    let mut dummy: u32 = 0;
    win32::VirtualProtect(
        entry as *mut c_void,
        size_of::<usize>(),
        old_protect,
        &mut dummy,
    );
    true
}

/// Dynamically load `d3d11.dll`, spin up a temporary DX11 swap chain, and atomically
/// hook `IDXGISwapChain::Present` (vtable[8]) and `IDXGISwapChain1::Present1` (vtable[22]).
pub fn install_dx_hook() -> bool {
    FOCUS_CHANGED_AT.store(state::qpc_now(), Ordering::Release);

    unsafe {
        let d3d11_name = win32::to_wide_null("d3d11.dll");
        let mut d3d11 = win32::GetModuleHandleW(d3d11_name.as_ptr());
        if d3d11 == 0 {
            d3d11 = win32::LoadLibraryW(d3d11_name.as_ptr());
        }
        if d3d11 == 0 {
            return false;
        }

        let create_proc =
            win32::GetProcAddress(d3d11, b"D3D11CreateDeviceAndSwapChain\0".as_ptr());
        if create_proc.is_null() {
            return false;
        }
        let create_device_and_swap_chain: D3D11CreateDeviceAndSwapChainFn =
            core::mem::transmute(create_proc);

        let dummy = DummyWindow::create();
        if dummy.hwnd == 0 {
            return false;
        }

        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: 1,
                Height: 1,
                RefreshRate: DXGI_RATIONAL {
                    Numerator: 60,
                    Denominator: 1,
                },
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ScanlineOrdering: 0,
                Scaling: 0,
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 1,
            OutputWindow: dummy.hwnd,
            Windowed: 1,
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: 0,
        };

        let mut swap_chain: *mut c_void = null_mut();
        let mut device: *mut c_void = null_mut();
        let mut context: *mut c_void = null_mut();
        let mut feature_level: u32 = 0;

        let mut hr = create_device_and_swap_chain(
            null_mut(),
            D3D_DRIVER_TYPE_HARDWARE,
            0,
            0,
            null(),
            0,
            D3D11_SDK_VERSION,
            &desc,
            &mut swap_chain,
            &mut device,
            &mut feature_level,
            &mut context,
        );
        if hr < 0 || swap_chain.is_null() {
            swap_chain = null_mut();
            device = null_mut();
            context = null_mut();
            hr = create_device_and_swap_chain(
                null_mut(),
                D3D_DRIVER_TYPE_WARP,
                0,
                0,
                null(),
                0,
                D3D11_SDK_VERSION,
                &desc,
                &mut swap_chain,
                &mut device,
                &mut feature_level,
                &mut context,
            );
        }

        if hr < 0 || swap_chain.is_null() {
            com_release(context);
            com_release(device);
            com_release(swap_chain);
            return false;
        }

        let vtable = *(swap_chain as *const *mut *mut c_void);
        let present_entry = vtable.add(8);
        patch_vtable_slot(
            present_entry,
            hooked_present as *mut c_void,
            &ORIGINAL_PRESENT,
            true,
        );

        // Query IDXGISwapChain1 via COM vtable[0] (QueryInterface) and patch Present1 (vtable[22]).
        let query_interface: QueryInterfaceFn = core::mem::transmute(*vtable.add(0));
        let mut swap_chain1: *mut c_void = zeroed();
        if query_interface(swap_chain, &IID_IDXGISWAPCHAIN1, &mut swap_chain1) >= 0
            && !swap_chain1.is_null()
        {
            let ext_vtable = *(swap_chain1 as *const *mut *mut c_void);
            let present1_entry = ext_vtable.add(22);
            patch_vtable_slot(
                present1_entry,
                hooked_present1 as *mut c_void,
                &ORIGINAL_PRESENT1,
                false,
            );
            com_release(swap_chain1);
        }

        com_release(swap_chain);
        com_release(context);
        com_release(device);
        hooks_installed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fps_validation_and_intervals() {
        assert_eq!(validate_fps(0), 0);
        assert_eq!(validate_fps(-5), 0);
        assert_eq!(validate_fps(1), 1);
        assert_eq!(validate_fps(120), 120);
        assert_eq!(validate_fps(1000), 1000);
        assert_eq!(validate_fps(1001), 0);

        set_fps_targets(120, 25, 45);
        let t = targets();
        assert_eq!(t, FpsTargets { foreground: 120, background: 25, predicted: 45 });
        assert!((t.interval_ms(FocusType::Foreground) - (1000.0 / 120.0)).abs() < 1e-6);
        assert!((t.interval_ms(FocusType::Background) - 40.0).abs() < 1e-6);
        assert!((t.interval_ms(FocusType::Predicted) - (1000.0 / 45.0)).abs() < 1e-6);

        // When predicted == 0, Predicted focus falls back to background FPS.
        set_fps_targets(120, 25, 0);
        assert!((targets().interval_ms(FocusType::Predicted) - 40.0).abs() < 1e-6);

        // Disabled when foreground == 0 and background == 0.
        set_fps_targets(0, 0, 60);
        assert_eq!(targets().interval_ms(FocusType::Predicted), 0.0);
    }

    #[test]
    fn predicted_focus_ignores_one_lost_focus() {
        set_our_window_in_focus(FocusType::Predicted, false);
        assert_eq!(FocusType::from_u8(OUR_FOCUS.load(Ordering::Acquire)), FocusType::Predicted);
        // First non-reconcile Background transition is ignored.
        set_our_window_in_focus(FocusType::Background, false);
        assert_eq!(FocusType::from_u8(OUR_FOCUS.load(Ordering::Acquire)), FocusType::Predicted);
        // Second Background transition takes effect.
        set_our_window_in_focus(FocusType::Background, false);
        assert_eq!(FocusType::from_u8(OUR_FOCUS.load(Ordering::Acquire)), FocusType::Background);
    }
}
