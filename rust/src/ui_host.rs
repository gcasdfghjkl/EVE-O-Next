use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use serde_json::{json, Value};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LoadLibraryExW, LoadLibraryW,
    LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics, GetWindowRect,
    IsZoomed, LoadCursorW, PostMessageW, RegisterClassExW, SendMessageW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
    HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, ICON_BIG, ICON_SMALL,
    IDC_ARROW, MINMAXINFO, NCCALCSIZE_PARAMS, SM_CXICON, SM_CXSCREEN, SM_CXSMICON, SM_CYICON,
    SM_CYSCREEN, SM_CYSMICON, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_MAXIMIZE,
    SW_MINIMIZE, SW_RESTORE, SW_SHOW, WM_APP, WM_CLOSE, WM_GETMINMAXINFO, WM_NCCALCSIZE,
    WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_SETICON, WM_SIZE, WNDCLASSEXW, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use crate::win32_util::{
    configure_frameless_window_dwm, exe_dir, from_pwstr, from_wide, load_app_icon, to_wide,
};

pub const WM_UI_WEB_MESSAGE: u32 = WM_APP + 200;
pub const WM_UI_WINDOW_CLOSED: u32 = WM_APP + 201;

/// Embedded shared WebView2 frontend (`../ui/index.html`).
pub const EMBEDDED_UI_HTML: &str = include_str!("../../ui/index.html");

/// Load UI HTML from optional runtime override `<exe_dir>/ui/index.html`, else embedded HTML.
pub fn load_ui_html() -> String {
    let runtime_override = exe_dir().join("ui").join("index.html");
    if runtime_override.is_file() {
        if let Ok(text) = std::fs::read_to_string(&runtime_override) {
            if !text.trim().is_empty() {
                return resolve_artwork(&text);
            }
        }
    }
    resolve_artwork(EMBEDDED_UI_HTML)
}

fn resolve_artwork(html: &str) -> String {
    // NavigateToString has no file origin. Keep the browser demo's artwork
    // relative in source, and resolve it offline in the single-file build.
    let sky = crate::win32_util::base64_encode(include_bytes!("../../ui/orbit.webp"));
    html.replace("url('orbit.webp')", &format!("url('data:image/webp;base64,{sky}')"))
}

#[test]
fn standalone_webview_has_artwork_within_navigation_limit() {
    let page = resolve_artwork(EMBEDDED_UI_HTML);
    assert!(page.contains("url('data:image/webp;base64,UklGR"));
    assert!(!page.contains("orbit.webp"));
    assert!(page.encode_utf16().count() * 2 < 2 * 1024 * 1024);
}

// ============================================================================
// Pure-Rust Dynamic WebView2 COM FFI (ZERO MSVC .lib linker dependency!)
// Supports adjacent WebView2Loader.dll OR direct Edge EmbeddedBrowserWebView.dll!
// ============================================================================

type HRESULT = i32;

