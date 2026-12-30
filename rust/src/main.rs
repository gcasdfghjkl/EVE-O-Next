#![windows_subsystem = "windows"]

mod combat_log;
mod config;
mod cpu_affinity;
mod discovery;
mod hotkeys;
mod manager;
mod portrait_cache;
mod robin_client;
mod thumbnail;
mod ui_host;
mod wasapi_audio;
mod win32_util;

use std::cell::RefCell;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HWND, INVALID_HANDLE_VALUE, LPARAM,
    LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CreateMutexW, Sleep};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    GetSystemMetrics, GetWindowThreadProcessId, KillTimer, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
    TrackPopupMenu, TranslateMessage, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
    MSG, MSGFLT_ALLOW, PM_REMOVE, SM_CXSMICON, SM_CYSMICON, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE,
    WM_ENDSESSION, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW,
};

use crate::combat_log::{parse_eve_log_line, CombatEngine};
use crate::config::{CombatConfig, ConfigStore};
use crate::cpu_affinity::query_cpu_topology;
use crate::hotkeys::WM_HOTKEY_ACTION;
use crate::manager::AppManager;
use crate::thumbnail::{
    run_dwm_synthetic_self_test, WM_REGION_CHANGED, WM_THUMB_ACTIVATE, WM_THUMB_CONTEXT_CMD,
    unpack_drag_point, WM_THUMB_DRAG_END, WM_THUMB_DRAG_MOVE, WM_THUMB_DRAG_START,
    WM_THUMB_DRAG_SINGLE, WM_THUMB_HOVER_ENTER,
    WM_THUMB_HOVER_LEAVE, WM_THUMB_MINIMIZE, WM_THUMB_RETURN_NON_EVE, WM_THUMB_TOGGLE_SELECT,
};
use crate::ui_host::{UiHost, EMBEDDED_UI_HTML, WM_UI_WEB_MESSAGE, WM_UI_WINDOW_CLOSED};
use crate::win32_util::{
    get_full_process_path_from_pid, get_process_cpu_ms, get_process_memory_mb, load_app_icon,
    to_wide, OwnedHandle,
};

const WM_TRAY_CALLBACK: u32 = WM_APP + 10;
const TIMER_TICK_ID: usize = 1;
const TIMER_UI_PUSH_ID: usize = 2;
const TIMER_BENCH_EXIT_ID: usize = 3;

const TRAY_CMD_OPEN_UI: u32 = 2001;
const TRAY_CMD_TOGGLE_HIDE: u32 = 2002;
const TRAY_CMD_MINIMIZE_ALL: u32 = 2003;
const TRAY_CMD_EXIT: u32 = 2004;
const TRAY_CMD_PROFILE_BASE: u32 = 3000;

static WM_TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);
static WM_SHOW_UI_MSG: AtomicU32 = AtomicU32::new(0);
static WM_QUIT_INSTANCE_MSG: AtomicU32 = AtomicU32::new(0);

struct RuntimeContext {
    manager: AppManager,
    ui: UiHost,
    ctrl_hwnd: HWND,
    tray_added: bool,
    last_tray_retry: Instant,
    bench_idle_start: Option<Instant>,
    bench_startup_ms: f64,
}

thread_local! {
    static CTX: RefCell<Option<RuntimeContext>> = const { RefCell::new(None) };
}

