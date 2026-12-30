use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowPlacement, IsChild, IsWindow, SetTimer,
    SetWindowPos, ShowWindow, ShowWindowAsync, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_MINIMIZE,
    SW_SHOWMAXIMIZED, WINDOWPLACEMENT,
};

use crate::combat_log::{CombatEngine, CombatEventDto};
use crate::config::{
    ClientLayoutRect, ConfigStore, CycleGroupConfig, GlobalSettings, PointI32, ProfileConfig,
    project_order, RegionConfig, SizeI32,
};
use crate::cpu_affinity::CpuAffinityManager;
use crate::discovery::{enumerate_monitors, DiscoveredClient, DiscoveryCache, MonitorInfo, RunningAppInfo};
use crate::hotkeys::{HotkeyAction, HotkeyManager};
use crate::portrait_cache::PortraitCache;
use crate::robin_client::RobinManager;
use crate::wasapi_audio::WasapiAudioManager;
use crate::thumbnail::{
    build_overlay_data, compute_zoomed_rect, DropHint, RegionEditorWindow, ThumbnailWindow,
    CMD_MINIMIZE, CMD_MINIMIZE_ALL, CMD_MOVE, CMD_RESET_ASPECT, CMD_RESET_DEFAULT_SIZE,
    CMD_RESIZE_ALL_DOWN, CMD_RESIZE_ALL_UP, CMD_RESIZE_INDIVIDUAL_DOWN, CMD_RESIZE_INDIVIDUAL_UP,
    CMD_SKIP_CYCLE, CMD_TOGGLE_ASPECT, CMD_UNDOCK, CMD_UNDO,
};
use crate::ui_host::UiHost;
use crate::win32_util::{
    force_foreground_window, force_foreground_window_ex, get_process_memory_mb, shell_open_folder,
    shell_open_url,
};