#[repr(C)]
struct IUnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct ICoreWebView2EnvironmentVtbl {
    base: IUnknownVtbl,
    create_controller: unsafe extern "system" fn(*mut c_void, HWND, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2ControllerVtbl {
    base: IUnknownVtbl,
    get_is_visible: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    put_is_visible: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    get_bounds: unsafe extern "system" fn(*mut c_void, *mut RECT) -> HRESULT,
    put_bounds: unsafe extern "system" fn(*mut c_void, RECT) -> HRESULT,
    _slots_7_to_23: [*const c_void; 17],
    close: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    get_core_webview2: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2Vtbl {
    base: IUnknownVtbl,
    get_settings: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    get_source: *const c_void,
    navigate: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    navigate_to_string: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    _slots_7_to_31: [*const c_void; 25],
    post_web_message_as_json: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    post_web_message_as_string: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    add_web_message_received: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2SettingsVtbl {
    base: IUnknownVtbl,
    _get_script: *const c_void,
    put_is_script_enabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    _get_web_msg: *const c_void,
    put_is_web_message_enabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    _get_dialogs: *const c_void,
    _put_dialogs: *const c_void,
    _get_status: *const c_void,
    put_is_status_bar_enabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    _get_devtools: *const c_void,
    put_are_dev_tools_enabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
    _get_ctx: *const c_void,
    put_are_default_context_menus_enabled: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2WebMessageReceivedEventArgsVtbl {
    base: IUnknownVtbl,
    get_source: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> HRESULT,
    get_web_message_as_json: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> HRESULT,
    try_get_web_message_as_string: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> HRESULT,
}

unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let vtbl = *(obj as *const *const IUnknownVtbl);
        ((*vtbl).release)(obj);
    }
}

unsafe fn com_add_ref(obj: *mut c_void) {
    if !obj.is_null() {
        let vtbl = *(obj as *const *const IUnknownVtbl);
        ((*vtbl).add_ref)(obj);
    }
}

// Generic COM callback object for Invoke(HRESULT, *mut c_void)
#[repr(C)]
struct HandlerVtbl {
    base: IUnknownVtbl,
    invoke: unsafe extern "system" fn(*mut c_void, HRESULT, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct GenericHandler {
    vtbl: *const HandlerVtbl,
    ref_count: AtomicU32,
    host_hwnd: HWND,
    notify_hwnd: HWND,
    kind: u8, // 0 = env created, 1 = controller created
}

static HANDLER_VTBL: HandlerVtbl = HandlerVtbl {
    base: IUnknownVtbl {
        query_interface: handler_qi,
        add_ref: handler_add_ref,
        release: handler_release,
    },
    invoke: handler_invoke,
};

const E_NOINTERFACE_HR: HRESULT = 0x8000_4002u32 as i32;
const E_POINTER_HR: HRESULT = 0x8000_4003u32 as i32;
const E_INVALIDARG_HR: HRESULT = 0x8007_0057u32 as i32;

const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_AGILE_OBJECT: GUID = GUID::from_u128(0x94ea2b94_e9cc_49e0_c0ff_ee64ca8f5b90);
// ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler = {4E8A3389-C9D8-4BD2-B6B5-124FEE6CC14D}
const IID_ENV_COMPLETED: GUID = GUID::from_u128(0x4e8a3389_c9d8_4bd2_b6b5_124fee6cc14d);
// ICoreWebView2CreateCoreWebView2ControllerCompletedHandler = {6C4819F3-C9B7-4260-8127-C9F5BDE7F68C}
const IID_CTRL_COMPLETED: GUID = GUID::from_u128(0x6c4819f3_c9b7_4260_8127_c9f5bde7f68c);
// ICoreWebView2WebMessageReceivedEventHandler = {57213F19-00E6-49FA-8E07-898EA01ECBD2}
const IID_WEB_MSG_RECEIVED: GUID = GUID::from_u128(0x57213f19_00e6_49fa_8e07_898ea01ecbd2);

#[inline]
fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

unsafe extern "system" fn handler_qi(this: *mut c_void, riid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER_HR;
    }
    if riid.is_null() {
        *out = ptr::null_mut();
        return E_INVALIDARG_HR;
    }
    let obj = &*(this as *const GenericHandler);
    let iid = &*riid;
    let supported = guid_eq(iid, &IID_IUNKNOWN)
        || guid_eq(iid, &IID_AGILE_OBJECT)
        || (obj.kind == 0 && guid_eq(iid, &IID_ENV_COMPLETED))
        || (obj.kind == 1 && guid_eq(iid, &IID_CTRL_COMPLETED));
    if !supported {
        *out = ptr::null_mut();
        return E_NOINTERFACE_HR;
    }
    *out = this;
    handler_add_ref(this);
    0
}

unsafe extern "system" fn handler_add_ref(this: *mut c_void) -> u32 {
    let obj = &*(this as *const GenericHandler);
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn handler_release(this: *mut c_void) -> u32 {
    let obj = &*(this as *const GenericHandler);
    let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(this as *mut GenericHandler));
        0
    } else {
        prev - 1
    }
}

// WebMessageReceived handler: Invoke(*mut c_void sender, *mut c_void args)
#[repr(C)]
struct WebMsgHandlerVtbl {
    base: IUnknownVtbl,
    invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct WebMsgHandler {
    vtbl: *const WebMsgHandlerVtbl,
    ref_count: AtomicU32,
    notify_hwnd: HWND,
}

static WEB_MSG_VTBL: WebMsgHandlerVtbl = WebMsgHandlerVtbl {
    base: IUnknownVtbl {
        query_interface: webmsg_qi,
        add_ref: webmsg_add_ref,
        release: webmsg_release,
    },
    invoke: webmsg_invoke,
};

unsafe extern "system" fn webmsg_qi(this: *mut c_void, riid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER_HR;
    }
    if riid.is_null() {
        *out = ptr::null_mut();
        return E_INVALIDARG_HR;
    }
    let iid = &*riid;
    let supported = guid_eq(iid, &IID_IUNKNOWN)
        || guid_eq(iid, &IID_AGILE_OBJECT)
        || guid_eq(iid, &IID_WEB_MSG_RECEIVED);
    if !supported {
        *out = ptr::null_mut();
        return E_NOINTERFACE_HR;
    }
    *out = this;
    webmsg_add_ref(this);
    0
}

unsafe extern "system" fn webmsg_add_ref(this: *mut c_void) -> u32 {
    let obj = &*(this as *const WebMsgHandler);
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn webmsg_release(this: *mut c_void) -> u32 {
    let obj = &*(this as *const WebMsgHandler);
    let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(this as *mut WebMsgHandler));
        0
    } else {
        prev - 1
    }
}

unsafe extern "system" fn webmsg_invoke(this: *mut c_void, _sender: *mut c_void, args: *mut c_void) -> HRESULT {
    if args.is_null() {
        return 0;
    }
    let obj = &*(this as *const WebMsgHandler);
    let vtbl = *(args as *const *const ICoreWebView2WebMessageReceivedEventArgsVtbl);

    let mut raw_ptr: *mut u16 = ptr::null_mut();
    let hr = ((*vtbl).try_get_web_message_as_string)(args, &mut raw_ptr);
    let text = if hr == 0 && !raw_ptr.is_null() {
        let s = from_pwstr(raw_ptr);
        CoTaskMemFree(raw_ptr as *const c_void);
        s
    } else {
        let mut json_ptr: *mut u16 = ptr::null_mut();
        let hr2 = ((*vtbl).get_web_message_as_json)(args, &mut json_ptr);
        if hr2 == 0 && !json_ptr.is_null() {
            let s = from_pwstr(json_ptr);
            CoTaskMemFree(json_ptr as *const c_void);
            s
        } else {
            return 0;
        }
    };

    if !text.is_empty() && obj.notify_hwnd != 0 {
        let raw = Box::into_raw(Box::new(text));
        if PostMessageW(obj.notify_hwnd, WM_UI_WEB_MESSAGE, 0, raw as LPARAM) == 0 {
            drop(Box::from_raw(raw));
        }
    }
    0
}

struct ActiveWebView {
    host_hwnd: HWND,
    notify_hwnd: HWND,
    controller: *mut c_void,
    webview: *mut c_void,
    js_ready: bool,
    pending_messages: Vec<String>,
}

thread_local! {
    static UI_CLASS_REGISTERED: RefCell<bool> = const { RefCell::new(false) };
    static ACTIVE_UI: RefCell<Option<ActiveWebView>> = const { RefCell::new(None) };
}

unsafe extern "system" fn handler_invoke(this: *mut c_void, hr: HRESULT, obj_ptr: *mut c_void) -> HRESULT {
    if hr < 0 || obj_ptr.is_null() {
        return 0;
    }
    let h = &*(this as *const GenericHandler);
    if h.kind == 0 {
        // Environment created -> create controller for host_hwnd
        let still_alive = ACTIVE_UI.with(|u| u.borrow().as_ref().map(|a| a.host_hwnd == h.host_hwnd).unwrap_or(false));
        if !still_alive {
            return 0;
        }
        let env_vtbl = *(obj_ptr as *const *const ICoreWebView2EnvironmentVtbl);
        let ctrl_handler = Box::into_raw(Box::new(GenericHandler {
            vtbl: &HANDLER_VTBL,
            ref_count: AtomicU32::new(1),
            host_hwnd: h.host_hwnd,
            notify_hwnd: h.notify_hwnd,
            kind: 1,
        }));
        let _ = ((*env_vtbl).create_controller)(obj_ptr, h.host_hwnd, ctrl_handler as *mut c_void);
        handler_release(ctrl_handler as *mut c_void);
    } else if h.kind == 1 {
        // Controller created!
        let still_alive = ACTIVE_UI.with(|u| u.borrow().as_ref().map(|a| a.host_hwnd == h.host_hwnd).unwrap_or(false));
        if !still_alive {
            let ctrl_vtbl = *(obj_ptr as *const *const ICoreWebView2ControllerVtbl);
            let _ = ((*ctrl_vtbl).close)(obj_ptr);
            return 0;
        }
        com_add_ref(obj_ptr);
        let ctrl_vtbl = *(obj_ptr as *const *const ICoreWebView2ControllerVtbl);

        let mut webview: *mut c_void = ptr::null_mut();
        let hr2 = ((*ctrl_vtbl).get_core_webview2)(obj_ptr, &mut webview);
        if hr2 < 0 || webview.is_null() {
            com_release(obj_ptr);
            return 0;
        }

        // Fit controller bounds to host window
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(h.host_hwnd, &mut rc);
        let _ = ((*ctrl_vtbl).put_bounds)(obj_ptr, rc);
        let _ = ((*ctrl_vtbl).put_is_visible)(obj_ptr, 1);

        let wv_vtbl = *(webview as *const *const ICoreWebView2Vtbl);

        // Configure settings
        let mut settings: *mut c_void = ptr::null_mut();
        if ((*wv_vtbl).get_settings)(webview, &mut settings) == 0 && !settings.is_null() {
            let sv = *(settings as *const *const ICoreWebView2SettingsVtbl);
            let _ = ((*sv).put_is_script_enabled)(settings, 1);
            let _ = ((*sv).put_is_web_message_enabled)(settings, 1);
            let _ = ((*sv).put_is_status_bar_enabled)(settings, 0);
            let _ = ((*sv).put_are_default_context_menus_enabled)(settings, 0);
            com_release(settings);
        }

        // Register WebMessageReceived handler
        let msg_handler = Box::into_raw(Box::new(WebMsgHandler {
            vtbl: &WEB_MSG_VTBL,
            ref_count: AtomicU32::new(1),
            notify_hwnd: h.notify_hwnd,
        }));
        let mut token = 0i64;
        let _ = ((*wv_vtbl).add_web_message_received)(webview, msg_handler as *mut c_void, &mut token);
        webmsg_release(msg_handler as *mut c_void);

        // Load HTML
        let html = load_ui_html();
        let w_html = to_wide(&html);
        let _ = ((*wv_vtbl).navigate_to_string)(webview, w_html.as_ptr());

        // Store COM pointers; wait until JS sends its bootstrap `getState` before flushing queued messages
        // (`NavigateToString` is asynchronous, so posting before document load would drop messages on `about:blank`).
        ACTIVE_UI.with(|u| {
            if let Some(ref mut active) = *u.borrow_mut() {
                active.controller = obj_ptr;
                active.webview = webview;
            }
        });
    }
    0
}

type FnCreateCoreWebView2EnvironmentWithOptions = unsafe extern "system" fn(
    browser_executable_folder: *const u16,
    user_data_folder: *const u16,
    environment_options: *mut c_void,
    handler: *mut c_void,
) -> HRESULT;

type FnCreateWebViewEnvironmentWithOptionsInternal = unsafe extern "system" fn(
    check_running_instance: BOOL,
    runtime_type: i32,
    user_data_folder: *const u16,
    environment_options: *mut c_void,
    handler: *mut c_void,
) -> HRESULT;

fn find_embedded_webview2_dll() -> Option<PathBuf> {
    let reg_subkeys = [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"),
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"),
    ];
    for (root, subkey) in reg_subkeys {
        if let Some(pv) = read_reg_string(root, subkey, "pv") {
            let candidates = [
                PathBuf::from(format!(r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\{}\EBWebView\x64\EmbeddedBrowserWebView.dll", pv)),
                PathBuf::from(format!(r"C:\Program Files\Microsoft\EdgeWebView\Application\{}\EBWebView\x64\EmbeddedBrowserWebView.dll", pv)),
            ];
            for c in candidates {
                if c.is_file() {
                    return Some(c);
                }
            }
        }
    }
    None
}

fn read_reg_string(root: windows_sys::Win32::System::Registry::HKEY, subkey: &str, value_name: &str) -> Option<String> {
    unsafe {
        let mut hkey = 0;
        let wsub = to_wide(subkey);
        if RegOpenKeyExW(root, wsub.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let wval = to_wide(value_name);
        let mut buf = [0u16; 260];
        let mut cb = (buf.len() * 2) as u32;
        let mut rtype = 0u32;
        let status = RegQueryValueExW(hkey, wval.as_ptr(), ptr::null(), &mut rtype, buf.as_mut_ptr() as *mut u8, &mut cb);
        RegCloseKey(hkey);
        if status == 0 && cb >= 2 {
            Some(from_wide(&buf[..(cb as usize / 2)]))
        } else {
            None
        }
    }
}

static CACHED_LOADER_MOD: AtomicIsize = AtomicIsize::new(0);
static CACHED_EB_MOD: AtomicIsize = AtomicIsize::new(0);

unsafe fn start_webview2_environment(host_hwnd: HWND, notify_hwnd: HWND, user_data_dir: &PathBuf) -> Result<(), String> {
    let _ = std::fs::create_dir_all(user_data_dir);
    let w_udf = to_wide(&user_data_dir.to_string_lossy());

    let handler = Box::into_raw(Box::new(GenericHandler {
        vtbl: &HANDLER_VTBL,
        ref_count: AtomicU32::new(1),
        host_hwnd,
        notify_hwnd,
        kind: 0,
    }));

    // 1. Prefer adjacent WebView2Loader.dll if present next to EXE (cached across tray opens)
    let mut loader_mod = CACHED_LOADER_MOD.load(Ordering::Acquire);
    if loader_mod == 0 {
        let adj_loader = exe_dir().join("WebView2Loader.dll");
        loader_mod = if adj_loader.is_file() {
            LoadLibraryW(to_wide(&adj_loader.to_string_lossy()).as_ptr())
        } else {
            LoadLibraryW(to_wide("WebView2Loader.dll").as_ptr())
        };
        if loader_mod != 0 {
            CACHED_LOADER_MOD.store(loader_mod, Ordering::Release);
        }
    }
    if loader_mod != 0 {
        if let Some(p) = GetProcAddress(loader_mod, b"CreateCoreWebView2EnvironmentWithOptions\0".as_ptr()) {
            let create_fn: FnCreateCoreWebView2EnvironmentWithOptions = std::mem::transmute(p);
            let hr = create_fn(ptr::null(), w_udf.as_ptr(), ptr::null_mut(), handler as *mut c_void);
            handler_release(handler as *mut c_void);
            if hr >= 0 {
                return Ok(());
            }
            return Err(format!("WebView2Loader CreateCoreWebView2EnvironmentWithOptions failed: 0x{:08X}", hr));
        }
    }

    // 2. Zero-DLL fallback: load Edge's built-in EmbeddedBrowserWebView.dll directly (cached across tray opens)!
    let mut h_mod = CACHED_EB_MOD.load(Ordering::Acquire);
    if h_mod == 0 {
        if let Some(dll_path) = find_embedded_webview2_dll() {
            let w_dll = to_wide(&dll_path.to_string_lossy());
            h_mod = LoadLibraryExW(
                w_dll.as_ptr(),
                0,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            );
            if h_mod != 0 {
                CACHED_EB_MOD.store(h_mod, Ordering::Release);
            }
        }
    }
    if h_mod != 0 {
        if let Some(p) = GetProcAddress(h_mod, b"CreateWebViewEnvironmentWithOptionsInternal\0".as_ptr()) {
            let create_fn: FnCreateWebViewEnvironmentWithOptionsInternal = std::mem::transmute(p);
            let hr = create_fn(1, 0, w_udf.as_ptr(), ptr::null_mut(), handler as *mut c_void);
            handler_release(handler as *mut c_void);
            if hr >= 0 {
                return Ok(());
            }
            return Err(format!("EmbeddedBrowserWebView CreateWebViewEnvironmentWithOptionsInternal failed: 0x{:08X}", hr));
        }
    }

    handler_release(handler as *mut c_void);
    Err("Microsoft Edge WebView2 Runtime not found".into())
}

/// Manages the lazily-created, auto-destroyed Win32 + WebView2 Settings UI host.
/// When closed with `minimizeToTray == true`, completely releases `ICoreWebView2Controller`
/// and destroys the host HWND so idle memory stays ultra-low!
pub struct UiHost {
    notify_hwnd: HWND,
    user_data_dir: PathBuf,
}

impl UiHost {
    pub fn new(notify_hwnd: HWND, base_dir: PathBuf) -> Self {
        Self {
            notify_hwnd,
            user_data_dir: base_dir.join("Cache").join("WebView2"),
        }
    }

    pub fn is_open(&self) -> bool {
        ACTIVE_UI.with(|u| u.borrow().is_some())
    }

    pub fn open_or_focus(&mut self) -> Result<(), String> {
        let existing = ACTIVE_UI.with(|u| u.borrow().as_ref().map(|a| a.host_hwnd));
        if let Some(hwnd) = existing {
            unsafe {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
            return Ok(());
        }

        ensure_ui_class();
        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            let cls = to_wide("EveONextUiHostClass");
            let title = to_wide(&format!("EVE-O Next v{}", env!("CARGO_PKG_VERSION")));
            let w = 1240;
            let h = 790;
            let scr_w = GetSystemMetrics(SM_CXSCREEN).max(1280);
            let scr_h = GetSystemMetrics(SM_CYSCREEN).max(800);
            let x = ((scr_w - w) / 2).max(20);
            let y = ((scr_h - h) / 2).max(20);
            // Modern frameless borderless window: no WS_CAPTION / traditional WinForm chrome
            let style = WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU;
            let hwnd = CreateWindowExW(
                0,
                cls.as_ptr(),
                title.as_ptr(),
                style,
                x,
                y,
                w,
                h,
                0,
                0,
                hinst,
                ptr::null(),
            );
            if hwnd == 0 {
                return Err("Failed to create UI host window".into());
            }
            let icon_big = load_app_icon(GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON));
            let icon_sm = load_app_icon(GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            if icon_big != 0 {
                SendMessageW(hwnd, WM_SETICON, ICON_BIG as WPARAM, icon_big as LPARAM);
            }
            if icon_sm != 0 {
                SendMessageW(hwnd, WM_SETICON, ICON_SMALL as WPARAM, icon_sm as LPARAM);
            }
            configure_frameless_window_dwm(hwnd);
            SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );

            ACTIVE_UI.with(|u| {
                *u.borrow_mut() = Some(ActiveWebView {
                    host_hwnd: hwnd,
                    notify_hwnd: self.notify_hwnd,
                    controller: ptr::null_mut(),
                    webview: ptr::null_mut(),
                    js_ready: false,
                    pending_messages: Vec::new(),
                });
            });

            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);

            if let Err(e) = start_webview2_environment(hwnd, self.notify_hwnd, &self.user_data_dir) {
                self.destroy();
                return Err(e);
            }
        }
        Ok(())
    }

    /// Completely closes and releases `ICoreWebView2Controller` + `ICoreWebView2` and destroys the HWND!
    pub fn destroy(&mut self) {
        let prev = ACTIVE_UI.with(|u| u.borrow_mut().take());
        if let Some(active) = prev {
            unsafe {
                if !active.controller.is_null() {
                    let vtbl = *(active.controller as *const *const ICoreWebView2ControllerVtbl);
                    let _ = ((*vtbl).close)(active.controller);
                    com_release(active.controller);
                }
                if !active.webview.is_null() {
                    com_release(active.webview);
                }
                if active.host_hwnd != 0 {
                    DestroyWindow(active.host_hwnd);
                }
            }
        }
    }

    /// Mark the frontend JS listener as ready (called upon first incoming web message from JS)
    /// and flush any queued messages that were posted before document navigation completed.
    pub fn mark_js_ready(&self) {
        ACTIVE_UI.with(|u| {
            if let Some(ref mut active) = *u.borrow_mut() {
                if !active.js_ready && !active.webview.is_null() {
                    active.js_ready = true;
                    let queued = std::mem::take(&mut active.pending_messages);
                    unsafe {
                        let vtbl = *(active.webview as *const *const ICoreWebView2Vtbl);
                        for msg in queued {
                            let wm = to_wide(&msg);
                            let _ = ((*vtbl).post_web_message_as_json)(active.webview, wm.as_ptr());
                        }
                    }
                }
            }
        });
    }

    pub fn post_json(&self, json_str: &str) {
        ACTIVE_UI.with(|u| {
            if let Some(ref mut active) = *u.borrow_mut() {
                if active.js_ready && !active.webview.is_null() {
                    let w = to_wide(json_str);
                    unsafe {
                        let vtbl = *(active.webview as *const *const ICoreWebView2Vtbl);
                        let _ = ((*vtbl).post_web_message_as_json)(active.webview, w.as_ptr());
                    }
                } else if active.pending_messages.len() < 16 {
                    active.pending_messages.push(json_str.to_string());
                }
            }
        });
    }

    pub fn send_response(&self, id: &str, result: Result<Value, String>) {
        let msg = match result {
            Ok(data) => json!({ "type": "response", "id": id, "ok": true, "data": data, "error": Value::Null }),
            Err(err) => json!({ "type": "response", "id": id, "ok": false, "data": Value::Null, "error": err }),
        };
        if let Ok(s) = serde_json::to_string(&msg) {
            self.post_json(&s);
        }
    }

    pub fn push_state(&self, snapshot: &impl serde::Serialize) {
        if !self.is_open() {
            return;
        }
        let msg = json!({ "type": "state", "data": snapshot });
        if let Ok(s) = serde_json::to_string(&msg) {
            self.post_json(&s);
        }
    }

    #[allow(dead_code)]
    pub fn push_toast(&self, level: &str, message: &str) {
        if !self.is_open() {
            return;
        }
        let msg = json!({ "type": "toast", "level": level, "message": message });
        if let Ok(s) = serde_json::to_string(&msg) {
            self.post_json(&s);
        }
    }

    pub fn active_host_hwnd() -> Option<HWND> {
        ACTIVE_UI.with(|u| u.borrow().as_ref().map(|a| a.host_hwnd))
    }

    pub fn start_drag_active() {
        if let Some(hwnd) = Self::active_host_hwnd() {
            unsafe {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
            }
        }
    }

    pub fn start_resize_active(edge: &str) {
        let ht = match edge {
            "n" => HTTOP,
            "s" => HTBOTTOM,
            "e" => HTRIGHT,
            "w" => HTLEFT,
            "nw" => HTTOPLEFT,
            "ne" => HTTOPRIGHT,
            "sw" => HTBOTTOMLEFT,
            "se" => HTBOTTOMRIGHT,
            _ => return,
        };
        if let Some(hwnd) = Self::active_host_hwnd() {
            unsafe {
                if IsZoomed(hwnd) != 0 {
                    return;
                }
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, ht as WPARAM, 0);
            }
        }
    }

    pub fn minimize_active() {
        if let Some(hwnd) = Self::active_host_hwnd() {
            unsafe {
                ShowWindow(hwnd, SW_MINIMIZE);
            }
        }
    }

    pub fn toggle_maximize_active() {
        if let Some(hwnd) = Self::active_host_hwnd() {
            unsafe {
                if IsZoomed(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_MAXIMIZE);
                }
            }
        }
    }

    pub fn request_close_active() {
        if let Some(hwnd) = Self::active_host_hwnd() {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
}

impl Drop for UiHost {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn ensure_ui_class() {
    UI_CLASS_REGISTERED.with(|reg| {
        if *reg.borrow() {
            return;
        }
        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            let cls = to_wide("EveONextUiHostClass");
            let icon_big = load_app_icon(GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON));
            let icon_sm = load_app_icon(GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(ui_host_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: icon_big,
                hCursor: LoadCursorW(0, IDC_ARROW),
                hbrBackground: 0,
                lpszMenuName: ptr::null(),
                lpszClassName: cls.as_ptr(),
                hIconSm: icon_sm,
            };
            RegisterClassExW(&wc);
        }
        *reg.borrow_mut() = true;
    });
}

unsafe extern "system" fn ui_host_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            if wparam != 0 {
                // Remove entire traditional Win32 non-client frame; when maximized, clamp cleanly to monitor work area
                if IsZoomed(hwnd) != 0 {
                    let params = &mut *(lparam as *mut NCCALCSIZE_PARAMS);
                    let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    if hmon != 0 {
                        let mut mi: MONITORINFO = std::mem::zeroed();
                        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                        if GetMonitorInfoW(hmon, &mut mi) != 0 {
                            params.rgrc[0] = mi.rcWork;
                        }
                    }
                }
                return 0;
            }
            return 0;
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam as *mut MINMAXINFO);
            mmi.ptMinTrackSize = POINT { x: 980, y: 620 };
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if hmon != 0 {
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(hmon, &mut mi) != 0 {
                    mmi.ptMaxPosition = POINT {
                        x: mi.rcWork.left - mi.rcMonitor.left,
                        y: mi.rcWork.top - mi.rcMonitor.top,
                    };
                    mmi.ptMaxSize = POINT {
                        x: mi.rcWork.right - mi.rcWork.left,
                        y: mi.rcWork.bottom - mi.rcWork.top,
                    };
                }
            }
            return 0;
        }
        WM_NCHITTEST => {
            if IsZoomed(hwnd) == 0 {
                let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetWindowRect(hwnd, &mut rc);
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let b = 6;
                let left = x < rc.left + b;
                let right = x >= rc.right - b;
                let top = y < rc.top + b;
                let bottom = y >= rc.bottom - b;
                if top && left { return HTTOPLEFT as LRESULT; }
                if top && right { return HTTOPRIGHT as LRESULT; }
                if bottom && left { return HTBOTTOMLEFT as LRESULT; }
                if bottom && right { return HTBOTTOMRIGHT as LRESULT; }
                if left { return HTLEFT as LRESULT; }
                if right { return HTRIGHT as LRESULT; }
                if top { return HTTOP as LRESULT; }
                if bottom { return HTBOTTOM as LRESULT; }
            }
            return HTCLIENT as LRESULT;
        }
        WM_SIZE => {
            ACTIVE_UI.with(|u| {
                if let Ok(guard) = u.try_borrow() {
                    if let Some(ref active) = *guard {
                        if active.host_hwnd == hwnd && !active.controller.is_null() {
                            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                            GetClientRect(hwnd, &mut rc);
                            let vtbl = *(active.controller as *const *const ICoreWebView2ControllerVtbl);
                            let _ = ((*vtbl).put_bounds)(active.controller, rc);
                        }
                    }
                }
            });
            return 0;
        }
        WM_CLOSE => {
            let notify = ACTIVE_UI.with(|u| u.borrow().as_ref().map(|a| a.notify_hwnd).unwrap_or(0));
            if notify != 0 {
                PostMessageW(notify, WM_UI_WINDOW_CLOSED, 0, 0);
            }
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