fn attach_console_if_needed() {
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h == 0 || h == INVALID_HANDLE_VALUE {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() {
    let process_start = Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--version" || a == "-V") {
        attach_console_if_needed();
        println!("EVE-O Next v{} (Author: black meow cat)", env!("CARGO_PKG_VERSION"));
        std::process::exit(0);
    }

    if args.iter().any(|a| a == "--self-test") {
        attach_console_if_needed();
        let code = run_self_test();
        std::process::exit(code);
    }

    if let Some(pos) = args.iter().position(|a| a == "--bench-combat") {
        attach_console_if_needed();
        let lines: usize = args
            .get(pos + 1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(50_000);
        run_bench_combat(lines);
        std::process::exit(0);
    }

    if let Some(pos) = args.iter().position(|a| a == "--bench-idle") {
        attach_console_if_needed();
        let secs: u64 = args
            .get(pos + 1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(3);
        run_gui_app(process_start, false, Some(secs));
        std::process::exit(0);
    }

    let open_ui_on_start = args.iter().any(|a| a == "--no-tray-start");

    // Per-session single-instance coordination:
    // - Same executable path already running -> wake its UI & re-ensure its tray icon.
    // - Different executable path running (e.g. a stray dist/ build) -> ask it to quit cleanly so
    //   this installation directory (and its Profiles) takes over cleanly.
    let show_msg = unsafe { RegisterWindowMessageW(to_wide("EVE_O_NEXT_SHOW_UI").as_ptr()) };
    let quit_msg = unsafe { RegisterWindowMessageW(to_wide("EVE_O_NEXT_QUIT").as_ptr()) };
    WM_SHOW_UI_MSG.store(show_msg, Ordering::Release);
    WM_QUIT_INSTANCE_MSG.store(quit_msg, Ordering::Release);

    let mutex_name = to_wide("Local\\EVE-O-Next-Rust-Mutex");
    let mut mutex_handle = unsafe { CreateMutexW(ptr::null(), 1, mutex_name.as_ptr()) };
    let mut last_err = unsafe { GetLastError() };
    if mutex_handle == 0 || last_err == ERROR_ALREADY_EXISTS || last_err == ERROR_ACCESS_DENIED {
        let mut replaced_foreign = false;
        unsafe {
            let ctrl_cls = to_wide("EveONextControllerClass");
            let existing = FindWindowW(ctrl_cls.as_ptr(), ptr::null());
            if existing != 0 {
                let mut existing_pid = 0u32;
                GetWindowThreadProcessId(existing, &mut existing_pid);
                let my_exe = std::env::current_exe()
                    .ok()
                    .map(|p| p.to_string_lossy().to_ascii_lowercase());
                let other_exe = get_full_process_path_from_pid(existing_pid)
                    .map(|s| s.to_ascii_lowercase());
                let is_different_install = match (&my_exe, &other_exe) {
                    (Some(a), Some(b)) => a != b,
                    _ => false,
                };
                if is_different_install {
                    if quit_msg != 0 {
                        let _ = PostMessageW(existing, quit_msg, 0, 0);
                    }
                    let _ = PostMessageW(existing, WM_CLOSE, 0, 0);
                    let _ = PostMessageW(existing, 0x0012, 0, 0); // WM_QUIT fallback for older builds
                    if mutex_handle != 0 {
                        windows_sys::Win32::Foundation::CloseHandle(mutex_handle);
                    }
                    for _ in 0..30 {
                        Sleep(50);
                        if FindWindowW(ctrl_cls.as_ptr(), ptr::null()) == 0 {
                            break;
                        }
                    }
                    mutex_handle = CreateMutexW(ptr::null(), 1, mutex_name.as_ptr());
                    last_err = GetLastError();
                    replaced_foreign = mutex_handle != 0
                        && last_err != ERROR_ALREADY_EXISTS
                        && last_err != ERROR_ACCESS_DENIED;
                }
            }
            if !replaced_foreign {
                let existing = FindWindowW(ctrl_cls.as_ptr(), ptr::null());
                if existing != 0 && show_msg != 0 {
                    let _ = PostMessageW(existing, show_msg, 0, 0);
                }
                if mutex_handle != 0 {
                    windows_sys::Win32::Foundation::CloseHandle(mutex_handle);
                }
                std::process::exit(0);
            }
        }
    }
    let _mutex_guard = OwnedHandle(mutex_handle);

    run_gui_app(process_start, open_ui_on_start, None);
}

fn run_gui_app(process_start: Instant, force_open_ui: bool, bench_idle_secs: Option<u64>) {
    unsafe {
        let _ = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
    }

    let ctrl_hwnd = create_controller_window();
    if ctrl_hwnd == 0 {
        unsafe { CoUninitialize(); }
        return;
    }
    unsafe {
        let tb_msg = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());
        WM_TASKBAR_CREATED_MSG.store(tb_msg, Ordering::Release);
        for allowed in [
            tb_msg,
            WM_SHOW_UI_MSG.load(Ordering::Acquire),
            WM_QUIT_INSTANCE_MSG.load(Ordering::Acquire),
        ] {
            if allowed != 0 {
                let _ = ChangeWindowMessageFilterEx(ctrl_hwnd, allowed, MSGFLT_ALLOW, ptr::null_mut());
            }
        }
    }

    let mut manager = AppManager::new(ctrl_hwnd);
    let base_dir = manager.config.base_dir.clone();
    let mut ui = UiHost::new(ctrl_hwnd, base_dir);
    let refresh_ms = manager.config.profile.thumbnail_refresh_ms.clamp(100, 2000);
    let minimize_to_tray = manager.config.profile.minimize_to_tray;

    let tray_added = ensure_tray_icon(ctrl_hwnd);
    manager.tick();

    let startup_ms = process_start.elapsed().as_secs_f64() * 1000.0;

    // Never start completely invisible if tray registration was blocked (e.g. Low-Integrity / early Explorer startup)
    if bench_idle_secs.is_none() && (force_open_ui || !minimize_to_tray || !tray_added) {
        let _ = ui.open_or_focus();
    }

    CTX.with(|c| {
        *c.borrow_mut() = Some(RuntimeContext {
            manager,
            ui,
            ctrl_hwnd,
            tray_added,
            last_tray_retry: Instant::now(),
            bench_idle_start: bench_idle_secs.map(|_| Instant::now()),
            bench_startup_ms: startup_ms,
        });
    });

    unsafe {
        SetTimer(ctrl_hwnd, TIMER_TICK_ID, refresh_ms, None);
        SetTimer(ctrl_hwnd, TIMER_UI_PUSH_ID, 250, None); // <= 4 Hz UI state push
        if let Some(secs) = bench_idle_secs {
            SetTimer(ctrl_hwnd, TIMER_BENCH_EXIT_ID, (secs.max(1) as u32) * 1000, None);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        KillTimer(ctrl_hwnd, TIMER_TICK_ID);
        KillTimer(ctrl_hwnd, TIMER_UI_PUSH_ID);
        if bench_idle_secs.is_some() {
            KillTimer(ctrl_hwnd, TIMER_BENCH_EXIT_ID);
        }
    }

    // Clean shutdown
    CTX.with(|c| {
        if let Some(mut ctx) = c.borrow_mut().take() {
            ctx.ui.destroy();
            if ctx.tray_added {
                remove_tray_icon(ctx.ctrl_hwnd);
            }
            ctx.manager.hotkeys.clear();
            ctx.manager.cpu_affinity.reset_all();
            ctx.manager.wasapi.restore_all();
            ctx.manager.robin.reset_all();
            ctx.manager.thumbnails.clear();
            ctx.manager.region_windows.clear();
            let _ = ctx.manager.config.save_profile();
            let _ = ctx.manager.config.save_global();
        }
    });

    unsafe {
        DestroyWindow(ctrl_hwnd);
        CoUninitialize();
    }
}

fn create_controller_window() -> HWND {
    unsafe {
        let hinst = GetModuleHandleW(ptr::null());
        let cls = to_wide("EveONextControllerClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(controller_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: 0,
            hCursor: 0,
            hbrBackground: 0,
            lpszMenuName: ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: 0,
        };
        RegisterClassExW(&wc);
        CreateWindowExW(
            0,
            cls.as_ptr(),
            to_wide("EVE-O Next Controller").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            hinst,
            ptr::null(),
        )
    }
}

fn build_tray_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_CALLBACK;
        nid.hIcon = load_app_icon(GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        let tip = to_wide(&format!("EVE-O Next v{}", env!("CARGO_PKG_VERSION")));
        let copy_len = tip.len().min(nid.szTip.len() - 1);
        nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
        nid
    }
}

fn ensure_tray_icon(hwnd: HWND) -> bool {
    let nid = build_tray_nid(hwnd);
    register_tray_icon(|op| {
        let ok = unsafe { Shell_NotifyIconW(op, &nid) != 0 };
        #[cfg(test)]
        if op == NIM_ADD && ok {
            tests::TRAY_ADDS.set(tests::TRAY_ADDS.get() + 1);
        }
        ok
    })
}

fn register_tray_icon(mut notify: impl FnMut(u32) -> bool) -> bool {
    // BitDock can acknowledge MODIFY for a missing icon. Always send ADD first;
    // Explorer rejects a duplicate (hWnd, uID), in which case update it in place.
    if notify(NIM_ADD) || notify(NIM_MODIFY) {
        return true;
    }
    // Clean up any stale shell slot and retry NIM_ADD once.
    notify(NIM_DELETE);
    notify(NIM_ADD)
}

fn remove_tray_icon(hwnd: HWND) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

unsafe fn show_tray_menu(hwnd: HWND) {
    let (all_hidden, profiles, active_prof, lang) = CTX.with(|c| {
        if let Ok(guard) = c.try_borrow() {
            if let Some(ref ctx) = *guard {
                return (
                    ctx.manager.all_thumbnails_hidden,
                    ctx.manager.config.global.profiles.clone(),
                    ctx.manager.config.global.active_profile.clone(),
                    ctx.manager.config.global.language.clone(),
                );
            }
        }
        (false, Vec::new(), String::new(), "zh-CN".to_string())
    });
    let en = lang == "en";

    let menu = CreatePopupMenu();
    if menu == 0 {
        return;
    }
    AppendMenuW(
        menu,
        MF_STRING,
        TRAY_CMD_OPEN_UI as usize,
        to_wide(if en { "Open EVE-O Next" } else { "打开 EVE-O Next 主界面" }).as_ptr(),
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    let hide_label = match (en, all_hidden) {
        (true, true) => "Show All Thumbnails",
        (true, false) => "Hide All Thumbnails",
        (false, true) => "显示全部缩略图",
        (false, false) => "隐藏全部缩略图",
    };
    AppendMenuW(menu, MF_STRING, TRAY_CMD_TOGGLE_HIDE as usize, to_wide(hide_label).as_ptr());
    AppendMenuW(
        menu,
        MF_STRING,
        TRAY_CMD_MINIMIZE_ALL as usize,
        to_wide(if en { "Minimize All Clients" } else { "最小化全部 EVE" }).as_ptr(),
    );

    if !profiles.is_empty() {
        let sub = CreatePopupMenu();
        if sub != 0 {
            for (idx, p) in profiles.iter().enumerate() {
                let flags = MF_STRING | if p == &active_prof { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(sub, flags, (TRAY_CMD_PROFILE_BASE + idx as u32) as usize, to_wide(p).as_ptr());
            }
            AppendMenuW(
                menu,
                MF_POPUP,
                sub as usize,
                to_wide(if en { "Switch Profile" } else { "切换配置文件" }).as_ptr(),
            );
        }
    }

    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    AppendMenuW(
        menu,
        MF_STRING,
        TRAY_CMD_EXIT as usize,
        to_wide(if en { "Exit EVE-O Next" } else { "退出 EVE-O Next" }).as_ptr(),
    );

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD, pt.x, pt.y, 0, hwnd, ptr::null()) as u32;
    DestroyMenu(menu);

    CTX.with(|c| {
        if let Ok(mut guard) = c.try_borrow_mut() {
            if let Some(ref mut ctx) = *guard {
                match cmd {
                    TRAY_CMD_OPEN_UI => {
                        let _ = ctx.ui.open_or_focus();
                        let snap = ctx.manager.build_snapshot();
                        ctx.ui.push_state(&snap);
                    }
                    TRAY_CMD_TOGGLE_HIDE => {
                        ctx.manager.all_thumbnails_hidden = !ctx.manager.all_thumbnails_hidden;
                        ctx.manager.tick();
                        ctx.manager.state_dirty = true;
                    }
                    TRAY_CMD_MINIMIZE_ALL => ctx.manager.minimize_all_clients(),
                    TRAY_CMD_EXIT => PostQuitMessage(0),
                    x if x >= TRAY_CMD_PROFILE_BASE => {
                        let idx = (x - TRAY_CMD_PROFILE_BASE) as usize;
                        if let Some(name) = profiles.get(idx) {
                            let _ = ctx.manager.handle_command("switchProfile", &json!({ "name": name }));
                        }
                    }
                    _ => {}
                }
            }
        }
    });
}

unsafe extern "system" fn controller_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            if wparam == TIMER_TICK_ID {
                CTX.with(|c| {
                    if let Ok(mut guard) = c.try_borrow_mut() {
                        if let Some(ref mut ctx) = *guard {
                            if !ctx.tray_added && ctx.last_tray_retry.elapsed() >= Duration::from_secs(3) {
                                ctx.last_tray_retry = Instant::now();
                                ctx.tray_added = ensure_tray_icon(hwnd);
                            }
                            ctx.manager.tick();
                            if ctx.manager.exit_requested {
                                PostQuitMessage(0);
                            }
                        }
                    }
                });
            } else if wparam == TIMER_UI_PUSH_ID {
                CTX.with(|c| {
                    if let Ok(mut guard) = c.try_borrow_mut() {
                        if let Some(ref mut ctx) = *guard {
                            if ctx.ui.is_open() && (ctx.manager.state_dirty || ctx.manager.config.global.combat.simulating) {
                                let snap = ctx.manager.build_snapshot();
                                ctx.ui.push_state(&snap);
                                ctx.manager.state_dirty = false;
                            }
                        }
                    }
                });
            } else if wparam == TIMER_BENCH_EXIT_ID {
                CTX.with(|c| {
                    if let Ok(guard) = c.try_borrow() {
                        if let Some(ref ctx) = *guard {
                            let (ws_mb, priv_mb) = get_process_memory_mb();
                            let cpu_ms = get_process_cpu_ms();
                            let elapsed_sec = ctx
                                .bench_idle_start
                                .map(|s| s.elapsed().as_secs_f64())
                                .unwrap_or(0.0);
                            let out = json!({
                                "engine": "rust",
                                "mode": "tray-idle",
                                "elapsedSec": (elapsed_sec * 100.0).round() / 100.0,
                                "startupMs": (ctx.bench_startup_ms * 100.0).round() / 100.0,
                                "workingSetMb": ws_mb,
                                "privateMemoryMb": priv_mb,
                                "cpuMs": (cpu_ms * 100.0).round() / 100.0,
                                "webviewLoaded": ctx.ui.is_open(),
                                "clientsDetected": ctx.manager.clients.len(),
                            });
                            println!("{}", out);
                        }
                    }
                });
                PostQuitMessage(0);
            }
            return 0;
        }
        WM_DISPLAYCHANGE => {
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ref mut ctx) = *guard {
                        ctx.manager.refresh_monitors();
                    }
                }
            });
            return 0;
        }
        WM_ENDSESSION => {
            if wparam != 0 {
                CTX.with(|c| {
                    if let Ok(mut guard) = c.try_borrow_mut() {
                        if let Some(ref mut ctx) = *guard {
                            ctx.manager.hotkeys.clear();
                            ctx.manager.cpu_affinity.reset_all();
                            ctx.manager.wasapi.restore_all();
                            ctx.manager.robin.reset_all();
                            let _ = ctx.manager.config.save_profile();
                            let _ = ctx.manager.config.save_global();
                        }
                    }
                });
            }
            return 0;
        }
        WM_TRAY_CALLBACK => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                CTX.with(|c| {
                    if let Ok(mut guard) = c.try_borrow_mut() {
                        if let Some(ref mut ctx) = *guard {
                            let _ = ctx.ui.open_or_focus();
                            let snap = ctx.manager.build_snapshot();
                            ctx.ui.push_state(&snap);
                        }
                    }
                });
            } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_tray_menu(hwnd);
            }
            return 0;
        }
        WM_HOTKEY | WM_HOTKEY_ACTION => {
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ref mut ctx) = *guard {
                        let mut final_target = ctx.manager.step_hotkey_target(wparam as i32);
                        let mut used_wm_hotkey = msg == WM_HOTKEY;
                        // Drain any additional hotkey presses already queued so rapid multi-taps
                        // step deterministically to the final target without intermediate DX11 flashes.
                        let mut queued: MSG = std::mem::zeroed();
                        loop {
                            let got_win_hk = PeekMessageW(&mut queued, hwnd, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0;
                            let got_ll_hk = if !got_win_hk {
                                PeekMessageW(&mut queued, hwnd, WM_HOTKEY_ACTION, WM_HOTKEY_ACTION, PM_REMOVE) != 0
                            } else {
                                false
                            };
                            if !got_win_hk && !got_ll_hk {
                                break;
                            }
                            if got_win_hk {
                                used_wm_hotkey = true;
                            }
                            if let Some(next_t) = ctx.manager.step_hotkey_target(queued.wParam as i32) {
                                final_target = Some(next_t);
                            }
                        }
                        if let Some(target_hwnd) = final_target {
                            ctx.manager.activate_client_ex(target_hwnd, used_wm_hotkey);
                        }
                    }
                }
            });
            return 0;
        }
        WM_THUMB_ACTIVATE => {
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.activate_client(wparam as isize); } } });
            return 0;
        }
        WM_THUMB_MINIMIZE => {
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.minimize_client(wparam as isize); } } });
            return 0;
        }
        WM_THUMB_RETURN_NON_EVE => {
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.return_to_last_non_eve(); } } });
            return 0;
        }
        WM_THUMB_DRAG_START | WM_THUMB_DRAG_SINGLE => {
            CTX.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(ref mut ctx) = *g {
                        ctx.manager.on_drag_start(wparam as isize, unpack_drag_point(lparam), msg == WM_THUMB_DRAG_SINGLE);
                    }
                }
            });
            return 0;
        }
        WM_THUMB_DRAG_MOVE => {
            let (cx, cy) = unpack_drag_point(lparam);
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.on_drag_move(cx, cy); } } });
            return 0;
        }
        WM_THUMB_DRAG_END => {
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.on_drag_end(); } } });
            return 0;
        }
        WM_THUMB_TOGGLE_SELECT => {
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.on_toggle_select(wparam as isize); } } });
            return 0;
        }
        WM_THUMB_HOVER_ENTER => {
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.on_hover_enter(wparam as isize); } } });
            return 0;
        }
        WM_THUMB_HOVER_LEAVE => {
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.on_hover_leave(wparam as isize); } } });
            return 0;
        }
        WM_THUMB_CONTEXT_CMD => {
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.on_context_cmd(wparam as isize, lparam as u32); } } });
            return 0;
        }
        WM_REGION_CHANGED => {
            CTX.with(|c| { if let Ok(mut g) = c.try_borrow_mut() { if let Some(ref mut ctx) = *g { ctx.manager.on_region_window_moved(wparam as HWND); } } });
            return 0;
        }
        WM_UI_WEB_MESSAGE => {
            if lparam != 0 {
                let raw_text = *Box::from_raw(lparam as *mut String);
                handle_ui_message(&raw_text);
            }
            return 0;
        }
        WM_UI_WINDOW_CLOSED => {
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ref mut ctx) = *guard {
                        ctx.manager.hotkeys.set_suspended(false);
                        if ctx.manager.config.profile.minimize_to_tray {
                            // A dock may have discarded the icon while settings were open.
                            ctx.tray_added = ensure_tray_icon(hwnd);
                            if ctx.tray_added {
                                // Completely destroy WebView2 controller & HWND for zero idle WebView2 RAM!
                                ctx.ui.destroy();
                            } else {
                                // Fallback: never vanish without a tray icon if shell rejected NIM_ADD
                                UiHost::minimize_active();
                            }
                        } else {
                            ctx.ui.destroy();
                            PostQuitMessage(0);
                        }
                    }
                }
            });
            return 0;
        }
        WM_CLOSE => {
            PostQuitMessage(0);
            return 0;
        }
        _ => {
            let tb_msg = WM_TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
            let show_msg = WM_SHOW_UI_MSG.load(Ordering::Relaxed);
            let show_ui = show_msg != 0 && msg == show_msg;
            if (tb_msg != 0 && msg == tb_msg) || show_ui {
                // A second launch also recovers docks that refreshed without
                // broadcasting TaskbarCreated. Do not trust cached tray_added.
                let added = ensure_tray_icon(hwnd);
                CTX.with(|c| {
                    if let Ok(mut g) = c.try_borrow_mut() {
                        if let Some(ref mut ctx) = *g {
                            ctx.tray_added = added;
                            if show_ui {
                                let _ = ctx.ui.open_or_focus();
                                let snap = ctx.manager.build_snapshot();
                                ctx.ui.push_state(&snap);
                            }
                        }
                    }
                });
                return 0;
            }
            let quit_msg = WM_QUIT_INSTANCE_MSG.load(Ordering::Relaxed);
            if quit_msg != 0 && msg == quit_msg {
                PostQuitMessage(0);
                return 0;
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn handle_ui_message(raw: &str) {
    let parsed: Result<Value, _> = serde_json::from_str(raw);
    let Ok(val) = parsed else { return };

    // Handle double-encoded JSON string if frontend sent JSON.stringify via get_WebMessageAsJson fallback
    let msg_obj = if let Some(inner_str) = val.as_str() {
        serde_json::from_str::<Value>(inner_str).unwrap_or(val)
    } else {
        val
    };

    let req_id = msg_obj
        .get("id")
        .and_then(|v| v.as_str().map(String::from).or_else(|| v.as_i64().map(|n| n.to_string())))
        .unwrap_or_default();
    let cmd = msg_obj.get("cmd").and_then(|v| v.as_str()).unwrap_or("");
    let payload = msg_obj.get("payload").cloned().unwrap_or_else(|| json!({}));

    // Any incoming WebMessage proves the document finished `NavigateToString` and registered its JS bridge!
    CTX.with(|c| {
        if let Ok(guard) = c.try_borrow() {
            if let Some(ref ctx) = *guard {
                ctx.ui.mark_js_ready();
            }
        }
    });

    // Handle native frameless window commands OUTSIDE `CTX.borrow_mut()`!
    // `SendMessageW(WM_NCLBUTTONDOWN, HTCAPTION/HT*)` enters a modal Win32 drag/resize loop
    // during which `WM_TIMER` fires on the same UI thread; holding `CTX` borrowed would panic!
    match cmd {
        "windowDrag" => {
            CTX.with(|c| {
                if let Ok(guard) = c.try_borrow() {
                    if let Some(ref ctx) = *guard {
                        ctx.ui.send_response(&req_id, Ok(json!({})));
                    }
                }
            });
            UiHost::start_drag_active();
            return;
        }
        "windowResize" => {
            let edge = payload.get("edge").and_then(|v| v.as_str()).unwrap_or("").to_string();
            CTX.with(|c| {
                if let Ok(guard) = c.try_borrow() {
                    if let Some(ref ctx) = *guard {
                        ctx.ui.send_response(&req_id, Ok(json!({})));
                    }
                }
            });
            if !edge.is_empty() {
                UiHost::start_resize_active(&edge);
            }
            return;
        }
        "windowMinimize" => {
            CTX.with(|c| {
                if let Ok(guard) = c.try_borrow() {
                    if let Some(ref ctx) = *guard {
                        ctx.ui.send_response(&req_id, Ok(json!({})));
                    }
                }
            });
            UiHost::minimize_active();
            return;
        }
        "windowToggleMaximize" => {
            CTX.with(|c| {
                if let Ok(guard) = c.try_borrow() {
                    if let Some(ref ctx) = *guard {
                        ctx.ui.send_response(&req_id, Ok(json!({})));
                    }
                }
            });
            UiHost::toggle_maximize_active();
            return;
        }
        "windowClose" => {
            CTX.with(|c| {
                if let Ok(guard) = c.try_borrow() {
                    if let Some(ref ctx) = *guard {
                        ctx.ui.send_response(&req_id, Ok(json!({})));
                    }
                }
            });
            UiHost::request_close_active();
            return;
        }
        _ => {}
    }

    CTX.with(|c| {
        if let Ok(mut guard) = c.try_borrow_mut() {
            if let Some(ref mut ctx) = *guard {
                let res = ctx.manager.handle_command(cmd, &payload);
                ctx.ui.send_response(&req_id, res);
                if ctx.manager.exit_requested {
                    ctx.ui.destroy();
                    unsafe { PostQuitMessage(0); }
                    return;
                }
                if !matches!(cmd, "getState" | "listFonts") && ctx.ui.is_open() {
                    let snap = ctx.manager.build_snapshot();
                    ctx.ui.push_state(&snap);
                    ctx.manager.state_dirty = false;
                }
            }
        }
    });
}

// ============================================================================
// Headless CLI Self-Test & Benchmarks
// ============================================================================

fn run_self_test() -> i32 {
    let t0 = Instant::now();
    let mut errors: Vec<String> = Vec::new();

    // 1. Config save/load round-trip in temp directory (prefer exe_dir sibling, fallback to system temp)
    let exe_tmp = crate::win32_util::exe_dir().join(format!(".selftest_tmp_{}", std::process::id()));
    let temp_root = if std::fs::create_dir_all(&exe_tmp).is_ok() {
        exe_tmp
    } else {
        std::env::temp_dir().join(format!("eve_o_next_rust_selftest_{}", std::process::id()))
    };
    let _ = std::fs::remove_dir_all(&temp_root);
    let mut store = ConfigStore::open_in(temp_root.clone());
    if let Err(e) = store.create_profile("TestAlpha", None) {
        errors.push(format!("create_profile failed: {}", e));
    }
    if let Err(e) = store.patch_profile(&json!({ "thumbnailWidth": 220, "thumbnailHeight": 124, "opacity": 0.72,
        "titleFontName": "Tahoma", "titlePosition": "top-center" })) {
        errors.push(format!("patch_profile failed: {}", e));
    }
    if let Err(e) = store.patch_global(&json!({ "combat": {
        "systemPosition": "bottom-right", "fontName": "Consolas", "outlineWidth": 0,
        "systemText": { "fontName": "Arial", "offsetX": 22, "bold": false },
        "showCombatText": false, "offsetX": 9
    }})) {
        errors.push(format!("patch_global failed: {}", e));
    }
    let reloaded = ConfigStore::open_in(temp_root.clone());
    let config_roundtrip_ok = reloaded.profile.name == "TestAlpha"
        && reloaded.profile.thumbnail_width == 220
        && reloaded.profile.thumbnail_height == 124
        && reloaded.profile.title_font_name == "Tahoma"
        && reloaded.profile.title_position == "top-center"
        && reloaded.global.combat.system_position == "bottom-right"
        && reloaded.global.combat.text.font_name == "Consolas"
        && reloaded.global.combat.text.outline_width == 0
        && reloaded.global.combat.text.offset_x == 9
        && !reloaded.global.combat.show_combat_text
        && reloaded.global.combat.system_text.font_name == "Arial"
        && reloaded.global.combat.system_text.offset_x == 22
        && !reloaded.global.combat.system_text.bold
        && reloaded.global.combat.system_text.outline_width == 1;
    if !config_roundtrip_ok {
        errors.push("config round-trip verification mismatch".into());
    }

    // 2. Portable synthetic legacy EVE-O Preview installation import check
    let legacy_dir = temp_root.join("legacy_fixture");
    let legacy_prof_dir = legacy_dir.join("Profiles").join("FleetAlpha");
    let _ = std::fs::create_dir_all(&legacy_prof_dir);
    let _ = std::fs::write(
        legacy_dir.join("EVE-O Preview.settings.json"),
        r#"{"Theme":"Dark","CombatLogs":{"Enabled":true,"WindowSeconds":12,"FlashIncomingDamage":true}}"#,
    );
    let _ = std::fs::write(
        legacy_prof_dir.join("EVE-O Preview.json"),
        r##"{
            "UiAccentColor": "#38BDF8",
            "ThumbnailSize": "192, 108",
            "ActiveClientHighlightColor": "GreenYellow",
            "CycleGroups": [{
                "Description": "FleetAlpha",
                "IncludeLoginClients": true,
                "ForwardHotkeys": ["Oemtilde"],
                "BackwardHotkeys": [],
                "ClientsOrder": { "0": "EVE - black meow cat", "1": "EVE - Wingman Alpha" }
            }],
            "FlatLayout": { "EVE - black meow cat": "881, 250", "EVE - Wingman Alpha": "1073, 250" },
            "ClientLayout": {
                "EVE - black meow cat": { "X": 0, "Y": 0, "Width": 2560, "Height": 1440, "IsMaximized": false }
            }
        }"##,
    );
    let mut legacy_profiles_imported: Vec<String> = Vec::new();
    let mut legacy_global_ok = false;
    let mut legacy_flat_count = 0usize;
    let mut legacy_client_layout_count = 0usize;
    match store.import_legacy_profiles(&legacy_dir) {
        Ok(summary) => {
            legacy_profiles_imported = summary.imported_profiles;
            legacy_global_ok = summary.imported_global_settings;
            let imported = store.load_profile("FleetAlpha");
            legacy_flat_count = imported.flat_layout.len();
            legacy_client_layout_count = imported.client_layout.len();
            if legacy_flat_count != 2 || imported.cycle_groups.is_empty() {
                errors.push("Synthetic legacy FleetAlpha profile missing FlatLayout or CycleGroups".into());
            }
        }
        Err(e) => errors.push(format!("import_legacy_profiles failed: {}", e)),
    }
    let _ = std::fs::remove_dir_all(&temp_root);

    // 3. Bilingual Chinese + English combat log parsing + rolling DPS + Simulator
    let mut engine = CombatEngine::new();
    let mut combat_cfg = CombatConfig::default();
    combat_cfg.window_seconds = 10;
    let sample_lines = [
        "[ 2026.12.29 06:12:04 ] (combat) <color=0xffcc0000><b>412</b> <color=0x77ffffff><font size=10>from</font> <b><color=0xffffffff>Sansha's Lord</b><font size=10><color=0x77ffffff> - Heavy Pulse Laser II - Hits",
        "[ 2026.12.29 06:12:04 ] (combat) <color=0xff00ffff><b>680</b> <color=0x77ffffff><font size=10>to</font> <b><color=0xffffffff>Sansha's Lord</b><font size=10><color=0x77ffffff> - Garde II - Penetrates",
        "[ 2026.12.29 06:12:05 ] (combat) <color=0xffcc0000><b>388</b> <color=0x77ffffff><font size=10>来自</font> <b><color=0xffffffff>萨沙领主</b><font size=10><color=0x77ffffff> - 重型脉冲激光器 II - 命中",
        "[ 2026.12.29 06:12:05 ] (combat) <color=0xff00ffff><b>720</b> <color=0x77ffffff><font size=10>对</font> <b><color=0xffffffff>萨沙领主</b><font size=10><color=0x77ffffff> - 岗哨无人机 II - 穿透",
        "[ 2026.12.29 06:12:06 ] (combat) <color=0xff66ccff><b>450</b> 远程护盾回充来自 <b>Wingman Alpha</b> - 大型远程护盾回充器 II",
        "[ 2026.12.29 06:12:06 ] (none) 频道更换为 本地 : 吉他",
    ];
    let mut parsed_count = 0usize;
    for l in sample_lines {
        if let Some((ev, is_p)) = parse_eve_log_line(l, "black meow cat") {
            engine.record_event(ev, is_p, &combat_cfg);
            parsed_count += 1;
        }
    }
    let summary = engine.summary_for("black meow cat", &combat_cfg);
    // Expected: in_dps = (412+388)/10 = 80.0, out_dps = (680+720)/10 = 140.0, in_rep = 45.0, sys = "吉他"
    let combat_ok = parsed_count == 6
        && (summary.incoming_dps - 80.0).abs() < 0.2
        && (summary.outgoing_dps - 140.0).abs() < 0.2
        && (summary.incoming_rep - 45.0).abs() < 0.2
        && summary.solar_system == "吉他"
        && summary.flashing;
    if !combat_ok {
        errors.push(format!("Combat parsing/DPS check failed: parsed={}, summary={:?}", parsed_count, summary));
    }

    // Also test combat simulator tick
    combat_cfg.simulating = true;
    engine.tick(&combat_cfg, &["black meow cat".into()]);

    // 4. DWM synthetic thumbnail creation / dispose
    let dwm_result = run_dwm_synthetic_self_test();
    let dwm_ok = match &dwm_result {
        Ok((ok, _)) => *ok,
        Err(e) => {
            errors.push(format!("DWM synthetic test error: {}", e));
            false
        }
    };

    // 5. CPU topology query
    let topo = query_cpu_topology();
    let cpu_ok = topo.total_logical_cores > 0 && !topo.active_cpu_sets.is_empty();
    if !cpu_ok {
        errors.push("CPU topology query returned 0 logical cores".into());
    }

    // 6. Embedded UI HTML check
    let ui_html_bytes = EMBEDDED_UI_HTML.len();
    let ui_ok = ui_html_bytes > 40 && EMBEDDED_UI_HTML.contains("<html");
    if !ui_ok {
        errors.push("Embedded UI HTML check failed".into());
    }

    let (ws_mb, priv_mb) = get_process_memory_mb();
    let ok = errors.is_empty();

    let report = json!({
        "engine": "rust",
        "version": env!("CARGO_PKG_VERSION"),
        "author": "black meow cat",
        "ok": ok,
        "elapsedMs": (t0.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0,
        "workingSetMb": ws_mb,
        "privateMemoryMb": priv_mb,
        "checks": {
            "configRoundtrip": config_roundtrip_ok,
            "legacyImportProfiles": legacy_profiles_imported,
            "legacyImportGlobalSettings": legacy_global_ok,
            "legacyFlatLayoutCount": legacy_flat_count,
            "legacyClientLayoutCount": legacy_client_layout_count,
            "combatBilingualOk": combat_ok,
            "combatSummary": {
                "incomingDps": summary.incoming_dps,
                "outgoingDps": summary.outgoing_dps,
                "incomingRep": summary.incoming_rep,
                "solarSystem": summary.solar_system,
                "flashing": summary.flashing
            },
            "dwmSyntheticThumbnailOk": dwm_ok,
            "cpuTopology": topo,
            "embeddedUiHtmlBytes": ui_html_bytes,
            "embeddedRobinDllBytes": crate::robin_client::EMBEDDED_ROBIN_DLL.len(),
            "robinExtractedPath": crate::robin_client::resolve_or_extract_robin_dll().map(|p| p.to_string_lossy().to_string()),
            "wasapiSessions": crate::wasapi_audio::WasapiAudioManager::probe_session_count(),
            "embeddedIconLoaded": load_app_icon(32, 32) != 0
        },
        "errors": errors
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    if ok { 0 } else { 1 }
}

fn run_bench_combat(total_lines: usize) {
    let templates = [
        "[ 2026.12.29 06:12:04 ] (combat) <color=0xffcc0000><b>412</b> <color=0x77ffffff><font size=10>from</font> <b><color=0xffffffff>Sansha's Lord</b><font size=10><color=0x77ffffff> - Heavy Pulse Laser II - Hits",
        "[ 2026.12.29 06:12:04 ] (combat) <color=0xff00ffff><b>680</b> <color=0x77ffffff><font size=10>to</font> <b><color=0xffffffff>Sansha's Lord</b><font size=10><color=0x77ffffff> - Garde II - Penetrates",
        "[ 2026.12.29 06:12:05 ] (combat) <color=0xffcc0000><b>388</b> <color=0x77ffffff><font size=10>来自</font> <b><color=0xffffffff>萨沙领主</b><font size=10><color=0x77ffffff> - 重型脉冲激光器 II - 命中",
        "[ 2026.12.29 06:12:05 ] (combat) <color=0xff00ffff><b>720</b> <color=0x77ffffff><font size=10>对</font> <b><color=0xffffffff>萨沙领主</b><font size=10><color=0x77ffffff> - 岗哨无人机 II - 穿透",
        "[ 2026.12.29 06:12:06 ] (combat) <color=0xff66ccff><b>450</b> 远程护盾回充来自 <b>Wingman Alpha</b> - 大型远程护盾回充器 II",
        "[ 2026.12.29 06:12:06 ] (combat) <color=0xff66ccff><b>320</b> remote shield boosted by <b>Wingman Alpha</b> - Large Remote Shield Booster II",
        "[ 2026.12.29 06:12:07 ] (none) Channel changed to Local : Jita",
        "[ 2026.12.29 06:12:07 ] (none) 频道更换为 本地 : 吉他",
    ];

    let mut engine = CombatEngine::new();
    let cfg = CombatConfig::default();

    let start = Instant::now();
    let mut parsed = 0usize;
    let mut dmg_sum = 0.0f64;
    for i in 0..total_lines {
        let line = templates[i % templates.len()];
        if let Some((ev, is_p)) = parse_eve_log_line(line, "black meow cat") {
            dmg_sum += ev.amount;
            engine.record_event(ev, is_p, &cfg);
            parsed += 1;
        }
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    let lines_per_sec = if elapsed_ms > 0.0 {
        (total_lines as f64) / (elapsed_ms / 1000.0)
    } else {
        0.0
    };
    let (ws_mb, priv_mb) = get_process_memory_mb();

    let report = json!({
        "engine": "rust",
        "lines": total_lines,
        "parsed": parsed,
        "damageSum": dmg_sum,
        "elapsedMs": (elapsed_ms * 100.0).round() / 100.0,
        "linesPerSec": lines_per_sec.round() as u64,
        "workingSetMb": ws_mb,
        "privateMemoryMb": priv_mb,
        "retainedGlobalEvents": engine.recent_events().len()
    });
    println!("{}", report);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat_log::classify_damage_type;
    use crate::config::{parse_legacy_profile_value, parse_point_str, parse_size_str};
    use crate::discovery::extract_account_id_from_cmdline;
    use crate::hotkeys::parse_hotkey_string;
    use crate::robin_client::{build_muted_audio_ids, JUMP_GATE_TUNNEL_IDS, LOCATION_BANNER_IDS};
    use crate::thumbnail::compute_zoomed_rect;
    use crate::win32_util::{base64_encode, normalize_hex_color};

    #[test]
    fn tray_adds_even_when_bitdock_acknowledges_every_operation() {
        let mut calls = Vec::new();
        assert!(register_tray_icon(|op| {
            calls.push(op);
            true
        }));
        assert_eq!(calls, [NIM_ADD]);
    }

    #[test]
    fn tray_updates_existing_slot_without_deleting_it() {
        let mut calls = Vec::new();
        assert!(register_tray_icon(|op| {
            calls.push(op);
            op == NIM_MODIFY
        }));
        assert_eq!(calls, [NIM_ADD, NIM_MODIFY]);
    }

    #[test]
    fn tray_retries_stale_slot_once_and_reports_failure() {
        for recovered in [true, false] {
            let mut calls = Vec::new();
            let added = register_tray_icon(|op| {
                calls.push(op);
                op == NIM_DELETE || (calls.len() == 4 && recovered)
            });
            assert_eq!(calls, [NIM_ADD, NIM_MODIFY, NIM_DELETE, NIM_ADD]);
            assert_eq!(added, recovered);
        }
    }

    // BitDock can return successful placeholder rectangles for non-existent
    // icons. Count actual accepted ADD calls instead of testing GetRect.
    thread_local! {
        pub(super) static TRAY_ADDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    #[test]
    #[ignore = "temporarily registers a real notification icon on the interactive desktop"]
    fn tray_native_registration_and_recovery() {
        unsafe {
            let hwnd = create_controller_window();
            assert_ne!(hwnd, 0);
            TRAY_ADDS.set(0);
            let added = ensure_tray_icon(hwnd);
            let first = TRAY_ADDS.get();
            let repeated = ensure_tray_icon(hwnd);
            let mut recovered = Vec::new();
            for (name, slot) in [
                ("TaskbarCreated", &WM_TASKBAR_CREATED_MSG),
                ("EVE_O_NEXT_SHOW_UI", &WM_SHOW_UI_MSG),
            ] {
                remove_tray_icon(hwnd);
                TRAY_ADDS.set(0);
                let msg = RegisterWindowMessageW(to_wide(name).as_ptr());
                let previous = slot.swap(msg, Ordering::Relaxed);
                controller_wnd_proc(hwnd, msg, 0, 0);
                slot.store(previous, Ordering::Relaxed);
                recovered.push(TRAY_ADDS.get());
            }
            remove_tray_icon(hwnd);
            DestroyWindow(hwnd);
            assert!(added && repeated);
            assert_eq!(first, 1);
            assert_eq!(recovered, [1, 1]);
        }
    }

    #[test]
    fn test_color_and_geometry_parsers() {
        assert_eq!(normalize_hex_color("GreenYellow", "#000000"), "#ADFF2F");
        assert_eq!(normalize_hex_color("114, 255, 60", "#000000"), "#72FF3C");
        assert_eq!(normalize_hex_color("#B793EF", "#000000"), "#B793EF");
        assert_eq!(parse_point_str("881, 250").map(|p| (p.x, p.y)), Some((881, 250)));
        assert_eq!(parse_size_str("192, 108").map(|s| (s.width, s.height)), Some((192, 108)));
    }

    #[test]
    fn test_hotkey_parsing() {
        assert_eq!(parse_hotkey_string("Oemtilde"), Some((0, 0xC0)));
        assert_eq!(parse_hotkey_string("Ctrl+Shift+F1"), Some((0x0002 | 0x0004, 0x70)));
        assert_eq!(parse_hotkey_string("Alt+Tab"), Some((0x0001, 0x09)));
    }

    #[test]
    fn test_jwt_account_id_extraction() {
        let header = base64_encode(br#"{"alg":"RS256"}"#);
        let payload = base64_encode(br#"{"sub":"USER:EVE:98765432","iss":"login.eveonline.com"}"#);
        let cmdline = format!(r#""C:\EVE\exefile.exe" /noconsole /ssoToken={}.{}.sig /triPlatform=dx11"#, header, payload);
        assert_eq!(extract_account_id_from_cmdline(&cmdline), Some(98765432));
    }

    #[test]
    fn test_bilingual_combat_parser() {
        let en_in = "[ 2026.12.29 06:12:04 ] (combat) <color=0xffcc0000><b>412</b> <color=0x77ffffff>from <b>Sansha's Lord</b> - Heavy Pulse Laser II - Hits";
        let (ev, _) = parse_eve_log_line(en_in, "PilotA").expect("parse EN in");
        assert_eq!(ev.direction, "in");
        assert_eq!(ev.kind, "damage");
        assert_eq!(ev.amount, 412.0);
        assert_eq!(ev.damage_type, "EM");

        let zh_out = "[ 2026.12.29 06:12:05 ] (combat) <color=0xff00ffff><b>720</b> 对 <b>萨沙领主</b> - 岗哨无人机 II - 穿透";
        let (ev2, _) = parse_eve_log_line(zh_out, "PilotA").expect("parse ZH out");
        assert_eq!(ev2.direction, "out");
        assert_eq!(ev2.amount, 720.0);
        assert_eq!(ev2.counterparty, "萨沙领主");
        assert_eq!(ev2.damage_type, "Mixed");

        let zh_sys = "[ 2026.12.29 06:12:06 ] (none) 频道更换为 本地 : 吉他";
        let (ev3, _) = parse_eve_log_line(zh_sys, "PilotA").expect("parse ZH sys");
        assert_eq!(ev3.kind, "system");
        assert_eq!(ev3.counterparty, "吉他");

        let en_rep = "[ 2026.12.29 06:12:07 ] (combat) <b>350</b> remote armor repaired by <b>LogiGuy</b> - Large Remote Armor Repairer II";
        let (ev4, _) = parse_eve_log_line(en_rep, "PilotA").expect("parse EN rep");
        assert_eq!(ev4.kind, "repair");
        assert_eq!(ev4.direction, "in");
        assert_eq!(ev4.amount, 350.0);

        assert_eq!(classify_damage_type("Heavy Neutron Blaster II", ""), "Thermal");
        assert_eq!(classify_damage_type("1400mm Howitzer Artillery II", ""), "Explosive");
    }

    #[test]
    fn test_robin_audio_ids_and_zoom() {
        let mut audio = config::AudioConfig::default();
        audio.mute_jump_gate_tunnel = true;
        audio.mute_location_banner = true;
        audio.custom_muted_event_ids = vec![123456, JUMP_GATE_TUNNEL_IDS[0]];
        let ids = build_muted_audio_ids(&audio);
        assert_eq!(ids.len(), JUMP_GATE_TUNNEL_IDS.len() + LOCATION_BANNER_IDS.len() + 1);
        assert!(ids.contains(&123456));

        let (zx, zy, zw, zh) = compute_zoomed_rect(100, 100, 200, 100, 2.0, "center");
        assert_eq!((zx, zy, zw, zh), (0, 50, 400, 200));
    }

    #[test]
    fn test_legacy_profile_value_import() {
        let sample = json!({
            "UiAccentColor": "#B793EF",
            "ThumbnailSize": "192, 108",
            "ActiveClientHighlightColor": "GreenYellow",
            "CycleGroups": [{
                "Description": "炸鱼",
                "IncludeLoginClients": true,
                "ForwardHotkeys": ["Oemtilde"],
                "BackwardHotkeys": [],
                "ClientsOrder": { "1": "EVE - B", "0": "EVE - A" }
            }],
            "FlatLayout": { "EVE - A": "881, 250" },
            "TitleFontSettings": { "Name": "微软雅黑", "Style": 1, "Size": 15.0, "ForeColor": "114, 255, 60" }
        });
        let prof = parse_legacy_profile_value("炸鱼", &sample);
        assert_eq!(prof.thumbnail_width, 192);
        assert_eq!(prof.thumbnail_height, 108);
        assert_eq!(prof.highlight_color, "#ADFF2F");
        assert_eq!(prof.title_color, "#72FF3C");
        assert_eq!(prof.cycle_groups[0].clients, vec!["EVE - A", "EVE - B"]);
        assert_eq!(prof.flat_layout.get("EVE - A").map(|p| (p.x, p.y)), Some((881, 250)));
    }

    #[test]
    fn test_audit_regressions_zh_logs_mouse_hotkeys_and_sso() {
        // Real Chinese EVE Local chatlog (no space before 本地, trailing *)
        let (s1, _) = parse_eve_log_line("[ 2026.12.29 07:10:00 ] (none) EVE系统 > 频道更换为本地：吉他*", "PilotA").expect("zh local");
        assert_eq!(s1.kind, "system");
        assert_eq!(s1.counterparty, "吉他");

        // Real Chinese EVE undock & jump gamelogs
        let (s2, _) = parse_eve_log_line("[ 2026.12.29 07:11:00 ] (None) 正在从 吉他 IV - 卫星 4 离站进入 吉他 恒星系。", "PilotA").expect("zh undock");
        assert_eq!(s2.counterparty, "吉他");
        let (s3, _) = parse_eve_log_line("[ 2026.12.29 07:12:00 ] (None) 从佩里米特星门跳到佩里米特", "PilotA").expect("zh jump");
        assert_eq!(s3.counterparty, "佩里米特");

        // Real Chinese EVE remote repair (+250 远程装甲维修量由 / 量至)
        let (r1, _) = parse_eve_log_line("[ 2026.12.29 07:13:00 ] (combat) +250 远程装甲维修量由 Wingman Alpha - 大型远程装甲维修器 II", "PilotA").expect("zh rep in");
        assert_eq!(r1.kind, "repair");
        assert_eq!(r1.direction, "in");
        assert_eq!(r1.amount, 250.0);

        let (r2, _) = parse_eve_log_line("[ 2026.12.29 07:13:02 ] (combat) 310 远程护盾回充增量至 Wingman Alpha - 大型远程护盾回充器 II", "PilotA").expect("zh rep out");
        assert_eq!(r2.kind, "repair");
        assert_eq!(r2.direction, "out");
        assert_eq!(r2.amount, 310.0);

        // Real Chinese EVE bounty (星币)
        let (b1, _) = parse_eve_log_line("[ 2026.12.29 07:14:00 ] (bounty) 1,250,000 星币添加到下一次赏金支付", "PilotA").expect("zh bounty");
        assert_eq!(b1.kind, "bounty");
        assert_eq!(b1.amount, 1250000.0);

        // Mouse side buttons in hotkey parser
        assert_eq!(parse_hotkey_string("XButton1"), Some((0, 0x05)));
        assert_eq!(parse_hotkey_string("Ctrl+XButton2"), Some((2, 0x06)));
        assert_eq!(parse_hotkey_string("MButton"), Some((0, 0x04)));

        // Case-insensitive --ssoToken space-separated form
        let payload = crate::win32_util::base64_encode(br#"{"sub":"USER:EVE:98765432"}"#);
        let cmdline = format!(r#"exefile.exe --ssotoken "hdr.{}.sig""#, payload);
        assert_eq!(extract_account_id_from_cmdline(&cmdline), Some(98765432));
    }

    #[test]
    fn test_second_audit_regressions() {
        use std::collections::HashSet;
        use crate::config::{sanitize_profile_name, RegionConfig};
        use crate::manager::compute_region_tile_rect;
        use crate::thumbnail::normalize_anchor;

        // 1. Path traversal & Windows reserved device names rejected
        assert_eq!(sanitize_profile_name("."), "");
        assert_eq!(sanitize_profile_name(".."), "");
        assert_eq!(sanitize_profile_name("..."), "");
        assert_eq!(sanitize_profile_name("CON"), "");
        assert_eq!(sanitize_profile_name("nul.txt"), "");
        assert_eq!(sanitize_profile_name("com1.json"), "");
        assert_eq!(sanitize_profile_name("炸鱼"), "炸鱼");
        assert_eq!(sanitize_profile_name("萨沙"), "萨沙");
        assert_eq!(sanitize_profile_name("Fleet.1. "), "Fleet.1");

        // 2. Anchor normalization across UI / CONTRACT / legacy names
        assert_eq!(normalize_anchor("middle-left"), "middle-left");
        assert_eq!(normalize_anchor("center-left"), "middle-left");
        assert_eq!(normalize_anchor("west"), "middle-left");
        assert_eq!(normalize_anchor("middle-right"), "middle-right");
        assert_eq!(normalize_anchor("north-west"), "top-left");
        assert_eq!(normalize_anchor("south-east"), "bottom-right");
        assert_eq!(compute_zoomed_rect(100, 100, 200, 100, 2.0, "middle-left"), (100, 50, 400, 200));
        assert_eq!(compute_zoomed_rect(100, 100, 200, 100, 2.0, "middle-right"), (-100, 50, 400, 200));
        assert_eq!(compute_zoomed_rect(100, 100, 200, 100, 2.0, "north-west"), (100, 100, 400, 200));

        // 3. Multi-client region tiling produces distinct non-overlapping rectangles
        let titles = vec!["EVE - A".to_string(), "EVE - B".to_string(), "EVE - C".to_string(), "EVE - D".to_string()];
        let reg = RegionConfig {
            id: "r1".into(),
            name: "Dock 1".into(),
            source_cycle_id: None,
            x: 100,
            y: 200,
            width: 404,
            height: 244,
            clients: titles.clone(),
        };
        let visible: HashSet<&str> = titles.iter().map(|s| s.as_str()).collect();
        let rects: Vec<(i32, i32, i32, i32)> = titles
            .iter()
            .map(|t| compute_region_tile_rect(&reg, t, &visible, 16.0 / 9.0))
            .collect();
        for i in 0..rects.len() {
            let (ax, ay, aw, ah) = rects[i];
            assert!(ax >= reg.x && ay >= reg.y);
            assert!(aw >= 64 && ah >= 48);
            for j in (i + 1)..rects.len() {
                let (bx, by, bw, bh) = rects[j];
                let separated = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
                assert!(separated, "Region tiles {} and {} overlapped: {:?} vs {:?}", i, j, rects[i], rects[j]);
            }
        }

        // 4. Expanded hotkey parser aliases (+, Ctrl++, numpad operators, locks, Win+key, mouse middle)
        assert_eq!(parse_hotkey_string("+"), Some((0, 0xBB)));
        assert_eq!(parse_hotkey_string("Ctrl++"), Some((0x0002, 0xBB)));
        assert_eq!(parse_hotkey_string("Multiply"), Some((0, 0x6A)));
        assert_eq!(parse_hotkey_string("Subtract"), Some((0, 0x6D)));
        assert_eq!(parse_hotkey_string("Decimal"), Some((0, 0x6E)));
        assert_eq!(parse_hotkey_string("Divide"), Some((0, 0x6F)));
        assert_eq!(parse_hotkey_string("Scroll"), Some((0, 0x91)));
        assert_eq!(parse_hotkey_string("Win+F1"), Some((0x0008, 0x70)));
        assert_eq!(parse_hotkey_string("Alt+MButton"), Some((0x0001, 0x04)));
    }
}