const SNAP_THRESHOLD_PX: i32 = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSnapshot {
    pub engine: String,
    pub version: String,
    pub pid: u32,
    pub working_set_mb: f64,
    pub robin_dll_present: bool,
    pub robin_hooked_count: usize,
    pub webview_auto_destroy: bool,
    pub uptime_sec: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSnapshot {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub character_name: String,
    pub process_name: String,
    pub is_eve: bool,
    pub is_login: bool,
    pub account_id: Option<u64>,
    pub active: bool,
    pub thumbnail_hidden: bool,
    pub skipped: bool,
    pub priority: bool,
    pub robin_hooked: bool,
    pub region_id: Option<String>,
    pub game_size: Option<SizeI32>,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub portrait_data_url: Option<String>,
    pub solar_system: String,
    pub incoming_dps: f64,
    pub outgoing_dps: f64,
    pub incoming_rep: f64,
    pub outgoing_rep: f64,
    pub flashing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FullAppSnapshot {
    pub runtime: RuntimeSnapshot,
    pub global: GlobalSettings,
    pub profile: ProfileConfig,
    pub monitors: Vec<MonitorInfo>,
    pub clients: Vec<ClientSnapshot>,
    pub running_apps: Vec<RunningAppInfo>,
    pub combat_events: Vec<CombatEventDto>,
    pub all_thumbnails_hidden: bool,
    pub editing_regions_on_screen: bool,
    pub can_undo_layout: bool,
}

struct DragSession {
    anchor_hwnd: isize,
    start_cursor: (i32, i32),
    initial_positions: HashMap<isize, (i32, i32)>,
    target: Option<DockDrop>,
    hint: DropHint,
    moving_region: Option<RegionDrag>,
    single: bool,
}

struct RegionDrag {
    id: String,
    origin: PointI32,
    target: PointI32,
    width: i32,
    height: i32,
}

struct UndoSnapshot {
    flat_layout: BTreeMap<String, PointI32>,
    per_client_layouts: BTreeMap<String, BTreeMap<String, PointI32>>,
    per_client_sizes: BTreeMap<String, SizeI32>,
    thumbnail_width: i32,
    thumbnail_height: i32,
    regions: Vec<RegionConfig>,
    dock_order: Vec<String>,
    cycle_orders: Vec<(String, Vec<String>)>,
    regions_enabled: bool,
    region_drag_docking: bool,
    login_position: PointI32,
}

pub struct AppManager {
    pub started_at: Instant,
    pub notify_hwnd: HWND,
    pub config: ConfigStore,
    pub discovery: DiscoveryCache,
    pub robin: RobinManager,
    pub cpu_affinity: CpuAffinityManager,
    pub wasapi: WasapiAudioManager,
    pub combat: CombatEngine,
    pub portraits: PortraitCache,
    pub hotkeys: HotkeyManager,

    pub monitors: Vec<MonitorInfo>,
    pub clients: Vec<DiscoveredClient>,
    pub running_apps: Vec<RunningAppInfo>,
    pub thumbnails: HashMap<isize, ThumbnailWindow>,
    pub region_windows: Vec<RegionEditorWindow>,

    pub all_thumbnails_hidden: bool,
    pub editing_regions_on_screen: bool,
    pub skipped_titles: HashSet<String>,
    pub selected_hwnds: HashSet<isize>,
    pub account_to_char_title: HashMap<u64, String>,
    restored_client_layouts: HashSet<(isize, String)>,

    last_active_client_title: String,
    last_active_eve_hwnd: isize,
    /// `(target_hwnd, prev_fg_hwnd, triggered_at)` tracked across rapid hotkey presses & DWM transitions
    pending_activation: Option<(isize, isize, Instant)>,
    last_non_eve_hwnd: isize,
    lost_focus_since: Option<Instant>,
    last_monitor_refresh: Instant,
    drag: Option<DragSession>,
    undo_stack: Vec<UndoSnapshot>,
    hovered_hwnd: Option<isize>,
    pub state_dirty: bool,
    pub exit_requested: bool,
}

impl AppManager {
    pub fn new(notify_hwnd: HWND) -> Self {
        Self::with_config(notify_hwnd, ConfigStore::open_default())
    }

    fn with_config(notify_hwnd: HWND, config: ConfigStore) -> Self {
        let base_dir = config.base_dir.clone();
        let mut hotkeys = HotkeyManager::new(notify_hwnd);
        hotkeys.configure(&config.profile);
        let monitors = enumerate_monitors();

        Self {
            started_at: Instant::now(),
            notify_hwnd,
            config,
            discovery: DiscoveryCache::new(),
            robin: RobinManager::new(),
            cpu_affinity: CpuAffinityManager::new(),
            wasapi: WasapiAudioManager::new(),
            combat: CombatEngine::new(),
            portraits: PortraitCache::new(base_dir),
            hotkeys,
            monitors,
            clients: Vec::new(),
            running_apps: Vec::new(),
            thumbnails: HashMap::new(),
            region_windows: Vec::new(),
            all_thumbnails_hidden: false,
            editing_regions_on_screen: false,
            skipped_titles: HashSet::new(),
            selected_hwnds: HashSet::new(),
            account_to_char_title: HashMap::new(),
            restored_client_layouts: HashSet::new(),
            last_active_client_title: String::new(),
            last_active_eve_hwnd: 0,
            pending_activation: None,
            last_non_eve_hwnd: 0,
            lost_focus_since: None,
            last_monitor_refresh: Instant::now(),
            drag: None,
            undo_stack: Vec::new(),
            hovered_hwnd: None,
            state_dirty: true,
            exit_requested: false,
        }
    }

    pub fn refresh_monitors(&mut self) {
        let next = enumerate_monitors();
        if !next.is_empty() {
            self.monitors = next;
            self.last_monitor_refresh = Instant::now();
            self.state_dirty = true;
        }
    }

    pub fn apply_refresh_timer(&self) {
        if self.notify_hwnd != 0 {
            let refresh_ms = self.config.profile.thumbnail_refresh_ms.clamp(50, 5000);
            unsafe {
                SetTimer(self.notify_hwnd, 1, refresh_ms, None);
            }
        }
    }

    /// Reset all transient per-profile runtime state whenever the active profile is switched,
    /// created, deleted, or imported, preventing cross-profile ClientLayout overwrites and Undo leaks.
    fn on_active_profile_replaced(&mut self) {
        self.restored_client_layouts.clear();
        self.undo_stack.clear();
        self.skipped_titles.clear();
        self.selected_hwnds.clear();
        self.pending_activation = None;
        self.drag = None;
        self.hovered_hwnd = None;
        self.hotkeys.set_suspended(false);
        self.set_region_edit_mode(false);
        self.hotkeys.configure(&self.config.profile);
        self.apply_refresh_timer();
        self.tick();
        self.state_dirty = true;
    }

    /// Resolve the authoritative active foreground HWND across rapid hotkey bursts and DWM
    /// borderless-fullscreen swapchain transitions (where `GetForegroundWindow()` transiently returns `0`
    /// or lags on `prev_fg` for 50-300ms).
    fn resolve_effective_foreground(&mut self, raw_fg: isize) -> isize {
        if let Some((target, prev_fg, at)) = self.pending_activation {
            if raw_fg == target {
                self.pending_activation = None;
                return target;
            }
            let elapsed = at.elapsed();
            if elapsed < Duration::from_millis(900)
                && (raw_fg == 0 || raw_fg == prev_fg || elapsed < Duration::from_millis(450))
                && unsafe { IsWindow(target) != 0 }
            {
                return target;
            }
            self.pending_activation = None;
        }
        raw_fg
    }

    /// Periodic tick (called by Win32 timer based on `thumbnailRefreshMs`).
    pub fn tick(&mut self) {
        if self.last_monitor_refresh.elapsed() >= Duration::from_secs(5) {
            self.monitors = enumerate_monitors();
            self.last_monitor_refresh = Instant::now();
        }

        let own_pid = std::process::id();
        let (mut clients, running_apps, fg_hwnd) =
            self.discovery.scan(&self.config.profile.preview_apps, own_pid);
        let effective_fg = self.resolve_effective_foreground(fg_hwnd);
        if effective_fg != fg_hwnd {
            for c in &mut clients {
                c.active = c.hwnd == effective_fg;
            }
        }

        // Remember last non-EVE window for Ctrl+Shift+Click return
        // (treat EVE-O Next's own frameless Settings UI, WebView2 child HWND, overlays, and region editors as managed!)
        let ui_hwnd = UiHost::active_host_hwnd().unwrap_or(0);
        let fg_is_own_ui = ui_hwnd != 0
            && (fg_hwnd == ui_hwnd || unsafe { fg_hwnd != 0 && IsChild(ui_hwnd, fg_hwnd) != 0 });
        let fg_is_managed = fg_is_own_ui
            || clients.iter().any(|c| c.hwnd == fg_hwnd)
            || self
                .thumbnails
                .values()
                .any(|t| t.thumb_hwnd == fg_hwnd || t.overlay_hwnd == fg_hwnd)
            || self.region_windows.iter().any(|r| r.hwnd == fg_hwnd)
            || fg_hwnd == self.notify_hwnd;
        if fg_hwnd != 0 && !fg_is_managed {
            self.last_non_eve_hwnd = fg_hwnd;
        }

        // Track focus loss for HideOnLostFocus
        if fg_is_managed {
            self.lost_focus_since = None;
        } else if self.lost_focus_since.is_none() {
            self.lost_focus_since = Some(Instant::now());
        }

        // Prune exited windows from restored layout tracker
        let live_keys: HashSet<(isize, String)> = clients.iter().map(|c| (c.hwnd, c.title.clone())).collect();
        self.restored_client_layouts.retain(|k| live_keys.contains(k));

        // Update active client & account-ID-to-character linking (for IncludeLoginClients)
        let mut active_eve_pid = None;
        for c in &clients {
            let mut restored_this_tick = false;
            if c.is_eve && !c.is_login {
                if let Some(acc) = c.account_id {
                    self.account_to_char_title.insert(acc, c.title.clone());
                }
                // Restore saved ClientLayout AT MOST ONCE per profile activation / client discovery,
                // using consistent screen coordinates (GetWindowRect <-> SetWindowPos) to prevent
                // taskbar work-area drift on repeated switches.
                if self.config.profile.track_client_window_positions && !c.minimized {
                    let key = (c.hwnd, c.title.clone());
                    if self.restored_client_layouts.insert(key) {
                        if let Some(saved) = self.config.profile.client_layout.get(&c.title) {
                            unsafe {
                                if saved.is_maximized {
                                    if !is_window_maximized(c.hwnd) {
                                        ShowWindow(c.hwnd, SW_SHOWMAXIMIZED);
                                        restored_this_tick = true;
                                    }
                                } else if saved.width > 200 && saved.height > 150 {
                                    let (wx, wy, ww, wh) = c.window_rect;
                                    let differs = (wx - saved.x).abs() > 2
                                        || (wy - saved.y).abs() > 2
                                        || (ww - saved.width).abs() > 2
                                        || (wh - saved.height).abs() > 2;
                                    if differs {
                                        SetWindowPos(
                                            c.hwnd,
                                            0,
                                            saved.x,
                                            saved.y,
                                            saved.width,
                                            saved.height,
                                            SWP_NOZORDER | SWP_NOACTIVATE,
                                        );
                                        restored_this_tick = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if c.active {
                if c.is_eve {
                    active_eve_pid = Some(c.pid);
                    self.last_active_eve_hwnd = c.hwnd;
                }
                if self.last_active_client_title != c.title {
                    self.last_active_client_title = c.title.clone();
                    self.state_dirty = true;
                }
                // Track client window position memory when truly OS-active and not minimized (screen coordinates),
                // skipping the tick on which we just issued SetWindowPos (so stale pre-move rect doesn't undo it!).
                if !restored_this_tick
                    && c.hwnd == fg_hwnd
                    && self.config.profile.track_client_window_positions
                    && !c.minimized
                    && c.is_eve
                    && !c.is_login
                {
                    let (wx, wy, ww, wh) = c.window_rect;
                    if ww > 200 && wh > 150 {
                        let is_max = is_window_maximized(c.hwnd);
                        let rect = if is_max {
                            if let Some(prev) = self.config.profile.client_layout.get(&c.title).copied() {
                                ClientLayoutRect { is_maximized: true, ..prev }
                            } else {
                                ClientLayoutRect { x: wx, y: wy, width: ww, height: wh, is_maximized: true }
                            }
                        } else {
                            ClientLayoutRect { x: wx, y: wy, width: ww, height: wh, is_maximized: false }
                        };
                        self.config.profile.client_layout.insert(c.title.clone(), rect);
                    }
                }
            }
        }

        // Tick combat log engine
        let char_names: Vec<String> = clients
            .iter()
            .filter(|c| !c.character_name.is_empty())
            .map(|c| c.character_name.clone())
            .collect();
        if self.combat.tick(&self.config.global.combat, &char_names) {
            self.state_dirty = true;
        }

        // Sync Robin DLL FPS & Wwise Audio muting
        let eve_pairs: Vec<(isize, u32)> = clients.iter().filter(|c| c.is_eve).map(|c| (c.hwnd, c.pid)).collect();
        self.robin.sync_clients(&eve_pairs, &self.config.profile.fps, &self.config.profile.audio);

        // Apply CPU Affinity & Zero-Injection WASAPI Background Audio Control
        let eve_pids: Vec<u32> = eve_pairs.iter().map(|(_, p)| *p).collect();
        let warm_pid = self.predict_next_cycle_pid(&clients);
        self.cpu_affinity.apply(
            self.config.profile.auto_cpu_affinity,
            active_eve_pid,
            warm_pid,
            &eve_pids,
        );
        self.wasapi.apply(
            self.config.profile.audio.mute_background_clients,
            self.config.profile.audio.background_volume_percent,
            active_eve_pid,
            &eve_pids,
        );

        // Update clients list & synchronize native DWM thumbnail windows
        for client in &mut clients {
            client.refresh_game_size(&self.clients);
        }
        // Logging into a different character can reuse the same client window.
        if clients.len() != self.clients.len() || clients.iter().zip(&self.clients)
            .any(|(new, old)| new.hwnd != old.hwnd || new.character_name != old.character_name || new.game_size != old.game_size) {
            self.state_dirty = true;
        }
        self.clients = clients;
        self.running_apps = running_apps;
        self.sync_thumbnails();
    }

    fn sync_thumbnails(&mut self) {
        let live_hwnds: HashSet<isize> = self.clients.iter().map(|c| c.hwnd).collect();
        self.thumbnails.retain(|hwnd, _| live_hwnds.contains(hwnd));
        self.selected_hwnds.retain(|hwnd| live_hwnds.contains(hwnd));
        if self.drag.as_ref().is_some_and(|d| !live_hwnds.contains(&d.anchor_hwnd)) {
            self.drag = None;
        }

        let hidden_due_to_focus = self.config.profile.hide_on_lost_focus
            && self
                .lost_focus_since
                .map(|t| t.elapsed().as_secs() >= self.config.profile.hide_delay_sec as u64)
                .unwrap_or(false);

        let prof = &self.config.profile;
        let combat_cfg = &self.config.global.combat;
        let online_visible_titles = visible_aspects(prof, &self.clients);
        let target_thumb_aspect = (prof.thumbnail_width.max(64) as f64)
            / (prof.thumbnail_height.max(48) as f64);

        for (idx, c) in self.clients.iter().enumerate() {
            let disabled = prof.disabled_thumbnails.iter().any(|t| t == &c.title);
            let hide_active = prof.hide_active_client && c.active;
            let should_show = !self.all_thumbnails_hidden && !hidden_due_to_focus && !disabled && !hide_active;

            let region_opt = if prof.regions_enabled {
                prof.regions.iter().find(|r| r.clients.iter().any(|name| name == &c.title))
            } else {
                None
            };

            let (base_x, base_y, base_w, base_h) = if let Some(reg) = region_opt {
                compute_region_tile_rect(reg, &c.title, &online_visible_titles, target_thumb_aspect)
            } else {
                let sz = prof.per_client_sizes.get(&c.title).copied().unwrap_or(SizeI32 {
                    width: prof.thumbnail_width,
                    height: prof.thumbnail_height,
                });
                let pos = self.resolve_thumbnail_position(c, idx, sz.width);
                (pos.x, pos.y, sz.width, sz.height)
            };

            let is_zoomed = prof.hover_zoom_enabled
                && self.hovered_hwnd == Some(c.hwnd)
                && self.drag.is_none()
                && region_opt.is_none()
                && !self.selected_hwnds.contains(&c.hwnd);
            let (tx, ty, tw, th) = if is_zoomed {
                compute_zoomed_rect(base_x, base_y, base_w, base_h, prof.hover_zoom_factor, &prof.hover_zoom_anchor)
            } else {
                (base_x, base_y, base_w, base_h)
            };

            let is_dragging_this = self
                .drag
                .as_ref()
                .map(|d| d.initial_positions.contains_key(&c.hwnd))
                .unwrap_or(false);

            if !self.thumbnails.contains_key(&c.hwnd) {
                if let Ok(tw_win) = ThumbnailWindow::create(
                    c.hwnd,
                    self.notify_hwnd,
                    tx,
                    ty,
                    tw,
                    th,
                    prof.always_on_top,
                    prof.show_frames,
                    prof.opacity,
                    prof.compatibility_mode,
                ) {
                    self.thumbnails.insert(c.hwnd, tw_win);
                }
            }

            if let Some(tw_win) = self.thumbnails.get_mut(&c.hwnd) {
                tw_win.set_compatibility_mode(prof.compatibility_mode, prof.opacity);
                tw_win.set_show_frames(prof.show_frames);
                // A fitted tile already has the client-area aspect. DWM's source
                // query may include the frame; do not letterbox it a second time.
                let fitted = region_opt.is_some_and(|r| r.fit_client_aspect) && c.game_size.is_some();
                tw_win.set_maintain_aspect(prof.maintain_aspect_ratio && !fitted);
                if !is_dragging_this {
                    tw_win.set_bounds(tx, ty, tw, th, prof.always_on_top, prof.opacity);
                }
                tw_win.zoomed = is_zoomed;
                tw_win.set_visible(should_show);
                tw_win.refresh_compat_capture();

                let skipped = self.skipped_titles.contains(&c.title);
                tw_win.update_context_meta(
                    &self.config.global.menu_order,
                    &self.config.global.language,
                    &self.config.global.menu_theme,
                    prof.maintain_aspect_ratio,
                    skipped,
                    region_opt.is_some(),
                    fitted,
                );

                let summary = self.combat.summary_for(&c.character_name, combat_cfg);
                let ov = build_overlay_data(
                    prof,
                    combat_cfg,
                    &c.title,
                    c.active,
                    skipped,
                    self.selected_hwnds.contains(&c.hwnd),
                    summary,
                );
                tw_win.update_overlay(ov);
            }
        }
    }

    fn resolve_thumbnail_position(&self, c: &DiscoveredClient, idx: usize, width: i32) -> PointI32 {
        let prof = &self.config.profile;
        if c.is_login {
            return PointI32 {
                x: prof.login_thumbnail_x + (idx as i32 * 24),
                y: prof.login_thumbnail_y,
            };
        }
        if prof.per_client_layout && !self.last_active_client_title.is_empty() {
            if let Some(layout) = prof.per_client_layouts.get(&self.last_active_client_title) {
                if let Some(&pt) = layout.get(&c.title) {
                    return pt;
                }
            }
        }
        if let Some(&pt) = prof.flat_layout.get(&c.title) {
            return pt;
        }
        PointI32 {
            x: 40 + (idx as i32) * (width + 12),
            y: 40,
        }
    }

    /// Activate & focus a managed client with immediate (<0.3ms) thumbnail highlight feedback,
    /// deterministic pending-target tracking, Robin `PrepareForFocus`, and non-blocking minimize.
    pub fn activate_client(&mut self, target_hwnd: isize) {
        self.activate_client_ex(target_hwnd, false);
    }

    pub fn activate_client_ex(&mut self, target_hwnd: isize, from_wm_hotkey: bool) {
        if target_hwnd == 0 {
            return;
        }
        let raw_fg = unsafe { GetForegroundWindow() };
        self.pending_activation = Some((target_hwnd, raw_fg, Instant::now()));

        // Immediately flip active state & repaint thumbnail highlight BEFORE foreground switch
        // so visual feedback is instantaneous (0ms timer wait!).
        let mut target_eve_pid = None;
        for c in &mut self.clients {
            let is_target = c.hwnd == target_hwnd;
            c.active = is_target;
            if is_target {
                if c.is_eve {
                    self.last_active_eve_hwnd = c.hwnd;
                    target_eve_pid = Some(c.pid);
                }
                if self.last_active_client_title != c.title {
                    self.last_active_client_title = c.title.clone();
                }
            }
        }
        self.sync_thumbnails();

        self.robin.prepare_for_focus(target_hwnd);
        force_foreground_window_ex(target_hwnd, from_wm_hotkey);

        unsafe {
            // Minimize inactive clients asynchronously so DX11 resize animations never stall hotkeys
            if self.config.profile.minimize_inactive_clients {
                for c in &self.clients {
                    if c.hwnd == target_hwnd || !c.is_eve {
                        continue;
                    }
                    let is_priority = self.config.profile.priority_clients.iter().any(|p| p == &c.title);
                    if !is_priority {
                        let _ = ShowWindowAsync(c.hwnd, SW_MINIMIZE);
                    }
                }
            }
        }

        // Notify Robin of the next predicted client in cycle group
        if let Some(next_hwnd) = self.predict_next_cycle_hwnd(target_hwnd) {
            self.robin.set_predicted_focus(next_hwnd, 4000);
        }
        // Immediately update zero-injection WASAPI background volume on focus switch
        let eve_pids: Vec<u32> = self.clients.iter().filter(|c| c.is_eve).map(|c| c.pid).collect();
        self.wasapi.apply(
            self.config.profile.audio.mute_background_clients,
            self.config.profile.audio.background_volume_percent,
            target_eve_pid,
            &eve_pids,
        );
        self.state_dirty = true;
    }

    pub fn minimize_client(&mut self, hwnd: isize) {
        unsafe {
            ShowWindow(hwnd, SW_MINIMIZE);
        }
        self.state_dirty = true;
    }

    pub fn minimize_all_clients(&mut self) {
        unsafe {
            for c in &self.clients {
                let is_priority = self.config.profile.priority_clients.iter().any(|p| p == &c.title);
                if !is_priority {
                    ShowWindow(c.hwnd, SW_MINIMIZE);
                }
            }
        }
        self.state_dirty = true;
    }

    pub fn return_to_last_non_eve(&mut self) {
        if self.last_non_eve_hwnd != 0 && unsafe { IsWindow(self.last_non_eve_hwnd) != 0 } {
            force_foreground_window(self.last_non_eve_hwnd);
        }
    }

    /// Advance logical cycle target by one hotkey step without executing Win32 window activation yet
    /// (used to coalesce rapid multi-press bursts cleanly before activating the final target once).
    pub fn step_hotkey_target(&mut self, hotkey_id: i32) -> Option<isize> {
        let action = self.hotkeys.lookup_action(hotkey_id)?;
        let raw_fg = unsafe { GetForegroundWindow() };
        let base_fg = self.resolve_effective_foreground(raw_fg);
        let next = match action {
            HotkeyAction::CycleForward(gid) => self.compute_cycle_group_next(&gid, true, base_fg)?,
            HotkeyAction::CycleBackward(gid) => self.compute_cycle_group_next(&gid, false, base_fg)?,
            HotkeyAction::CycleLogin => self.compute_cycle_login_next(base_fg)?,
        };
        self.pending_activation = Some((next, raw_fg, Instant::now()));
        Some(next)
    }

    /// Handle global hotkey trigger (`CycleForward`, `CycleBackward`, `CycleLogin`).
    #[allow(dead_code)]
    pub fn handle_hotkey_id(&mut self, hotkey_id: i32) {
        if let Some(target) = self.step_hotkey_target(hotkey_id) {
            self.activate_client_ex(target, false);
        }
    }

    fn compute_cycle_group_next(&self, group_id: &str, forward: bool, base_fg: isize) -> Option<isize> {
        let group = self.config.profile.cycle_groups.iter().find(|g| g.id == group_id)?;
        let ordered_hwnds = self.resolve_cycle_order(group);
        if ordered_hwnds.is_empty() {
            return None;
        }
        let next = if let Some(pos) = ordered_hwnds.iter().position(|&h| h == base_fg) {
            let len = ordered_hwnds.len();
            if forward {
                ordered_hwnds[(pos + 1) % len]
            } else {
                ordered_hwnds[(pos + len - 1) % len]
            }
        } else {
            let fg_is_other_eve = self.clients.iter().any(|c| c.hwnd == base_fg && c.is_eve);
            if !fg_is_other_eve
                && self.last_active_eve_hwnd != 0
                && ordered_hwnds.contains(&self.last_active_eve_hwnd)
            {
                // Returning from a non-EVE app (browser/chat/UI): bring back the last active EVE ship first!
                self.last_active_eve_hwnd
            } else {
                ordered_hwnds[0]
            }
        };
        Some(next)
    }

    fn resolve_cycle_order(&self, group: &CycleGroupConfig) -> Vec<isize> {
        let mut hwnds = Vec::new();
        for name in &group.clients {
            if self.skipped_titles.contains(name) {
                continue;
            }
            if let Some(c) = self.clients.iter().find(|c| &c.title == name) {
                hwnds.push(c.hwnd);
            } else if group.include_login_clients {
                // Account-ID linking: find a login window whose accountId matches this character
                if let Some((&acc_id, _)) = self.account_to_char_title.iter().find(|(_, t)| *t == name) {
                    if let Some(login_c) = self.clients.iter().find(|c| c.is_login && c.account_id == Some(acc_id)) {
                        hwnds.push(login_c.hwnd);
                    }
                }
            }
        }
        if group.include_login_clients {
            for c in &self.clients {
                if c.is_login && !hwnds.contains(&c.hwnd) {
                    hwnds.push(c.hwnd);
                }
            }
        }
        hwnds
    }

    fn compute_cycle_login_next(&self, base_fg: isize) -> Option<isize> {
        let logins: Vec<isize> = self.clients.iter().filter(|c| c.is_login).map(|c| c.hwnd).collect();
        if logins.is_empty() {
            return None;
        }
        let next = if let Some(pos) = logins.iter().position(|&h| h == base_fg) {
            logins[(pos + 1) % logins.len()]
        } else {
            logins[0]
        };
        Some(next)
    }

    fn predict_next_cycle_hwnd(&self, current_hwnd: isize) -> Option<isize> {
        for g in &self.config.profile.cycle_groups {
            let order = self.resolve_cycle_order(g);
            if let Some(pos) = order.iter().position(|&h| h == current_hwnd) {
                if order.len() > 1 {
                    return Some(order[(pos + 1) % order.len()]);
                }
            }
        }
        None
    }

    fn predict_next_cycle_pid(&self, clients: &[DiscoveredClient]) -> Option<u32> {
        let fg = self
            .pending_activation
            .map(|(target, _, _)| target)
            .unwrap_or_else(|| unsafe { GetForegroundWindow() });
        let next_hwnd = self.predict_next_cycle_hwnd(fg)?;
        clients.iter().find(|c| c.hwnd == next_hwnd).map(|c| c.pid)
    }

    // --- Drag, Snapping, Multi-select, Context Menu & Region Editing ---

    pub fn push_undo(&mut self) {
        if self.undo_stack.len() >= 25 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(UndoSnapshot {
            flat_layout: self.config.profile.flat_layout.clone(),
            per_client_layouts: self.config.profile.per_client_layouts.clone(),
            per_client_sizes: self.config.profile.per_client_sizes.clone(),
            thumbnail_width: self.config.profile.thumbnail_width,
            thumbnail_height: self.config.profile.thumbnail_height,
            regions: self.config.profile.regions.clone(),
            dock_order: self.config.profile.dock_order.clone(),
            cycle_orders: self.config.profile.cycle_groups.iter().map(|g| (g.id.clone(), g.clients.clone())).collect(),
            regions_enabled: self.config.profile.regions_enabled,
            region_drag_docking: self.config.profile.region_drag_docking,
            login_position: PointI32 {
                x: self.config.profile.login_thumbnail_x,
                y: self.config.profile.login_thumbnail_y,
            },
        });
    }

    pub fn undo(&mut self) {
        if let Some(snap) = self.undo_stack.pop() {
            self.drag = None;
            self.config.profile.flat_layout = snap.flat_layout;
            self.config.profile.per_client_layouts = snap.per_client_layouts;
            self.config.profile.per_client_sizes = snap.per_client_sizes;
            self.config.profile.thumbnail_width = snap.thumbnail_width;
            self.config.profile.thumbnail_height = snap.thumbnail_height;
            self.config.profile.regions = snap.regions;
            self.config.profile.dock_order = snap.dock_order;
            for group in &mut self.config.profile.cycle_groups {
                if let Some((_, order)) = snap.cycle_orders.iter().find(|(id, _)| id == &group.id) {
                    project_order(&mut group.clients, order);
                }
            }
            self.config.profile.regions_enabled = snap.regions_enabled;
            self.config.profile.region_drag_docking = snap.region_drag_docking;
            self.config.profile.login_thumbnail_x = snap.login_position.x;
            self.config.profile.login_thumbnail_y = snap.login_position.y;
            if self.editing_regions_on_screen {
                self.set_region_edit_mode(true);
            }
            let _ = self.config.save_profile();
            self.sync_thumbnails();
            self.state_dirty = true;
        }
    }

    pub fn on_drag_start(&mut self, anchor_hwnd: isize, start_cursor: (i32, i32), single: bool) {
        if !self.thumbnails.contains_key(&anchor_hwnd) { return; }
        let prof = &self.config.profile;
        // A dock is a persistent group, independent of the setting for dropping new
        // clients into it. Alt explicitly picks one member instead of the group.
        let dock_for = |c: &DiscoveredClient| {
            if !prof.regions_enabled { return None; }
            prof.regions.iter().find(|r| r.clients.contains(&c.title))
        };
        let group = self.clients.iter().find(|c| !single && c.hwnd == anchor_hwnd).and_then(dock_for);
        let multi = !single && self.selected_hwnds.contains(&anchor_hwnd);
        let initial_positions = self.clients.iter().filter_map(|c| {
            let member = if let Some(reg) = group {
                dock_for(c).is_some_and(|r| r.id == reg.id)
            } else {
                c.hwnd == anchor_hwnd || (multi && self.selected_hwnds.contains(&c.hwnd) && dock_for(c).is_none())
            };
            let tw = self.thumbnails.get(&c.hwnd)?;
            member.then_some((c.hwnd, (tw.x, tw.y)))
        }).collect();
        self.drag = Some(DragSession {
            anchor_hwnd,
            start_cursor,
            initial_positions,
            target: None,
            hint: DropHint::default(),
            moving_region: group.map(|r| RegionDrag {
                id: r.id.clone(),
                origin: PointI32 { x: r.x, y: r.y },
                target: PointI32 { x: r.x, y: r.y },
                width: r.width,
                height: r.height,
            }),
            single,
        });
    }

    pub fn on_drag_move(&mut self, cx: i32, cy: i32) {
        let Some(ref mut drag) = self.drag else { return };
        let raw_dx = cx - drag.start_cursor.0;
        let raw_dy = cy - drag.start_cursor.1;
        let shift_held = unsafe { (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };

        // Snap the outer edges, never an inner tile of a dock.
        let (anchor_ix, anchor_iy, anchor_w, anchor_h) = if let Some(reg) = &drag.moving_region {
            (reg.origin.x, reg.origin.y, reg.width, reg.height)
        } else {
            let Some(&(x, y)) = drag.initial_positions.get(&drag.anchor_hwnd) else { return };
            let Some(tw) = self.thumbnails.get(&drag.anchor_hwnd) else { return };
            (x, y, tw.width, tw.height)
        };

        let mut target_x = anchor_ix + raw_dx;
        let mut target_y = anchor_iy + raw_dy;

        // Magnetic snapping (other thumbnails + all monitor edges; Shift bypasses)
        if self.config.profile.snap_enabled && !shift_held {
            let mut snap_x = target_x;
            let mut snap_y = target_y;
            let mut best_dx = SNAP_THRESHOLD_PX + 1;
            let mut best_dy = SNAP_THRESHOLD_PX + 1;

            // Snap to monitor edges
            for m in &self.monitors {
                let candidates_x = [m.x, m.x + m.width - anchor_w];
                let candidates_y = [m.y, m.y + m.height - anchor_h];
                for cand in candidates_x {
                    let d = (target_x - cand).abs();
                    if d < best_dx { best_dx = d; snap_x = cand; }
                }
                for cand in candidates_y {
                    let d = (target_y - cand).abs();
                    if d < best_dy { best_dy = d; snap_y = cand; }
                }
            }
            // Snap to other non-dragged thumbnails
            for (&oh, ot) in &self.thumbnails {
                if drag.initial_positions.contains_key(&oh) || !ot.visible {
                    continue;
                }
                let candidates_x = [ot.x, ot.x + ot.width, ot.x - anchor_w, ot.x + ot.width - anchor_w];
                let candidates_y = [ot.y, ot.y + ot.height, ot.y - anchor_h, ot.y + ot.height - anchor_h];
                for cand in candidates_x {
                    let d = (target_x - cand).abs();
                    if d < best_dx { best_dx = d; snap_x = cand; }
                }
                for cand in candidates_y {
                    let d = (target_y - cand).abs();
                    if d < best_dy { best_dy = d; snap_y = cand; }
                }
            }
            target_x = snap_x;
            target_y = snap_y;
        }

        let final_dx = target_x - anchor_ix;
        let final_dy = target_y - anchor_iy;

        // Detect drag-docking hover over any configured Region
        drag.target = None;
        if let Some(reg) = &mut drag.moving_region {
            reg.target = PointI32 { x: target_x, y: target_y };
            if let Some(editor) = self.region_windows.iter().find(|rw| rw.id == reg.id) {
                unsafe {
                    SetWindowPos(editor.hwnd, 0, target_x, target_y, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
                }
            }
        } else if self.config.profile.regions_enabled && self.config.profile.region_drag_docking {
            // Hit-test the pointer, not a snapped edge or the center of a zoomed thumbnail.
            let p = &self.config.profile;
            if let Some(reg) = p.regions.iter().find(|r| cx >= r.x && cx < r.x+r.width && cy >= r.y && cy < r.y+r.height) {
                drag.target = dock_drop(p, reg, &self.clients, &drag.initial_positions, (cx, cy), drag.single);
            }
        }

        let aot = self.config.profile.always_on_top;
        let op = self.config.profile.opacity;
        for (&h, &(ix, iy)) in &drag.initial_positions {
            if let Some(tw) = self.thumbnails.get_mut(&h) {
                let w = tw.width;
                let ht = tw.height;
                tw.set_bounds(ix + final_dx, iy + final_dy, w, ht, aot, op);
            }
        }
        if let Some(t) = &drag.target {
            if !self.all_thumbnails_hidden {
                drag.hint.show(t.rect, t.slot + 1, t.total, &t.name, self.config.global.language == "en");
            } else {
                drag.hint.hide();
            }
        } else {
            drag.hint.hide();
        }
    }

    pub fn on_drag_end(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        drag.hint.hide();

        // No layout mutation until release: one undo snapshot and one disk write per drag.
        if let Some(reg) = &drag.moving_region {
            if reg.origin == reg.target { return; }
        }
        if let Some(t) = &drag.target {
            if self.config.profile.regions.iter().any(|r| r.id == t.id && r.clients == t.clients) {
                self.sync_thumbnails();
                return;
            }
        }
        self.push_undo();
        if let Some(moved) = drag.moving_region {
            // Move only the container, preserving order, offline members and fallback layouts.
            if let Some(reg) = self.config.profile.regions.iter_mut().find(|r| r.id == moved.id) {
                reg.x = moved.target.x;
                reg.y = moved.target.y;
            }
        } else if let Some(t) = drag.target {
            let p = &mut self.config.profile;
            for r in &mut p.regions {
                if r.id == t.id { r.clients.clone_from(&t.clients); }
                else { r.clients.retain(|n| !t.clients.contains(n)); }
            }
            p.record_dock_order(Some(&t.id));
        } else {
            // Alt permits undocking even if dropping into another dock is disabled.
            if self.config.profile.regions_enabled && (drag.single || self.config.profile.region_drag_docking) {
                for &h in drag.initial_positions.keys() {
                    if let Some(title) = self.clients.iter().find(|c| c.hwnd == h).map(|c| c.title.clone()) {
                        for r in &mut self.config.profile.regions {
                            r.clients.retain(|n| n != &title);
                        }
                    }
                }
            }
            // Save updated flat/per-client coordinates
            for &h in drag.initial_positions.keys() {
                if let (Some(c), Some(tw)) = (
                    self.clients.iter().find(|c| c.hwnd == h),
                    self.thumbnails.get(&h),
                ) {
                    if c.is_login {
                        let index = self.clients.iter().position(|cl| cl.hwnd == h).unwrap_or(0);
                        self.config.profile.login_thumbnail_x = tw.x - index as i32 * 24;
                        self.config.profile.login_thumbnail_y = tw.y;
                    } else if self.config.profile.per_client_layout && !self.last_active_client_title.is_empty() {
                        self.config
                            .profile
                            .per_client_layouts
                            .entry(self.last_active_client_title.clone())
                            .or_default()
                            .insert(c.title.clone(), PointI32 { x: tw.x, y: tw.y });
                    } else {
                        self.config.profile.flat_layout.insert(c.title.clone(), PointI32 { x: tw.x, y: tw.y });
                    }
                }
            }
        }

        let _ = self.config.save_profile();
        self.sync_thumbnails();
        self.state_dirty = true;
    }

    pub fn on_toggle_select(&mut self, hwnd: isize) {
        if !self.selected_hwnds.remove(&hwnd) {
            self.selected_hwnds.insert(hwnd);
        }
        self.sync_thumbnails();
    }

    pub fn on_hover_enter(&mut self, hwnd: isize) {
        if self.config.profile.hover_zoom_enabled {
            self.hovered_hwnd = Some(hwnd);
            self.sync_thumbnails();
        }
    }

    pub fn on_hover_leave(&mut self, hwnd: isize) {
        if self.hovered_hwnd == Some(hwnd) {
            self.hovered_hwnd = None;
            self.sync_thumbnails();
        }
    }

    pub fn on_context_cmd(&mut self, hwnd: isize, cmd: u32) {
        let title = self.clients.iter().find(|c| c.hwnd == hwnd).map(|c| c.title.clone()).unwrap_or_default();
        match cmd {
            CMD_MINIMIZE => self.minimize_client(hwnd),
            CMD_MINIMIZE_ALL => self.minimize_all_clients(),
            CMD_SKIP_CYCLE => {
                if !title.is_empty() {
                    if !self.skipped_titles.remove(&title) {
                        self.skipped_titles.insert(title);
                    }
                    self.sync_thumbnails();
                    self.state_dirty = true;
                }
            }
            CMD_MOVE => {
                if let Some(tw) = self.thumbnails.get(&hwnd) {
                    let start = tw.begin_interactive_move();
                    self.on_drag_start(hwnd, start, false);
                }
            }
            CMD_RESIZE_INDIVIDUAL_UP | CMD_RESIZE_INDIVIDUAL_DOWN => {
                if !title.is_empty() {
                    self.push_undo();
                    let factor = if cmd == CMD_RESIZE_INDIVIDUAL_UP { 1.1 } else { 0.9 };
                    let cur = self.config.profile.per_client_sizes.get(&title).copied().unwrap_or(SizeI32 {
                        width: self.config.profile.thumbnail_width,
                        height: self.config.profile.thumbnail_height,
                    });
                    let nw = ((cur.width as f64 * factor).round() as i32)
                        .clamp(self.config.profile.min_width, self.config.profile.max_width);
                    let mut nh = ((cur.height as f64 * factor).round() as i32)
                        .clamp(self.config.profile.min_height, self.config.profile.max_height);
                    if self.config.profile.maintain_aspect_ratio {
                        let aspect = self
                            .thumbnails
                            .get(&hwnd)
                            .and_then(|tw| tw.query_source_aspect())
                            .unwrap_or(16.0 / 9.0);
                        nh = ((nw as f64 / aspect).round() as i32)
                            .clamp(self.config.profile.min_height, self.config.profile.max_height);
                    }
                    self.config.profile.per_client_sizes.insert(title, SizeI32 { width: nw, height: nh });
                    let _ = self.config.save_profile();
                    self.sync_thumbnails();
                    self.state_dirty = true;
                }
            }
            CMD_RESIZE_ALL_UP | CMD_RESIZE_ALL_DOWN => {
                self.push_undo();
                let factor = if cmd == CMD_RESIZE_ALL_UP { 1.1 } else { 0.9 };
                let min_w = self.config.profile.min_width;
                let max_w = self.config.profile.max_width;
                let min_h = self.config.profile.min_height;
                let max_h = self.config.profile.max_height;
                let nw = ((self.config.profile.thumbnail_width as f64 * factor).round() as i32).clamp(min_w, max_w);
                let mut nh = ((self.config.profile.thumbnail_height as f64 * factor).round() as i32).clamp(min_h, max_h);
                if self.config.profile.maintain_aspect_ratio {
                    let aspect = self
                        .thumbnails
                        .get(&hwnd)
                        .and_then(|tw| tw.query_source_aspect())
                        .unwrap_or(16.0 / 9.0);
                    nh = ((nw as f64 / aspect).round() as i32).clamp(min_h, max_h);
                }
                self.config.profile.thumbnail_width = nw;
                self.config.profile.thumbnail_height = nh;
                for sz in self.config.profile.per_client_sizes.values_mut() {
                    sz.width = ((sz.width as f64 * factor).round() as i32).clamp(min_w, max_w);
                    sz.height = ((sz.height as f64 * factor).round() as i32).clamp(min_h, max_h);
                }
                let _ = self.config.save_profile();
                self.sync_thumbnails();
                self.state_dirty = true;
            }
            CMD_TOGGLE_ASPECT => {
                self.config.profile.maintain_aspect_ratio = !self.config.profile.maintain_aspect_ratio;
                if self.config.profile.maintain_aspect_ratio {
                    let aspect = self
                        .thumbnails
                        .get(&hwnd)
                        .and_then(|tw| tw.query_source_aspect())
                        .unwrap_or(16.0 / 9.0);
                    self.config.profile.thumbnail_height = ((self.config.profile.thumbnail_width as f64 / aspect).round() as i32)
                        .clamp(self.config.profile.min_height, self.config.profile.max_height);
                }
                let _ = self.config.save_profile();
                self.sync_thumbnails();
                self.state_dirty = true;
            }
            CMD_RESET_ASPECT => {
                let info = self
                    .thumbnails
                    .get(&hwnd)
                    .and_then(|tw| tw.query_source_aspect().map(|aspect| (aspect, tw.width)));
                if let Some((aspect, nw)) = info {
                    self.push_undo();
                    let nh = ((nw as f64 / aspect).round() as i32)
                        .clamp(self.config.profile.min_height, self.config.profile.max_height);
                    self.config.profile.per_client_sizes.insert(title, SizeI32 { width: nw, height: nh });
                    let _ = self.config.save_profile();
                    self.sync_thumbnails();
                    self.state_dirty = true;
                }
            }
            CMD_RESET_DEFAULT_SIZE => {
                self.push_undo();
                self.config.profile.per_client_sizes.remove(&title);
                let _ = self.config.save_profile();
                self.sync_thumbnails();
                self.state_dirty = true;
            }
            CMD_UNDOCK => {
                self.push_undo();
                for r in &mut self.config.profile.regions {
                    r.clients.retain(|n| n != &title);
                }
                let _ = self.config.save_profile();
                self.sync_thumbnails();
                self.state_dirty = true;
            }
            CMD_UNDO => self.undo(),
            _ => {}
        }
    }

    pub fn set_region_edit_mode(&mut self, enabled: bool) {
        self.editing_regions_on_screen = enabled;
        self.region_windows.clear();
        if enabled {
            for reg in &self.config.profile.regions {
                if let Some(rw) = RegionEditorWindow::create(reg, self.notify_hwnd) {
                    self.region_windows.push(rw);
                }
            }
        }
        self.state_dirty = true;
    }

    pub fn on_region_window_moved(&mut self, reg_hwnd: HWND) {
        if let Some(rw) = self.region_windows.iter().find(|r| r.hwnd == reg_hwnd) {
            let (x, y, w, h) = rw.current_rect();
            if let Some(idx) = self.config.profile.regions.iter().position(|r| r.id == rw.id) {
                let old = &self.config.profile.regions[idx];
                if (old.x, old.y, old.width, old.height) == (x, y, w, h) { return; }
                self.push_undo();
                let cfg = &mut self.config.profile.regions[idx];
                cfg.x = x;
                cfg.y = y;
                if (cfg.width, cfg.height) != (w, h) { cfg.fit_client_aspect = false; }
                cfg.width = w;
                cfg.height = h;
                let _ = self.config.save_profile();
                self.sync_thumbnails();
                self.state_dirty = true;
            }
        }
    }

    /// Build exact `FullAppSnapshot` JSON matching `CONTRACT.md`.
    pub fn build_snapshot(&mut self) -> FullAppSnapshot {
        let (ws_mb, _) = get_process_memory_mb();
        let prof = &self.config.profile;
        let combat_cfg = &self.config.global.combat;

        let clients: Vec<ClientSnapshot> = self
            .clients
            .iter()
            .map(|c| {
                let tw = self.thumbnails.get(&c.hwnd);
                let (x, y, width, height) = tw
                    .map(|t| (t.x, t.y, t.width, t.height))
                    .unwrap_or((0, 0, prof.thumbnail_width, prof.thumbnail_height));
                let region_id = prof
                    .regions
                    .iter()
                    .find(|r| r.clients.iter().any(|n| n == &c.title))
                    .map(|r| r.id.clone());
                let portrait_data_url = if c.is_eve && !c.is_login && !c.character_name.is_empty() {
                    self.portraits.get_or_request(&c.character_name)
                } else {
                    None
                };
                let summary = self.combat.summary_for(&c.character_name, combat_cfg);
                ClientSnapshot {
                    hwnd: c.hwnd,
                    pid: c.pid,
                    title: c.title.clone(),
                    character_name: c.character_name.clone(),
                    process_name: c.process_name.clone(),
                    is_eve: c.is_eve,
                    is_login: c.is_login,
                    account_id: c.account_id,
                    active: c.active,
                    thumbnail_hidden: prof.disabled_thumbnails.iter().any(|t| t == &c.title),
                    skipped: self.skipped_titles.contains(&c.title),
                    priority: prof.priority_clients.iter().any(|t| t == &c.title),
                    robin_hooked: self.robin.is_hooked(c.hwnd),
                    region_id,
                    game_size: c.game_size,
                    x,
                    y,
                    width,
                    height,
                    portrait_data_url,
                    solar_system: summary.solar_system,
                    incoming_dps: summary.incoming_dps,
                    outgoing_dps: summary.outgoing_dps,
                    incoming_rep: summary.incoming_rep,
                    outgoing_rep: summary.outgoing_rep,
                    flashing: summary.flashing,
                }
            })
            .collect();

        FullAppSnapshot {
            runtime: RuntimeSnapshot {
                engine: "rust".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                pid: std::process::id(),
                working_set_mb: ws_mb,
                robin_dll_present: self.robin.is_dll_present(),
                robin_hooked_count: self.robin.hooked_count(),
                webview_auto_destroy: true,
                uptime_sec: self.started_at.elapsed().as_secs(),
            },
            global: self.config.global.clone(),
            profile: self.config.profile.clone(),
            monitors: self.monitors.clone(),
            clients,
            running_apps: self.running_apps.clone(),
            combat_events: self.combat.recent_events(),
            all_thumbnails_hidden: self.all_thumbnails_hidden,
            editing_regions_on_screen: self.editing_regions_on_screen,
            can_undo_layout: !self.undo_stack.is_empty(),
        }
    }

    /// Execute any WebView2 IPC command defined in `CONTRACT.md` §3.
    pub fn handle_command(&mut self, cmd: &str, payload: &Value) -> Result<Value, String> {
        match cmd {
            "getState" => Ok(serde_json::to_value(self.build_snapshot()).map_err(|e| e.to_string())?),
            "listFonts" => Ok(json!(crate::win32_util::installed_fonts())),
            "updateGlobal" => {
                let patch = payload.get("patch").unwrap_or(payload);
                self.config.patch_global(patch)?;
                self.sync_thumbnails();
                self.state_dirty = true;
                Ok(serde_json::to_value(self.build_snapshot()).map_err(|e| e.to_string())?)
            }
            "updateProfile" => {
                let patch = payload.get("patch").unwrap_or(payload);
                let prev_refresh = self.config.profile.thumbnail_refresh_ms;
                let width_changed = patch.get("thumbnailWidth").is_some() && patch.get("thumbnailHeight").is_none();
                let height_changed = patch.get("thumbnailHeight").is_some() && patch.get("thumbnailWidth").is_none();
                self.config.patch_profile(patch)?;
                if self.config.profile.maintain_aspect_ratio && (width_changed || height_changed) {
                    let sample_aspect = self
                        .thumbnails
                        .values()
                        .find_map(|tw| tw.query_source_aspect())
                        .unwrap_or(16.0 / 9.0);
                    if width_changed {
                        self.config.profile.thumbnail_height = ((self.config.profile.thumbnail_width as f64 / sample_aspect).round() as i32)
                            .clamp(48, 1080);
                    } else {
                        self.config.profile.thumbnail_width = ((self.config.profile.thumbnail_height as f64 * sample_aspect).round() as i32)
                            .clamp(64, 1920);
                    }
                    let _ = self.config.save_profile();
                }
                if self.config.profile.thumbnail_refresh_ms != prev_refresh {
                    self.apply_refresh_timer();
                }
                self.hotkeys.configure(&self.config.profile);
                self.sync_thumbnails();
                // Immediately apply Robin, WASAPI & CPU affinity changes without waiting for next timer tick
                let eve_pairs: Vec<(isize, u32)> = self.clients.iter().filter(|c| c.is_eve).map(|c| (c.hwnd, c.pid)).collect();
                self.robin.sync_clients(&eve_pairs, &self.config.profile.fps, &self.config.profile.audio);
                let eve_pids: Vec<u32> = eve_pairs.iter().map(|(_, p)| *p).collect();
                let active_eve_pid = self.clients.iter().find(|c| c.is_eve && c.active).map(|c| c.pid);
                let warm_pid = self.predict_next_cycle_pid(&self.clients);
                self.cpu_affinity.apply(self.config.profile.auto_cpu_affinity, active_eve_pid, warm_pid, &eve_pids);
                self.wasapi.apply(
                    self.config.profile.audio.mute_background_clients,
                    self.config.profile.audio.background_volume_percent,
                    active_eve_pid,
                    &eve_pids,
                );
                self.state_dirty = true;
                Ok(serde_json::to_value(self.build_snapshot()).map_err(|e| e.to_string())?)
            }
            "switchProfile" => {
                let name = payload.get("name").and_then(|v| v.as_str()).ok_or("Missing name")?;
                self.config.switch_profile(name)?;
                self.on_active_profile_replaced();
                Ok(serde_json::to_value(self.build_snapshot()).map_err(|e| e.to_string())?)
            }
            "createProfile" => {
                let name = payload.get("name").and_then(|v| v.as_str()).ok_or("Missing name")?;
                let clone_from = payload.get("cloneFrom").and_then(|v| v.as_str());
                self.config.create_profile(name, clone_from)?;
                self.on_active_profile_replaced();
                Ok(serde_json::to_value(self.build_snapshot()).map_err(|e| e.to_string())?)
            }
            "renameProfile" => {
                let old_name = payload.get("oldName").and_then(|v| v.as_str()).ok_or("Missing oldName")?;
                let new_name = payload.get("newName").and_then(|v| v.as_str()).ok_or("Missing newName")?;
                self.config.rename_profile(old_name, new_name)?;
                self.state_dirty = true;
                Ok(serde_json::to_value(self.build_snapshot()).map_err(|e| e.to_string())?)
            }
            "deleteProfile" => {
                let name = payload.get("name").and_then(|v| v.as_str()).ok_or("Missing name")?;
                self.config.delete_profile(name)?;
                self.on_active_profile_replaced();
                Ok(serde_json::to_value(self.build_snapshot()).map_err(|e| e.to_string())?)
            }
            "importLegacyProfiles" => {
                let folder = payload
                    .get("folderPath")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing folderPath")?;
                let summary = self.config.import_legacy_profiles(&PathBuf::from(folder))?;
                self.on_active_profile_replaced();
                Ok(json!({
                    "summary": summary,
                    "state": self.build_snapshot(),
                }))
            }
            "setHotkeySuspend" => {
                let suspended = payload.get("suspended").and_then(|v| v.as_bool()).unwrap_or(false);
                self.hotkeys.set_suspended(suspended);
                Ok(json!({ "suspended": suspended }))
            }
            "toggleAllThumbnails" => {
                self.all_thumbnails_hidden = payload
                    .get("hidden")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(!self.all_thumbnails_hidden);
                self.sync_thumbnails();
                self.state_dirty = true;
                Ok(json!({ "allThumbnailsHidden": self.all_thumbnails_hidden }))
            }
            "minimizeAllClients" => {
                self.minimize_all_clients();
                Ok(json!({ "ok": true }))
            }
            "activateClient" => {
                let hwnd = payload.get("hwnd").and_then(|v| v.as_i64()).ok_or("Missing hwnd")? as isize;
                self.activate_client(hwnd);
                Ok(json!({ "ok": true }))
            }
            "toggleClientThumbnail" => {
                let title = payload.get("title").and_then(|v| v.as_str()).ok_or("Missing title")?;
                let disabled = payload.get("disabled").and_then(|v| v.as_bool()).unwrap_or(true);
                self.config.profile.disabled_thumbnails.retain(|t| t != title);
                if disabled {
                    self.config.profile.disabled_thumbnails.push(title.to_string());
                }
                let _ = self.config.save_profile();
                self.sync_thumbnails();
                self.state_dirty = true;
                Ok(json!({ "ok": true }))
            }
            "toggleClientSkip" => {
                let title = payload.get("title").and_then(|v| v.as_str()).ok_or("Missing title")?;
                if !self.skipped_titles.remove(title) {
                    self.skipped_titles.insert(title.to_string());
                }
                self.sync_thumbnails();
                self.state_dirty = true;
                Ok(json!({ "skipped": self.skipped_titles.contains(title) }))
            }
            "toggleClientPriority" => {
                let title = payload.get("title").and_then(|v| v.as_str()).ok_or("Missing title")?;
                let prio = payload.get("priority").and_then(|v| v.as_bool()).unwrap_or(true);
                self.config.profile.priority_clients.retain(|t| t != title);
                if prio {
                    self.config.profile.priority_clients.push(title.to_string());
                }
                let _ = self.config.save_profile();
                self.state_dirty = true;
                Ok(json!({ "ok": true }))
            }
            "setClientHighlight" => {
                let title = payload.get("title").and_then(|v| v.as_str()).ok_or("Missing title")?;
                let color = payload.get("color").and_then(|v| v.as_str()).unwrap_or("").trim();
                if color.is_empty() {
                    self.config.profile.per_client_highlight_colors.remove(title);
                } else {
                    self.config
                        .profile
                        .per_client_highlight_colors
                        .insert(title.to_string(), color.to_string());
                }
                let _ = self.config.save_profile();
                self.sync_thumbnails();
                self.state_dirty = true;
                Ok(json!({ "ok": true }))
            }
            "addPreviewApp" => {
                let proc_name = payload
                    .get("processName")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing processName")?
                    .trim();
                if !proc_name.is_empty()
                    && !self
                        .config
                        .profile
                        .preview_apps
                        .iter()
                        .any(|p| p.eq_ignore_ascii_case(proc_name))
                {
                    self.config.profile.preview_apps.push(proc_name.to_string());
                    let _ = self.config.save_profile();
                }
                self.state_dirty = true;
                Ok(json!({ "previewApps": self.config.profile.preview_apps }))
            }
            "removePreviewApp" => {
                let proc_name = payload
                    .get("processName")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing processName")?
                    .trim();
                self.config
                    .profile
                    .preview_apps
                    .retain(|p| !p.eq_ignore_ascii_case(proc_name));
                let _ = self.config.save_profile();
                self.state_dirty = true;
                Ok(json!({ "previewApps": self.config.profile.preview_apps }))
            }
            "saveClientOrder" => {
                let titles: Vec<String> = serde_json::from_value(payload["titles"].clone()).map_err(|e| e.to_string())?;
                self.drag = None;
                self.push_undo();
                self.config.profile.reorder_clients(&titles);
                self.config.save_profile().map_err(|e| e.to_string())?;
                self.sync_thumbnails();
                self.state_dirty = true;
                Ok(json!({ "ok": true }))
            }
            "saveCycleGroups" => {
                if let Some(groups_val) = payload.get("groups") {
                    let groups: Vec<CycleGroupConfig> =
                        serde_json::from_value(groups_val.clone()).map_err(|e| e.to_string())?;
                    let p = &self.config.profile;
                    if groups.iter().any(|g| p.cycle_groups.iter().any(|old| old.id == g.id && old.clients != g.clients)) {
                        self.push_undo();
                    }
                    let p = &mut self.config.profile;
                    let old = std::mem::replace(&mut p.cycle_groups, groups);
                    p.sync_cycle_order(&old);
                    self.sync_thumbnails();
                }
                if let Some(hk) = payload.get("cycleLoginHotkey").and_then(|v| v.as_str()) {
                    self.config.profile.cycle_login_hotkey = hk.to_string();
                }
                let _ = self.config.save_profile();
                self.hotkeys.configure(&self.config.profile);
                self.state_dirty = true;
                Ok(json!({ "ok": true }))
            }
            "undoLayout" => {
                let available = !self.undo_stack.is_empty();
                self.undo();
                Ok(json!({ "ok": available }))
            }
            "saveRegions" => {
                let regions = payload.get("regions").cloned().map(serde_json::from_value::<Vec<RegionConfig>>)
                    .transpose().map_err(|e| e.to_string())?;
                self.drag = None;
                self.push_undo();
                if let Some(regs) = regions {
                    self.config.profile.regions = regs;
                    self.config.profile.record_dock_order(payload.get("reorderDockId").and_then(Value::as_str));
                }
                if let Some(en) = payload.get("regionsEnabled").and_then(|v| v.as_bool()) {
                    self.config.profile.regions_enabled = en;
                }
                if let Some(dd) = payload.get("regionDragDocking").and_then(|v| v.as_bool()) {
                    self.config.profile.region_drag_docking = dd;
                }
                let _ = self.config.save_profile();
                if self.editing_regions_on_screen {
                    self.set_region_edit_mode(true);
                }
                self.sync_thumbnails();
                self.state_dirty = true;
                Ok(json!({ "ok": true }))
            }
            "setRegionEditMode" => {
                let en = payload.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                self.set_region_edit_mode(en);
                Ok(json!({ "editingRegionsOnScreen": self.editing_regions_on_screen }))
            }
            "combatSimulate" => {
                let en = payload.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                self.config.global.combat.simulating = en;
                self.state_dirty = true;
                Ok(json!({ "simulating": en }))
            }
            "combatReset" => {
                self.combat.reset();
                self.sync_thumbnails();
                self.state_dirty = true;
                Ok(json!({ "ok": true }))
            }
            "openFolder" => {
                let target = payload.get("target").and_then(|v| v.as_str()).unwrap_or("app");
                let path = match target {
                    "profiles" => self.config.profiles_dir(),
                    "logs" => {
                        let d = if !self.config.global.combat.directory.is_empty() {
                            self.config.global.combat.directory.clone()
                        } else {
                            self.config.global.combat.detected_directory.clone()
                        };
                        PathBuf::from(d)
                    }
                    _ => self.config.base_dir.clone(),
                };
                shell_open_folder(&path);
                Ok(json!({ "opened": path.to_string_lossy() }))
            }
            "openExternalUrl" => {
                let url = payload.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
                let allowed = matches!(
                    url,
                    "https://github.com/gcasdfghjkl/EVE-O-Next"
                        | "https://github.com/gcasdfghjkl/EVE-O-Next/releases"
                        | "https://github.com/EveOPlus/eve-o-preview"
                        | "https://github.com/Phrynohyas/eve-o-preview"
                        | "https://bitbucket.org/ulph/eve-o-preview-git"
                        | "https://forums.eveonline.com/t/4202"
                        | "https://www.eveonline.com/legal/eula"
                );
                if !allowed {
                    return Err("URL is not in the trusted allowlist".into());
                }
                shell_open_url(url);
                Ok(json!({ "opened": url }))
            }
            "exitApp" => {
                self.exit_requested = true;
                Ok(json!({ "ok": true }))
            }
            other => Err(format!("Unknown command: {}", other)),
        }
    }
}

fn is_window_maximized(hwnd: HWND) -> bool {
    unsafe {
        let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
        wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(hwnd, &mut wp) != 0 {
            wp.showCmd == SW_SHOWMAXIMIZED as u32
        } else {
            false
        }
    }
}

struct DockDrop {
    id: String,
    name: String,
    clients: Vec<String>,
    slot: usize,
    total: usize,
    rect: (i32, i32, i32, i32),
}

// A missing key is offline/disabled. A present key without a measurement
// still takes a slot, but cannot influence the group's aspect ratio.
fn visible_aspects<'a>(p: &ProfileConfig, clients: &'a [DiscoveredClient]) -> HashMap<&'a str, Option<f64>> {
    clients.iter().filter(|c| !p.disabled_thumbnails.contains(&c.title)).map(|c| {
        let aspect = c.game_size.filter(|s| s.width > 0 && s.height > 0)
            .map(|s| s.width as f64 / s.height as f64);
        (c.title.as_str(), aspect)
    }).collect()
}

// Preview and commit exactly the same permutation. A drop may change the number
// of columns, so use the grid *after* insertion, not the current HWND bounds.
fn dock_drop(
    p: &ProfileConfig, reg: &RegionConfig, clients: &[DiscoveredClient],
    positions: &HashMap<isize, (i32, i32)>, (x, y): (i32, i32), explicit_slot: bool,
) -> Option<DockDrop> {
    let visible = visible_aspects(p, clients);
    let order = p.order_for(reg);
    let rank = |n: &String| order.iter().position(|s| s == n).unwrap_or(usize::MAX);
    let mut moving: Vec<_> = clients.iter().filter(|c| positions.contains_key(&c.hwnd) && visible.contains_key(c.title.as_str())).collect();
    moving.sort_by_key(|c| {
        let (ix, iy) = positions[&c.hwnd];
        (rank(&c.title), iy, ix, &c.title)
    });
    let mut block = Vec::new();
    let mut members = reg.clients.clone();
    for c in moving {
        if block.contains(&c.title) { continue; }
        block.push(c.title.clone());
        if !members.contains(&c.title) {
            let index = members.iter().position(|n| rank(n) > rank(&c.title)).unwrap_or(members.len());
            members.insert(index, c.title.clone());
        }
    }
    let mut active: Vec<_> = members.iter().filter(|n| visible.contains_key(n.as_str())).cloned().collect();
    let total = active.len();
    let first = block.first()?;
    let saved_slot = active.iter().position(|n| n == first)?;
    let aspect = p.thumbnail_width.max(64) as f64 / p.thumbnail_height.max(48) as f64;
    let grid = TileGrid::new(reg, &active, &visible, aspect);
    let moving_aspect = visible[first.as_str()];
    active.retain(|n| !block.contains(n));
    // Plain right-drag returns a detached client to its remembered position.
    // Alt explicitly picks a slot. An unused last-row cell restores the preset.
    let restore = !explicit_slot && block.len() == 1 && order.contains(first);
    let col = ((x - reg.x + 2) / (grid.w + 4)) as usize;
    let row = ((y - reg.y + 2) / (grid.h + 4)) as usize;
    let hit = row * grid.cols + col;
    let slot = if !restore && col < grid.cols && hit < total { hit } else { saved_slot }.min(active.len());
    active.splice(slot..slot, block);
    project_order(&mut members, &active);
    Some(DockDrop { id: reg.id.clone(), name: reg.name.clone(), clients: members,
        slot, total, rect: grid.rect(reg, slot, moving_aspect) })
}

/// Automatically tile multiple assigned clients into an aspect-aware non-overlapping grid inside `reg`.
pub fn compute_region_tile_rect(
    reg: &RegionConfig,
    client_title: &str,
    online_visible_titles: &HashMap<&str, Option<f64>>,
    target_aspect: f64,
) -> (i32, i32, i32, i32) {
    let active_in_reg: Vec<_> = reg
        .clients
        .iter()
        .filter(|t| online_visible_titles.contains_key(t.as_str()))
        .collect();
    if active_in_reg.is_empty() {
        return (reg.x, reg.y, reg.width.max(64), reg.height.max(48));
    }
    let idx = active_in_reg
        .iter()
        .position(|&t| t == client_title)
        .unwrap_or(0);

    let game_aspect = online_visible_titles.get(client_title).copied().flatten();
    TileGrid::new(reg, &active_in_reg, online_visible_titles, target_aspect).rect(reg, idx, game_aspect)
}

struct TileGrid { cols: usize, w: i32, h: i32 }

impl TileGrid {
    fn rect(&self, reg: &RegionConfig, idx: usize, game_aspect: Option<f64>) -> (i32, i32, i32, i32) {
        let x = reg.x + (idx % self.cols) as i32 * (self.w + 4);
        let y = reg.y + (idx / self.cols) as i32 * (self.h + 4);
        if let Some(ratio) = game_aspect.filter(|_| reg.fit_client_aspect) {
            let h = (self.w as f64 / ratio).round() as i32;
            if h <= self.h { return (x, y, self.w, h.max(48)); }
            let w = (self.h as f64 * ratio).round() as i32;
            return (x, y, w.max(64), self.h);
        }
        (x, y, self.w, self.h)
    }

    fn new(reg: &RegionConfig, active: &[impl AsRef<str>], visible: &HashMap<&str, Option<f64>>, fallback: f64) -> Self {
        let count = active.len();
        let rw = reg.width.max(64);
        let rh = reg.height.max(48);
        // At a common width the tallest game sets the row pitch. This is
        // independent of roster order, including while dragging between docks.
        let fitted = if reg.fit_client_aspect {
            active.iter().filter_map(|n| visible[n.as_ref()]).reduce(f64::min)
        } else { None };
        let desired = fitted.unwrap_or_else(|| fallback.clamp(0.5, 4.0));
        let mut best_cols = 1;
        let mut best_score = f64::MAX;
        for cols in 1..=count {
            let rows = count.div_ceil(cols);
            let (cw, ch) = if fitted.is_some() {
                let cw = (rw + 4) / cols as i32 - 4;
                let ch = (rh + 4) / rows as i32 - 4;
                if cw < 64 || ch < 48 { continue; }
                (cw as f64, ch as f64)
            } else {
                let cw = rw as f64 / cols as f64;
                let ch = rh as f64 / rows as f64;
                if cw < 48.0 || ch < 36.0 { continue; }
                (cw, ch)
            };
            let ratio_err = ((cw / ch) / desired).ln().abs();
            let empty_slots = (cols * rows - count) as f64 * if fitted.is_some() { 0.001 } else { 0.08 };
            let score = ratio_err + empty_slots;
            if score < best_score {
                best_score = score;
                best_cols = cols;
            }
        }
        let cols = best_cols;
        let rows = count.div_ceil(cols);
        let w = ((rw - 4 * (cols as i32 - 1)) / cols as i32).max(64);
        let h = ((rh - 4 * (rows as i32 - 1)) / rows as i32).max(48);
        Self { cols, w, h }
    }
}

#[cfg(test)]
mod dock_tests {
    use super::*;

    // Exercise the actual thumbnail windows and profile writer, without showing windows,
    // registering hotkeys, scanning live clients or touching a user's profile.
    fn with_docks(name: &str, test: impl FnOnce(&mut AppManager)) {
        let root = std::env::temp_dir().join(format!("eveo-docks-{name}-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let mut manager = AppManager::with_config(0, ConfigStore::open_in(root.clone()));
        manager.all_thumbnails_hidden = true;
        let p = &mut manager.config.profile;
        p.compatibility_mode = true;
        p.snap_enabled = false;
        p.regions_enabled = true;
        p.region_drag_docking = true;
        p.disabled_thumbnails = vec!["Hidden".into()];
        p.regions = vec![
            RegionConfig {
                id: "one".into(), name: "One".into(), source_cycle_id: None, fit_client_aspect: false, x: 100, y: 200, width: 404, height: 112,
                clients: vec!["A".into(), "Hidden".into(), "B".into(), "Offline".into()],
            },
            RegionConfig {
                id: "two".into(), name: "Two".into(), source_cycle_id: None, fit_client_aspect: false, x: -700, y: -200, width: 500, height: 200,
                clients: vec!["C".into()],
            },
        ];
        for (idx, title) in ["A", "B", "C", "Hidden", "Free", "Free2"].iter().enumerate() {
            manager.clients.push(DiscoveredClient {
                hwnd: idx as isize + 1, title: title.to_string(), pid: 0, process_name: String::new(),
                character_name: String::new(), is_eve: false, is_login: false, account_id: None,
                active: false, minimized: false, window_rect: (0, 0, 0, 0), game_size: None,
            });
        }
        manager.sync_thumbnails();
        test(&mut manager);
        drop(manager);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn pos(manager: &AppManager, hwnd: HWND) -> (i32, i32) {
        let thumb = &manager.thumbnails[&hwnd];
        (thumb.x, thumb.y)
    }

    #[test]
    fn game_fit_uses_only_this_dock_and_previews_the_incoming_game() {
        with_docks("game-fit", |m| {
            for (c, (width, height)) in m.clients.iter_mut().zip([
                (2560, 1440), (3440, 1440), (800, 800), (800, 900), (1600, 1200),
            ]) {
                c.is_eve = true;
                c.game_size = Some(SizeI32 { width, height });
            }
            let p = &mut m.config.profile;
            p.thumbnail_width = 192;
            p.thumbnail_height = 250;
            let reg = &mut p.regions[0];
            reg.fit_client_aspect = true;
            (reg.width, reg.height) = (388, 108);
            let order = reg.clients.clone();
            m.sync_thumbnails();
            let rect = |m: &AppManager, hwnd| {
                let t = &m.thumbnails[&hwnd];
                (t.x, t.y, t.width, t.height)
            };
            assert_eq!(rect(m, 1), (100, 200, 192, 108));
            assert_eq!(rect(m, 2), (296, 200, 192, 80));
            assert_eq!(rect(m, 3), (-700, -200, 500, 200)); // untouched custom group
            assert_eq!(m.config.profile.regions[0].clients, order);
            m.config.profile.regions[0].height = 292;
            m.on_drag_start(5, pos(m, 5), true);
            m.on_drag_move(110, 360);
            let target = m.drag.as_ref().unwrap().target.as_ref().unwrap();
            assert_eq!((target.slot, target.rect), (2, (100, 348, 192, 144)));
            let hint = target.rect;
            m.on_drag_end();
            assert_eq!(rect(m, 5), hint);
            assert_eq!(rect(m, 2), (296, 200, 192, 80));
            assert!(m.config.load_profile(&m.config.profile.name).regions[0].fit_client_aspect);
            m.undo();
            assert_eq!(m.config.profile.regions[0].clients, order);
        });
    }

    #[test]
    fn framed_source_measures_client_area_and_tracks_resizes() {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            AdjustWindowRect, CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW,
        };
        with_docks("framed-size", |m| unsafe {
            let mut c = m.clients[0].clone();
            c.is_eve = true;
            let style = WS_OVERLAPPEDWINDOW;
            c.hwnd = CreateWindowExW(0, crate::win32_util::to_wide("STATIC").as_ptr(), std::ptr::null(),
                style, 0, 0, 800, 600, 0, 0, 0, std::ptr::null());
            assert_ne!(c.hwnd, 0);
            for (width, height) in [(1280, 720), (1280, 800)] {
                let mut rc = RECT { left: 0, top: 0, right: width, bottom: height };
                assert_ne!(AdjustWindowRect(&mut rc, style, 0), 0);
                assert_ne!(SetWindowPos(c.hwnd, 0, 0, 0, rc.right-rc.left, rc.bottom-rc.top, SWP_NOZORDER | SWP_NOACTIVATE), 0);
                c.refresh_game_size(&[]);
                assert_eq!(c.game_size, Some(SizeI32 { width, height }));
            }
            DestroyWindow(c.hwnd);
        });
    }

    #[test]
    fn minimized_game_retains_only_its_own_last_size() {
        with_docks("minimized", |m| {
            let mut c = m.clients[0].clone();
            c.is_eve = true;
            c.game_size = Some(SizeI32 { width: 1920, height: 1200 });
            let previous = [c.clone()];
            c.game_size = None;
            c.minimized = true;
            c.refresh_game_size(&previous);
            assert_eq!(c.game_size, previous[0].game_size);
            c.pid += 1;
            c.refresh_game_size(&previous);
            assert_eq!(c.game_size, None);
        });
    }

    #[test]
    fn seven_clients_migrate_detach_restore_insert_and_reload() {
        with_docks("seven", |m| {
            let mut extra = m.clients[0].clone();
            extra.hwnd = 7;
            extra.title = "Last".into();
            m.clients.push(extra);
            let p = &mut m.config.profile;
            p.thumbnail_width = 192;
            p.thumbnail_height = 108;
            p.disabled_thumbnails.clear();
            let order = ["C", "Free", "A", "Last", "Free2", "Hidden", "B"];
            p.cycle_groups = serde_json::from_value(json!([{"id":"alpha","name":"Fleet","clients":order}])).unwrap();
            p.regions.truncate(1);
            let r = &mut p.regions[0];
            (r.x, r.y, r.width, r.height) = (884, 33, 584, 332);
            r.fit_client_aspect = true;
            for c in &mut m.clients {
                c.is_eve = true;
                c.game_size = Some(SizeI32 { width: 2560, height: 1440 });
            }
            r.clients = m.clients.iter().map(|c| c.title.clone()).collect();
            p.dock_order.clear();
            m.config.save_profile().unwrap();
            m.config.profile = m.config.load_profile(&m.config.profile.name);
            m.clients.reverse();
            m.sync_thumbnails();
            assert_eq!(m.config.profile.regions[0].clients, order);
            assert_eq!(pos(m, 1), (1276, 33));
            m.on_drag_start(1, pos(m, 1), true);
            m.on_drag_move(-500, -500);
            m.on_drag_end();
            assert_eq!(m.config.profile.regions[0].clients.len(), 6);
            assert_eq!(m.config.profile.dock_order, order);
            // A return near slot 1 must not shove the client to the start or end.
            m.on_drag_start(1, pos(m, 1), false);
            m.on_drag_move(900, 50);
            let target = m.drag.as_ref().unwrap().target.as_ref().unwrap();
            assert_eq!((target.slot, target.total, target.rect), (2, 7, (1276, 33, 192, 108)));
            m.on_drag_end();
            assert_eq!(m.config.profile.regions[0].clients, order);
            m.on_drag_start(1, pos(m, 1), true);
            m.on_drag_move(1450, 350); // unused cell
            assert_eq!(m.drag.as_ref().unwrap().target.as_ref().unwrap().slot, 2);
            m.on_drag_move(1100, 150);
            let target = m.drag.as_ref().unwrap().target.as_ref().unwrap();
            assert_eq!(target.slot, 4);
            let expected = target.clients.clone();
            let rect = target.rect;
            assert_eq!(expected, ["C", "Free", "Last", "Free2", "A", "Hidden", "B"]);
            m.sync_thumbnails();
            m.on_drag_end();
            assert_eq!(pos(m, 1), (rect.0, rect.1));
            let saved = m.config.load_profile(&m.config.profile.name);
            assert_eq!(saved.regions[0].clients, expected);
            assert_eq!(saved.cycle_groups[0].clients, expected);
            assert_eq!(saved.dock_order, expected);
            m.undo();
            assert_eq!(m.config.profile.cycle_groups[0].clients, order);
            assert_eq!(m.config.profile.regions[0].clients, order);
            assert_eq!(pos(m, 1), (1276, 33));
        });
    }

    #[test]
    fn roster_cycle_and_dock_reorder_keep_hidden_and_offline_slots() {
        with_docks("sync", |m| {
            let send = |m: &mut AppManager, titles| {
                m.handle_command("saveCycleGroups", &json!({"groups":[
                    {"id":"a","name":"First","clients":titles},
                    {"id":"b","name":"Second","clients":["A","B"]}
                ]})).unwrap();
            };
            send(m, ["B", "Hidden", "A", "Offline"]);
            assert_eq!(pos(m, 2), (100, 200));
            m.handle_command("saveClientOrder", &json!({"titles":["A","B"]})).unwrap();
            assert_eq!(pos(m, 1), (100, 200));
            m.on_drag_start(2, pos(m, 2), true);
            m.on_drag_move(115, 260);
            m.on_drag_end();
            let saved = m.config.load_profile(&m.config.profile.name);
            assert_eq!(saved.regions[0].clients, ["B", "Hidden", "A", "Offline"]);
            assert_eq!(saved.cycle_groups[0].clients, saved.regions[0].clients);
            assert_eq!(saved.cycle_groups[1].clients, ["A", "B"]);
            m.undo();
            assert_eq!(pos(m, 1), (100, 200));
            m.undo();
            assert_eq!(pos(m, 2), (100, 200));
        });
    }

    #[test]
    fn drag_second_member_over_another_dock_keeps_layout_and_persists_one_undo() {
        with_docks("group", |m| {
            let original = m.config.profile.regions[0].clone();
            assert_eq!(pos(m, 2), (304, 200));
            m.selected_hwnds.extend([2, 5]);
            let free = pos(m, 5);
            m.on_drag_start(2, (350, 220), false);
            m.on_drag_move(-450, -180);
            m.sync_thumbnails(); // timer refresh during the drag
            assert_eq!(pos(m, 1), (-700, -200));
            assert_eq!(pos(m, 2), (-496, -200));
            assert_eq!(pos(m, 5), free);
            assert!(m.drag.as_ref().unwrap().target.is_none());
            m.on_drag_end();
            assert_eq!(pos(m, 2), (-496, -200));
            let saved = m.config.load_profile(&m.config.profile.name);
            assert_eq!((saved.regions[0].x, saved.regions[0].y), (-700, -200));
            assert_eq!(saved.regions[0].clients, original.clients);
            assert_eq!(saved.regions[1].clients, ["C"]);
            assert!(saved.flat_layout.is_empty());
            assert!(m.build_snapshot().can_undo_layout);
            assert_eq!(m.handle_command("undoLayout", &json!({})).unwrap()["ok"], true);
            assert_eq!(pos(m, 1), (100, 200));
            assert_eq!(pos(m, 2), (304, 200));
            assert!(!m.build_snapshot().can_undo_layout);
        });
    }

    #[test]
    fn alt_moves_one_member_and_group_drag_does_not_require_drag_docking() {
        with_docks("single", |m| {
            m.selected_hwnds.extend([1, 2]);
            m.on_drag_start(1, (100, 200), true);
            m.on_drag_move(-650, -180);
            m.on_drag_end();
            assert_eq!(m.config.profile.regions[1].clients, ["A", "C"]);
            assert_eq!(m.config.profile.regions[0].clients, ["Hidden", "B", "Offline"]);
            m.on_context_cmd(1, CMD_UNDO);
            m.config.profile.region_drag_docking = false;
            m.on_drag_start(1, (100, 200), false);
            m.on_drag_move(250, 290);
            m.on_drag_end();
            assert_eq!(pos(m, 2), (454, 290));
            m.on_drag_start(1, (250, 290), true);
            m.on_drag_move(-80, 70);
            m.on_drag_end();
            assert_eq!(pos(m, 1), (-80, 70));
            assert_eq!(pos(m, 2), (250, 290));
        });
    }

    #[test]
    fn save_regions_undo_and_free_multiselect_do_not_break_docked_groups() {
        with_docks("ui", |m| {
            m.handle_command("saveRegions", &json!({
                "regions": [], "regionsEnabled": false, "regionDragDocking": false
            })).unwrap();
            assert!(m.config.profile.regions.is_empty());
            m.undo();
            assert!(m.config.profile.regions_enabled && m.config.profile.region_drag_docking);
            assert_eq!(pos(m, 1), (100, 200));
            let old = pos(m, 6);
            m.selected_hwnds.extend([1, 5, 6]);
            let start = pos(m, 5);
            m.on_drag_start(5, start, false);
            m.on_drag_move(start.0 + 150, start.1 + 230);
            m.on_drag_end();
            assert_eq!(pos(m, 6), (old.0 + 150, old.1 + 230));
            assert_eq!(pos(m, 1), (100, 200));
        });
    }
}
