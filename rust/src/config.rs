use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::win32_util::{atomic_write_string, detect_eve_logs_dir, exe_dir, normalize_hex_color};

mod dock_order;
pub(crate) use dock_order::project_order;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSettings {
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_profile_name")]
    pub active_profile: String,
    #[serde(default = "default_profiles")]
    pub profiles: Vec<String>,
    #[serde(default = "default_menu_theme")]
    pub menu_theme: String,
    #[serde(default = "default_menu_order")]
    pub menu_order: Vec<String>,
    #[serde(default)]
    pub combat: CombatConfig,
}

fn default_language() -> String { "zh-CN".into() }
fn default_theme() -> String { "tactical".into() }
fn default_profile_name() -> String { "Default".into() }
fn default_profiles() -> Vec<String> { vec!["Default".into()] }
fn default_menu_theme() -> String { "obsidian".into() }
fn default_menu_order() -> Vec<String> {
    vec![
        "minimize", "minimizeAll", "---", "skipCycle", "---",
        "move", "resizeAll", "resizeMenu", "undock", "undo",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            language: default_language(),
            theme: default_theme(),
            active_profile: default_profile_name(),
            profiles: default_profiles(),
            menu_theme: default_menu_theme(),
            menu_order: default_menu_order(),
            combat: CombatConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct HudTextStyle {
    pub font_name: String,
    pub font_size: u32,
    pub bold: bool,
    pub outline_color: String,
    pub outline_width: u32,
    pub offset_x: i32,
    pub offset_y: i32,
}

impl Default for HudTextStyle {
    fn default() -> Self {
        Self {
            font_name: default_overlay_font(), font_size: 13, bold: true,
            outline_color: "#04060A".into(), outline_width: 1,
            offset_x: default_title_offset_x(), offset_y: default_title_offset_y(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombatConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub directory: String,
    #[serde(default = "detect_eve_logs_dir")]
    pub detected_directory: String,
    #[serde(default = "default_window_seconds")]
    pub window_seconds: u32,
    #[serde(default = "default_true")]
    pub flash_incoming_damage: bool,
    #[serde(default = "default_flash_target")]
    pub flash_target: String,
    #[serde(default = "default_flash_animation")]
    pub flash_animation: String,
    #[serde(default = "default_flash_opacity")]
    pub flash_opacity_percent: u32,
    #[serde(default)]
    pub flash_player_only: bool,
    #[serde(default = "default_flash_color")]
    pub flash_color: String,
    #[serde(default = "default_flash_seconds")]
    pub flash_seconds: u32,
    #[serde(default = "default_flash_interval")]
    pub flash_interval_ms: u32,
    #[serde(default = "default_true")]
    pub show_incoming: bool,
    #[serde(default = "default_true")]
    pub show_outgoing: bool,
    #[serde(default = "default_true")]
    pub show_repairs: bool,
    #[serde(default = "default_true")]
    pub show_solar_system: bool,
    #[serde(default = "default_true")]
    pub show_combat_text: bool,
    /// Shared by all three text layers, even with log tracking disabled.
    #[serde(default = "default_true")]
    pub sharp_text: bool,
    #[serde(default = "default_true")]
    pub show_damage_events: bool,
    #[serde(default = "default_incoming_color")]
    pub incoming_color: String,
    #[serde(default = "default_outgoing_color")]
    pub outgoing_color: String,
    #[serde(default = "default_repair_color")]
    pub repair_color: String,
    #[serde(default = "default_system_color")]
    pub system_color: String,
    #[serde(default = "default_overlay_pos")]
    pub overlay_position: String,
    #[serde(default = "default_overlay_pos")]
    pub system_position: String,
    // Preserve the original flat combat keys for existing profiles and patches.
    #[serde(flatten)]
    pub text: HudTextStyle,
    #[serde(default)]
    pub system_text: HudTextStyle,
    #[serde(default)]
    pub simulating: bool,
}

fn default_true() -> bool { true }
fn default_window_seconds() -> u32 { 10 }
fn default_flash_target() -> String { "title".into() }
fn default_flash_animation() -> String { "fade".into() }
fn default_flash_opacity() -> u32 { 25 }
fn default_flash_color() -> String { "#FF5B5B".into() }
fn default_flash_seconds() -> u32 { 2 }
fn default_flash_interval() -> u32 { 450 }
fn default_incoming_color() -> String { "#FF7A70".into() }
fn default_outgoing_color() -> String { "#63E6BE".into() }
fn default_repair_color() -> String { "#63B3FF".into() }
fn default_system_color() -> String { "#C084FC".into() }
fn default_overlay_pos() -> String { "bottom-left".into() }
pub const DEFAULT_OVERLAY_FONT: &str = "Segoe UI";
fn default_overlay_font() -> String { DEFAULT_OVERLAY_FONT.into() }

impl Default for CombatConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            directory: String::new(),
            detected_directory: detect_eve_logs_dir(),
            window_seconds: 10,
            flash_incoming_damage: true,
            flash_target: default_flash_target(),
            flash_animation: default_flash_animation(),
            flash_opacity_percent: 25,
            flash_player_only: false,
            flash_color: default_flash_color(),
            flash_seconds: 2,
            flash_interval_ms: 450,
            show_incoming: true,
            show_outgoing: true,
            show_repairs: true,
            show_solar_system: true,
            show_combat_text: true,
            sharp_text: true,
            show_damage_events: true,
            incoming_color: default_incoming_color(),
            outgoing_color: default_outgoing_color(),
            repair_color: default_repair_color(),
            system_color: default_system_color(),
            overlay_position: default_overlay_pos(),
            system_position: default_overlay_pos(),
            text: HudTextStyle::default(),
            system_text: HudTextStyle::default(),
            simulating: false,
        }
    }
}

#[cfg(test)]
mod text_tests {
    use super::*;

    #[test]
    fn legacy_hud_is_copied_once_not_linked() {
        let mut g = ConfigStore::read_global(r#"{"combat":{"overlayPosition":"center","systemPosition":"",
            "fontName":"Tahoma","fontSize":18,"outlineWidth":0}}"#).unwrap();
        assert_eq!(g.combat.system_text, g.combat.text);
        assert_eq!(g.combat.system_position, "center");
        assert!(g.combat.show_combat_text);
        assert!(g.combat.sharp_text);
        g.combat.sharp_text = false;
        g.combat.text = HudTextStyle::default();
        g.combat.overlay_position = "top-left".into();
        let c = ConfigStore::read_global(&serde_json::to_string(&g).unwrap()).unwrap().combat;
        assert_eq!(c.system_text.font_name, "Tahoma");
        assert_eq!(c.system_text.font_size, 18);
        assert_eq!(c.system_text.outline_width, 0);
        assert_eq!(c.system_position, "center");
        assert!(!c.sharp_text);
        assert_eq!(c.text, HudTextStyle::default());
        let pinned = ConfigStore::read_global(r#"{"combat":{"systemPosition":"top-right"}}"#).unwrap();
        assert_eq!(pinned.combat.system_position, "top-right");
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PointI32 {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SizeI32 {
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClientLayoutRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    #[serde(default)]
    pub is_maximized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FpsConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_fps_focused")]
    pub focused: i32,
    #[serde(default = "default_fps_predicted")]
    pub predicted: i32,
    #[serde(default = "default_fps_background")]
    pub background: i32,
}

fn default_fps_focused() -> i32 { 120 }
fn default_fps_predicted() -> i32 { 45 }
fn default_fps_background() -> i32 { 25 }

impl Default for FpsConfig {
    fn default() -> Self {
        Self { enabled: true, focused: 120, predicted: 45, background: 25 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioConfig {
    #[serde(default)]
    pub mute_jump_gate_tunnel: bool,
    #[serde(default)]
    pub mute_location_banner: bool,
    #[serde(default)]
    pub custom_muted_event_ids: Vec<u32>,
    #[serde(default)]
    pub mute_background_clients: bool,
    #[serde(default)]
    pub background_volume_percent: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleGroupConfig {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub include_login_clients: bool,
    #[serde(default)]
    pub forward_hotkeys: Vec<String>,
    #[serde(default)]
    pub backward_hotkeys: Vec<String>,
    #[serde(default)]
    pub clients: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionConfig {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_cycle_id: Option<String>,
    #[serde(default)]
    pub fit_client_aspect: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    #[serde(default)]
    pub clients: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileConfig {
    #[serde(default = "default_profile_name")]
    pub name: String,
    #[serde(default = "default_accent_color")]
    pub accent_color: String,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_refresh_ms")]
    pub thumbnail_refresh_ms: u32,
    #[serde(default)]
    pub compatibility_mode: bool,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    #[serde(default)]
    pub hide_active_client: bool,
    #[serde(default)]
    pub minimize_inactive_clients: bool,
    #[serde(default = "default_true")]
    pub always_on_top: bool,
    #[serde(default)]
    pub hide_on_lost_focus: bool,
    #[serde(default = "default_hide_delay")]
    pub hide_delay_sec: u32,
    #[serde(default)]
    pub per_client_layout: bool,
    #[serde(default = "default_true")]
    pub track_client_window_positions: bool,
    #[serde(default = "default_thumb_w")]
    pub thumbnail_width: i32,
    #[serde(default = "default_thumb_h")]
    pub thumbnail_height: i32,
    #[serde(default = "default_min_w")]
    pub min_width: i32,
    #[serde(default = "default_min_h")]
    pub min_height: i32,
    #[serde(default = "default_max_w")]
    pub max_width: i32,
    #[serde(default = "default_max_h")]
    pub max_height: i32,
    #[serde(default)]
    pub maintain_aspect_ratio: bool,
    #[serde(default = "default_true")]
    pub snap_enabled: bool,
    #[serde(default)]
    pub hover_zoom_enabled: bool,
    #[serde(default = "default_zoom_factor")]
    pub hover_zoom_factor: f64,
    #[serde(default = "default_zoom_anchor")]
    pub hover_zoom_anchor: String,
    #[serde(default = "default_true")]
    pub show_titles: bool,
    #[serde(default)]
    pub show_frames: bool,
    #[serde(default = "default_true")]
    pub highlight_active: bool,
    #[serde(default = "default_accent_color")]
    pub highlight_color: String,
    #[serde(default = "default_highlight_thickness")]
    pub highlight_thickness: i32,
    #[serde(default = "default_overlay_font")]
    pub title_font_name: String,
    #[serde(default = "default_title_font_size")]
    pub title_font_size: f64,
    #[serde(default = "default_true")]
    pub title_bold: bool,
    #[serde(default = "default_title_color")]
    pub title_color: String,
    #[serde(default = "default_title_outline_color")]
    pub title_outline_color: String,
    #[serde(default = "default_title_outline_width")]
    pub title_outline_width: f64,
    #[serde(default = "default_title_offset_x")]
    pub title_offset_x: i32,
    #[serde(default = "default_title_offset_y")]
    pub title_offset_y: i32,
    #[serde(default = "default_title_position")]
    pub title_position: String,
    #[serde(default = "default_skip_style")]
    pub skip_indicator_style: String,
    #[serde(default = "default_flash_color")]
    pub skip_indicator_color: String,
    #[serde(default)]
    pub use_windows_hotkeys: bool,
    #[serde(default)]
    pub hotkeys_on_release: bool,
    #[serde(default)]
    pub cycle_login_hotkey: String,
    #[serde(default = "default_login_xy")]
    pub login_thumbnail_x: i32,
    #[serde(default = "default_login_xy")]
    pub login_thumbnail_y: i32,
    #[serde(default)]
    pub auto_cpu_affinity: bool,
    #[serde(default)]
    pub fps: FpsConfig,
    #[serde(default)]
    pub audio: AudioConfig,
    #[serde(default)]
    pub cycle_groups: Vec<CycleGroupConfig>,
    #[serde(default = "default_true")]
    pub regions_enabled: bool,
    #[serde(default = "default_true")]
    pub region_drag_docking: bool,
    #[serde(default)]
    pub regions: Vec<RegionConfig>,
    #[serde(default)]
    pub dock_order: Vec<String>,
    #[serde(default)]
    pub preview_apps: Vec<String>,
    #[serde(default)]
    pub disabled_thumbnails: Vec<String>,
    #[serde(default)]
    pub priority_clients: Vec<String>,
    #[serde(default)]
    pub per_client_highlight_colors: BTreeMap<String, String>,
    #[serde(default)]
    pub flat_layout: BTreeMap<String, PointI32>,
    #[serde(default)]
    pub per_client_sizes: BTreeMap<String, SizeI32>,
    /// Extra persisted fields (used internally & for legacy fidelity, not breaking CONTRACT)
    #[serde(default)]
    pub per_client_layouts: BTreeMap<String, BTreeMap<String, PointI32>>,
    #[serde(default)]
    pub client_layout: BTreeMap<String, ClientLayoutRect>,
}

fn default_accent_color() -> String { "#38BDF8".into() }
fn default_refresh_ms() -> u32 { 500 }
fn default_opacity() -> f64 { 0.85 }
fn default_hide_delay() -> u32 { 2 }
fn default_thumb_w() -> i32 { 256 }
fn default_thumb_h() -> i32 { 144 }
fn default_min_w() -> i32 { 160 }
fn default_min_h() -> i32 { 90 }
fn default_max_w() -> i32 { 960 }
fn default_max_h() -> i32 { 540 }
fn default_zoom_factor() -> f64 { 2.0 }
fn default_zoom_anchor() -> String { "center".into() }
fn default_highlight_thickness() -> i32 { 3 }
fn default_title_font_size() -> f64 { 13.0 }
fn default_title_color() -> String { "#E2F1FF".into() }
fn default_title_outline_color() -> String { "#05070B".into() }
fn default_title_outline_width() -> f64 { 1.0 }
fn default_title_offset_x() -> i32 { 8 }
fn default_title_offset_y() -> i32 { 6 }
fn default_title_position() -> String { "top-left".into() }
fn default_skip_style() -> String { "slash".into() }
fn default_login_xy() -> i32 { 100 }

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            name: default_profile_name(),
            accent_color: default_accent_color(),
            minimize_to_tray: true,
            thumbnail_refresh_ms: 500,
            compatibility_mode: false,
            opacity: 0.85,
            hide_active_client: false,
            minimize_inactive_clients: false,
            always_on_top: true,
            hide_on_lost_focus: false,
            hide_delay_sec: 2,
            per_client_layout: false,
            track_client_window_positions: true,
            thumbnail_width: 256,
            thumbnail_height: 144,
            min_width: 160,
            min_height: 90,
            max_width: 960,
            max_height: 540,
            maintain_aspect_ratio: false,
            snap_enabled: true,
            hover_zoom_enabled: false,
            hover_zoom_factor: 2.0,
            hover_zoom_anchor: default_zoom_anchor(),
            show_titles: true,
            show_frames: false,
            highlight_active: true,
            highlight_color: default_accent_color(),
            highlight_thickness: 3,
            title_font_name: default_overlay_font(),
            title_font_size: 13.0,
            title_bold: true,
            title_color: default_title_color(),
            title_outline_color: default_title_outline_color(),
            title_outline_width: default_title_outline_width(),
            title_offset_x: 8,
            title_offset_y: 6,
            title_position: default_title_position(),
            skip_indicator_style: default_skip_style(),
            skip_indicator_color: default_flash_color(),
            use_windows_hotkeys: false,
            hotkeys_on_release: false,
            cycle_login_hotkey: String::new(),
            login_thumbnail_x: 100,
            login_thumbnail_y: 100,
            auto_cpu_affinity: false,
            fps: FpsConfig::default(),
            audio: AudioConfig::default(),
            cycle_groups: Vec::new(),
            regions_enabled: true,
            region_drag_docking: true,
            regions: Vec::new(),
            dock_order: Vec::new(),
            preview_apps: Vec::new(),
            disabled_thumbnails: Vec::new(),
            priority_clients: Vec::new(),
            per_client_highlight_colors: BTreeMap::new(),
            flat_layout: BTreeMap::new(),
            per_client_sizes: BTreeMap::new(),
            per_client_layouts: BTreeMap::new(),
            client_layout: BTreeMap::new(),
        }
    }
}

/// Manages portable-first storage in `<base_dir>/global.json` and `<base_dir>/Profiles/<name>/profile.json`.
pub struct ConfigStore {
    pub base_dir: PathBuf,
    pub global: GlobalSettings,
    pub profile: ProfileConfig,
}

impl ConfigStore {
    pub fn open_default() -> Self {
        let preferred = exe_dir();
        let probe = preferred.join("Profiles");
        if std::fs::create_dir_all(&probe).is_ok() {
            Self::open_in(preferred)
        } else {
            Self::open_in(crate::win32_util::documents_dir().join("EVE-O Next"))
        }
    }

    pub fn open_in(base_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(base_dir.join("Profiles"));
        let mut store = Self {
            base_dir,
            global: GlobalSettings::default(),
            profile: ProfileConfig::default(),
        };
        store.load_all();
        store
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.base_dir.join("Profiles")
    }

    fn global_path(&self) -> PathBuf {
        self.base_dir.join("eve-o-next.global.json")
    }

    fn profile_path(&self, name: &str) -> PathBuf {
        let safe = sanitize_profile_name(name);
        self.profiles_dir().join(&safe).join("profile.json")
    }

    fn read_global(text: &str) -> serde_json::Result<GlobalSettings> {
        let raw: Value = serde_json::from_str(text)?;
        let shared_style = raw["combat"].get("systemText").is_none();
        let shared_anchor = raw["combat"]["systemPosition"].as_str().unwrap_or("").trim().is_empty();
        let mut g: GlobalSettings = serde_json::from_value(raw)?;
        // Snapshot the pre-1.0.10 shared values once, before any UI patch can change them.
        if shared_style { g.combat.system_text = g.combat.text.clone(); }
        if shared_anchor { g.combat.system_position = g.combat.overlay_position.clone(); }
        Ok(g)
    }

    pub fn load_all(&mut self) {
        if let Ok(text) = std::fs::read_to_string(self.global_path()) {
            if let Ok(mut g) = Self::read_global(&text) {
                g.combat.detected_directory = detect_eve_logs_dir();
                g.combat.simulating = false;
                self.global = g;
            }
        }
        self.refresh_profile_list();
        if !self.global.profiles.contains(&self.global.active_profile) {
            self.global.active_profile = self
                .global
                .profiles
                .first()
                .cloned()
                .unwrap_or_else(|| "Default".into());
        }
        let active = self.global.active_profile.clone();
        self.profile = self.load_profile(&active);
        let _ = self.save_global();
        let _ = self.save_profile();
    }

    pub fn refresh_profile_list(&mut self) {
        let mut names = Vec::new();
        if let Ok(rd) = std::fs::read_dir(self.profiles_dir()) {
            for entry in rd.flatten() {
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    if let Some(name) = entry.file_name().to_str() {
                        if !name.is_empty() {
                            names.push(name.to_string());
                        }
                    }
                }
            }
        }
        if names.is_empty() {
            names.push("Default".into());
        }
        names.sort();
        self.global.profiles = names;
    }

    pub fn load_profile(&self, name: &str) -> ProfileConfig {
        let path = self.profile_path(name);
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(mut p) = serde_json::from_str::<ProfileConfig>(&text) {
                p.name = name.to_string();
                p.initialize_dock_order();
                return p;
            }
        }
        let mut p = ProfileConfig::default();
        p.name = name.to_string();
        p
    }

    pub fn save_global(&self) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(&self.global)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        atomic_write_string(&self.global_path(), &json)
    }

    pub fn save_profile(&self) -> std::io::Result<()> {
        let path = self.profile_path(&self.profile.name);
        let json = serde_json::to_string_pretty(&self.profile)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        atomic_write_string(&path, &json)
    }

    pub fn save_profile_named(&self, prof: &ProfileConfig) -> std::io::Result<()> {
        let path = self.profile_path(&prof.name);
        let json = serde_json::to_string_pretty(prof)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        atomic_write_string(&path, &json)
    }

    pub fn switch_profile(&mut self, name: &str) -> Result<(), String> {
        let safe = sanitize_profile_name(name);
        if safe.is_empty() {
            return Err("Invalid profile name".into());
        }
        let _ = self.save_profile();
        self.global.active_profile = safe.clone();
        if !self.global.profiles.contains(&safe) {
            self.global.profiles.push(safe.clone());
            self.global.profiles.sort();
        }
        self.profile = self.load_profile(&safe);
        let _ = self.save_global();
        let _ = self.save_profile();
        Ok(())
    }

    pub fn create_profile(&mut self, name: &str, clone_from: Option<&str>) -> Result<(), String> {
        let safe = sanitize_profile_name(name);
        if safe.is_empty() {
            return Err("Profile name cannot be empty".into());
        }
        let mut new_prof = if let Some(src) = clone_from {
            if !src.trim().is_empty() {
                self.load_profile(src)
            } else {
                ProfileConfig::default()
            }
        } else {
            ProfileConfig::default()
        };
        new_prof.name = safe.clone();
        self.save_profile_named(&new_prof).map_err(|e| e.to_string())?;
        self.global.active_profile = safe.clone();
        self.profile = new_prof;
        self.refresh_profile_list();
        let _ = self.save_global();
        Ok(())
    }

    pub fn rename_profile(&mut self, old_name: &str, new_name: &str) -> Result<(), String> {
        let old_safe = sanitize_profile_name(old_name);
        let new_safe = sanitize_profile_name(new_name);
        if old_safe.is_empty() || new_safe.is_empty() {
            return Err("Invalid profile name".into());
        }
        if old_safe == new_safe {
            return Ok(());
        }
        let old_dir = self.profiles_dir().join(&old_safe);
        let new_dir = self.profiles_dir().join(&new_safe);
        if new_dir.exists() {
            return Err(format!("Profile '{}' already exists", new_safe));
        }
        if old_dir.exists() {
            std::fs::rename(&old_dir, &new_dir).map_err(|e| e.to_string())?;
        }
        let mut prof = self.load_profile(&new_safe);
        prof.name = new_safe.clone();
        self.save_profile_named(&prof).map_err(|e| e.to_string())?;
        if self.global.active_profile == old_safe {
            self.global.active_profile = new_safe.clone();
            self.profile = prof;
        }
        self.refresh_profile_list();
        let _ = self.save_global();
        Ok(())
    }

    pub fn delete_profile(&mut self, name: &str) -> Result<(), String> {
        let safe = sanitize_profile_name(name);
        if safe.is_empty() {
            return Err("Invalid profile name".into());
        }
        if self.global.profiles.len() <= 1 {
            return Err("Cannot delete the last profile".into());
        }
        let profiles_root = self.profiles_dir();
        let dir = profiles_root.join(&safe);
        if dir.parent() != Some(profiles_root.as_path()) {
            return Err("Invalid profile directory path".into());
        }
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        self.refresh_profile_list();
        if self.global.active_profile == safe {
            let next = self.global.profiles.first().cloned().unwrap_or_else(|| "Default".into());
            self.global.active_profile = next.clone();
            self.profile = self.load_profile(&next);
        }
        let _ = self.save_global();
        Ok(())
    }

    /// Deep-merge a JSON patch object into `self.global` and save.
    pub fn patch_global(&mut self, patch: &Value) -> Result<(), String> {
        let mut current = serde_json::to_value(&self.global).map_err(|e| e.to_string())?;
        merge_json(&mut current, patch);
        let mut updated: GlobalSettings = serde_json::from_value(current).map_err(|e| e.to_string())?;
        updated.combat.detected_directory = detect_eve_logs_dir();
        updated.profiles = self.global.profiles.clone();
        self.global = updated;
        self.save_global().map_err(|e| e.to_string())
    }

    /// Deep-merge a JSON patch object into `self.profile` and save.
    pub fn patch_profile(&mut self, patch: &Value) -> Result<(), String> {
        let name = self.profile.name.clone();
        let mut current = serde_json::to_value(&self.profile).map_err(|e| e.to_string())?;
        merge_json(&mut current, patch);
        let mut updated: ProfileConfig = serde_json::from_value(current).map_err(|e| e.to_string())?;
        updated.name = name;
        updated.thumbnail_width = updated.thumbnail_width.clamp(64, 1920);
        updated.thumbnail_height = updated.thumbnail_height.clamp(48, 1080);
        updated.opacity = updated.opacity.clamp(0.1, 1.0);
        updated.thumbnail_refresh_ms = updated.thumbnail_refresh_ms.clamp(50, 5000);
        if patch.get("cycleGroups").is_some() {
            updated.sync_cycle_order(&self.profile.cycle_groups);
        }
        self.profile = updated;
        self.save_profile().map_err(|e| e.to_string())
    }

    /// Import legacy EVE-O Preview installation (`Profiles\*\EVE-O Preview.json` + `EVE-O Preview.settings.json`).
    pub fn import_legacy_profiles(&mut self, folder: &Path) -> Result<LegacyImportSummary, String> {
        if !folder.exists() {
            return Err(format!("Folder does not exist: {}", folder.display()));
        }
        let mut summary = LegacyImportSummary::default();

        // 1. Import global EVE-O Preview.settings.json if present
        let settings_path = folder.join("EVE-O Preview.settings.json");
        if settings_path.exists() {
            if let Ok(text) = std::fs::read_to_string(&settings_path) {
                let clean = text.trim_start_matches('\u{feff}');
                if let Ok(val) = serde_json::from_str::<Value>(clean) {
                    apply_legacy_global_settings(&mut self.global, &val);
                    summary.imported_global_settings = true;
                }
            }
        }

        // 2. Scan Profiles\*\EVE-O Preview.json
        let legacy_profiles_dir = folder.join("Profiles");
        let mut imported_names = Vec::new();
        if legacy_profiles_dir.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&legacy_profiles_dir) {
                for entry in rd.flatten() {
                    if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                        continue;
                    }
                    let prof_name = entry.file_name().to_string_lossy().to_string();
                    let json_path = entry.path().join("EVE-O Preview.json");
                    if json_path.exists() {
                        if let Ok(prof) = parse_legacy_profile_file(&prof_name, &json_path) {
                            self.save_profile_named(&prof).map_err(|e| e.to_string())?;
                            imported_names.push(prof.name.clone());
                        }
                    }
                }
            }
        }

        // 3. Also check root-level EVE-O Preview.json (older flat installs)
        let root_json = folder.join("EVE-O Preview.json");
        if imported_names.is_empty() && root_json.exists() {
            if let Ok(prof) = parse_legacy_profile_file("Default", &root_json) {
                self.save_profile_named(&prof).map_err(|e| e.to_string())?;
                imported_names.push(prof.name.clone());
            }
        }

        imported_names.sort();
        summary.imported_profiles = imported_names.clone();
        self.refresh_profile_list();

        // Switch to first non-Default imported profile if available, or reload active
        if let Some(first) = imported_names.iter().find(|n| n.as_str() != "Default").or_else(|| imported_names.first()) {
            self.global.active_profile = first.clone();
        }
        let active = self.global.active_profile.clone();
        self.profile = self.load_profile(&active);
        let _ = self.save_global();
        let _ = self.save_profile();
        Ok(summary)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyImportSummary {
    pub imported_profiles: Vec<String>,
    pub imported_global_settings: bool,
}

pub fn sanitize_profile_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let trimmed = cleaned
        .trim()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.chars().all(|c| c == '.') {
        return String::new();
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    if matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return String::new();
    }
    trimmed.to_string()
}

pub fn merge_json(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(t_map), Value::Object(p_map)) => {
            for (k, v) in p_map {
                if let Some(existing) = t_map.get_mut(k) {
                    if existing.is_object() && v.is_object() {
                        merge_json(existing, v);
                    } else {
                        *existing = v.clone();
                    }
                } else {
                    t_map.insert(k.clone(), v.clone());
                }
            }
        }
        (t, p) => *t = p.clone(),
    }
}

pub fn parse_point_str(s: &str) -> Option<PointI32> {
    let parts: Vec<&str> = s.split(',').map(|p| p.trim()).collect();
    if parts.len() == 2 {
        let x = parts[0].parse::<i32>().ok()?;
        let y = parts[1].parse::<i32>().ok()?;
        return Some(PointI32 { x, y });
    }
    None
}

pub fn parse_size_str(s: &str) -> Option<SizeI32> {
    let parts: Vec<&str> = s.split(',').map(|p| p.trim()).collect();
    if parts.len() == 2 {
        let w = parts[0].parse::<i32>().ok()?;
        let h = parts[1].parse::<i32>().ok()?;
        return Some(SizeI32 { width: w, height: h });
    }
    None
}

fn map_zoom_anchor(idx: i64) -> String {
    match idx {
        0 => "top-left",
        1 => "top-center",
        2 => "top-right",
        3 => "middle-left",
        4 => "center",
        5 => "middle-right",
        6 => "bottom-left",
        7 => "bottom-center",
        8 => "bottom-right",
        _ => "center",
    }
    .to_string()
}

fn map_skip_style(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    if lower.contains("slash") || lower.contains("circle") {
        "slash".into()
    } else if lower.contains("cross") || lower == "x" {
        "cross".into()
    } else if lower.contains("badge") || lower.contains("pill") {
        "badge".into()
    } else if lower.contains("dim") || lower.contains("dark") {
        "dim".into()
    } else if lower.contains("none") {
        "none".into()
    } else {
        "slash".into()
    }
}

pub fn parse_legacy_profile_file(name: &str, path: &Path) -> Result<ProfileConfig, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let clean = text.trim_start_matches('\u{feff}');
    let v: Value = serde_json::from_str(clean).map_err(|e| e.to_string())?;
    Ok(parse_legacy_profile_value(name, &v))
}

pub fn parse_legacy_profile_value(name: &str, v: &Value) -> ProfileConfig {
    let mut p = ProfileConfig::default();
    p.name = sanitize_profile_name(name);

    if let Some(s) = v.get("UiAccentColor").and_then(|x| x.as_str()) {
        if !s.trim().is_empty() {
            p.accent_color = normalize_hex_color(s, "#38BDF8");
        }
    }
    if let Some(b) = v.get("UseWindowsHotkeys").and_then(|x| x.as_bool()) { p.use_windows_hotkeys = b; }
    if let Some(b) = v.get("GlobalHotkeysOnRelease").and_then(|x| x.as_bool()) { p.hotkeys_on_release = b; }
    if let Some(b) = v.get("MinimizeToTray").and_then(|x| x.as_bool()) { p.minimize_to_tray = b; }
    if let Some(n) = v.get("ThumbnailRefreshPeriod").and_then(|x| x.as_u64()) { p.thumbnail_refresh_ms = n as u32; }
    if let Some(b) = v.get("CompatibilityMode").and_then(|x| x.as_bool()) { p.compatibility_mode = b; }
    if let Some(f) = v.get("ThumbnailsOpacity").and_then(|x| x.as_f64()) { p.opacity = f.clamp(0.1, 1.0); }
    if let Some(b) = v.get("EnableClientLayoutTracking").and_then(|x| x.as_bool()) { p.track_client_window_positions = b; }
    if let Some(b) = v.get("HideActiveClientThumbnail").and_then(|x| x.as_bool()) { p.hide_active_client = b; }
    if let Some(b) = v.get("MinimizeInactiveClients").and_then(|x| x.as_bool()) { p.minimize_inactive_clients = b; }
    if let Some(b) = v.get("ShowThumbnailsAlwaysOnTop").and_then(|x| x.as_bool()) { p.always_on_top = b; }
    if let Some(b) = v.get("EnablePerClientThumbnailLayouts").and_then(|x| x.as_bool()) { p.per_client_layout = b; }
    if let Some(b) = v.get("HideThumbnailsOnLostFocus").and_then(|x| x.as_bool()) { p.hide_on_lost_focus = b; }
    if let Some(n) = v.get("HideThumbnailsDelay").and_then(|x| x.as_u64()) { p.hide_delay_sec = n as u32; }
    if let Some(b) = v.get("EnableThumbnailRegions").and_then(|x| x.as_bool()) { p.regions_enabled = b; }
    if let Some(b) = v.get("EnableRegionDragDocking").and_then(|x| x.as_bool()) { p.region_drag_docking = b; }
    if let Some(b) = v.get("MaintainThumbnailAspectRatio").and_then(|x| x.as_bool()) { p.maintain_aspect_ratio = b; }
    if let Some(b) = v.get("EnableThumbnailSnap").and_then(|x| x.as_bool()) { p.snap_enabled = b; }
    if let Some(b) = v.get("EnableThumbnailZoom").and_then(|x| x.as_bool()) { p.hover_zoom_enabled = b; }
    if let Some(f) = v.get("ThumbnailZoomFactor").and_then(|x| x.as_f64()) { p.hover_zoom_factor = f; }
    if let Some(n) = v.get("ThumbnailZoomAnchor").and_then(|x| x.as_i64()) { p.hover_zoom_anchor = map_zoom_anchor(n); }
    if let Some(b) = v.get("ShowThumbnailOverlays").and_then(|x| x.as_bool()) { p.show_titles = b; }
    if let Some(b) = v.get("ShowThumbnailFrames").and_then(|x| x.as_bool()) { p.show_frames = b; }
    if let Some(b) = v.get("EnableActiveClientHighlight").and_then(|x| x.as_bool()) { p.highlight_active = b; }
    if let Some(s) = v.get("ActiveClientHighlightColor").and_then(|x| x.as_str()) {
        p.highlight_color = normalize_hex_color(s, "#38BDF8");
    }
    if let Some(n) = v.get("ActiveClientHighlightThickness").and_then(|x| x.as_i64()) { p.highlight_thickness = n as i32; }
    if let Some(s) = v.get("CycleLoginClientsHotkey").and_then(|x| x.as_str()) { p.cycle_login_hotkey = s.to_string(); }
    if let Some(b) = v.get("EnableAutomaticCpuAffinity").and_then(|x| x.as_bool()) { p.auto_cpu_affinity = b; }
    if let Some(s) = v.get("CycleSkipIndicatorStyle").and_then(|x| x.as_str()) { p.skip_indicator_style = map_skip_style(s); }
    if let Some(s) = v.get("CycleSkipIndicatorColor").and_then(|x| x.as_str()) {
        p.skip_indicator_color = normalize_hex_color(s, "#FF5B5B");
    }

    if let Some(s) = v.get("ThumbnailSize").and_then(|x| x.as_str()).and_then(parse_size_str) {
        p.thumbnail_width = s.width;
        p.thumbnail_height = s.height;
    }
    if let Some(s) = v.get("ThumbnailMinimumSize").and_then(|x| x.as_str()).and_then(parse_size_str) {
        p.min_width = s.width;
        p.min_height = s.height;
    }
    if let Some(s) = v.get("ThumbnailMaximumSize").and_then(|x| x.as_str()).and_then(parse_size_str) {
        p.max_width = s.width;
        p.max_height = s.height;
    }
    if let Some(pt) = v.get("LoginThumbnailLocation").and_then(|x| x.as_str()).and_then(parse_point_str) {
        p.login_thumbnail_x = pt.x;
        p.login_thumbnail_y = pt.y;
    }

    // TitleFontSettings
    if let Some(tf) = v.get("TitleFontSettings").and_then(|x| x.as_object()) {
        if let Some(s) = tf.get("Name").and_then(|x| x.as_str()) { p.title_font_name = s.to_string(); }
        if let Some(st) = tf.get("Style").and_then(|x| x.as_i64()) { p.title_bold = (st & 1) != 0; }
        if let Some(sz) = tf.get("Size").and_then(|x| x.as_f64()) { p.title_font_size = sz; }
        if let Some(fc) = tf.get("ForeColor").and_then(|x| x.as_str()) {
            p.title_color = normalize_hex_color(fc, "#E2F1FF");
        }
        if let Some(oc) = tf.get("OutlineColor").and_then(|x| x.as_str()) {
            p.title_outline_color = normalize_hex_color(oc, "#05070B");
        }
        if let Some(ow) = tf.get("OutlineWidth").and_then(|x| x.as_f64()) { p.title_outline_width = ow; }
        if let Some(ox) = tf.get("PositionOffsetFromLeft").and_then(|x| x.as_i64()) { p.title_offset_x = ox as i32; }
        if let Some(oy) = tf.get("PositionOffsetFromTop").and_then(|x| x.as_i64()) { p.title_offset_y = oy as i32; }
    }

    // FpsLimiterSettings
    if let Some(fps) = v.get("FpsLimiterSettings").and_then(|x| x.as_object()) {
        if let Some(b) = fps.get("IsEnabled").and_then(|x| x.as_bool()) { p.fps.enabled = b; }
        if let Some(n) = fps.get("FpsFocused").and_then(|x| x.as_i64()) { p.fps.focused = n as i32; }
        if let Some(n) = fps.get("FpsPredictingFocus").and_then(|x| x.as_i64()) { p.fps.predicted = n as i32; }
        if let Some(n) = fps.get("FpsBackground").and_then(|x| x.as_i64()) { p.fps.background = n as i32; }
    }

    // AudioMuteSettings
    if let Some(aud) = v.get("AudioMuteSettings").and_then(|x| x.as_object()) {
        if let Some(b) = aud.get("MuteJumpGateTunnel").and_then(|x| x.as_bool()) { p.audio.mute_jump_gate_tunnel = b; }
        if let Some(b) = aud.get("MuteLocationBanner").and_then(|x| x.as_bool()) { p.audio.mute_location_banner = b; }
        if let Some(arr) = aud.get("CustomMutedEventIds").and_then(|x| x.as_array()) {
            p.audio.custom_muted_event_ids = arr.iter().filter_map(|e| e.as_u64().map(|n| n as u32)).collect();
        }
    }

    // CycleGroups
    if let Some(arr) = v.get("CycleGroups").and_then(|x| x.as_array()) {
        for (idx, g) in arr.iter().enumerate() {
            let name = g
                .get("Description")
                .or_else(|| g.get("Name"))
                .and_then(|x| x.as_str())
                .unwrap_or("Group")
                .to_string();
            let include_login = g.get("IncludeLoginClients").and_then(|x| x.as_bool()).unwrap_or(true);
            let fwd = g
                .get("ForwardHotkeys")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let bwd = g
                .get("BackwardHotkeys")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let mut ordered: Vec<(i32, String)> = Vec::new();
            if let Some(map) = g.get("ClientsOrder").and_then(|x| x.as_object()) {
                for (k, val) in map {
                    if let Some(client) = val.as_str() {
                        let order = k.parse::<i32>().unwrap_or(999);
                        ordered.push((order, client.to_string()));
                    }
                }
            }
            ordered.sort_by_key(|(o, _)| *o);
            let clients = ordered.into_iter().map(|(_, c)| c).collect();
            p.cycle_groups.push(CycleGroupConfig {
                id: format!("grp-{}", idx + 1),
                name,
                include_login_clients: include_login,
                forward_hotkeys: fwd,
                backward_hotkeys: bwd,
                clients,
            });
        }
    }

    // PerClientActiveClientHighlightColor
    if let Some(map) = v.get("PerClientActiveClientHighlightColor").and_then(|x| x.as_object()) {
        for (k, val) in map {
            if let Some(s) = val.as_str() {
                p.per_client_highlight_colors.insert(k.clone(), normalize_hex_color(s, "#38BDF8"));
            }
        }
    }

    // FlatLayout
    if let Some(map) = v.get("FlatLayout").and_then(|x| x.as_object()) {
        for (k, val) in map {
            if let Some(pt) = val.as_str().and_then(parse_point_str) {
                p.flat_layout.insert(k.clone(), pt);
            }
        }
    }

    // PerClientLayout
    if let Some(map) = v.get("PerClientLayout").and_then(|x| x.as_object()) {
        for (owner, inner) in map {
            if let Some(inner_map) = inner.as_object() {
                let mut m = BTreeMap::new();
                for (k, val) in inner_map {
                    if let Some(pt) = val.as_str().and_then(parse_point_str) {
                        m.insert(k.clone(), pt);
                    }
                }
                if !m.is_empty() {
                    p.per_client_layouts.insert(owner.clone(), m);
                }
            }
        }
    }

    // PerClientThumbnailSizes
    if let Some(map) = v.get("PerClientThumbnailSizes").and_then(|x| x.as_object()) {
        for (k, val) in map {
            if let Some(sz) = val.as_str().and_then(parse_size_str) {
                p.per_client_sizes.insert(k.clone(), sz);
            }
        }
    }

    // ClientLayout
    if let Some(map) = v.get("ClientLayout").and_then(|x| x.as_object()) {
        for (k, val) in map {
            if let Some(obj) = val.as_object() {
                let rect = ClientLayoutRect {
                    x: obj.get("X").and_then(|n| n.as_i64()).unwrap_or(0) as i32,
                    y: obj.get("Y").and_then(|n| n.as_i64()).unwrap_or(0) as i32,
                    width: obj.get("Width").and_then(|n| n.as_i64()).unwrap_or(1920) as i32,
                    height: obj.get("Height").and_then(|n| n.as_i64()).unwrap_or(1080) as i32,
                    is_maximized: obj.get("IsMaximized").and_then(|b| b.as_bool()).unwrap_or(false),
                };
                p.client_layout.insert(k.clone(), rect);
            }
        }
    }

    // ThumbnailRegions & ClientRegionAssignments
    if let Some(arr) = v.get("ThumbnailRegions").and_then(|x| x.as_array()) {
        for (idx, r) in arr.iter().enumerate() {
            let id = r
                .get("Id")
                .or_else(|| r.get("id"))
                .and_then(|x| x.as_str())
                .map(String::from)
                .unwrap_or_else(|| format!("reg-{}", idx + 1));
            let name = r
                .get("Name")
                .or_else(|| r.get("name"))
                .and_then(|x| x.as_str())
                .unwrap_or("Region")
                .to_string();
            let loc = r.get("Location").and_then(|x| x.as_str()).and_then(parse_point_str);
            let sz = r.get("Size").and_then(|x| x.as_str()).and_then(parse_size_str);
            let x = loc.map(|l| l.x).or_else(|| r.get("X").and_then(|n| n.as_i64()).map(|n| n as i32)).unwrap_or(100);
            let y = loc.map(|l| l.y).or_else(|| r.get("Y").and_then(|n| n.as_i64()).map(|n| n as i32)).unwrap_or(100);
            let width = sz.map(|s| s.width).or_else(|| r.get("Width").and_then(|n| n.as_i64()).map(|n| n as i32)).unwrap_or(p.thumbnail_width);
            let height = sz.map(|s| s.height).or_else(|| r.get("Height").and_then(|n| n.as_i64()).map(|n| n as i32)).unwrap_or(p.thumbnail_height);
            p.regions.push(RegionConfig { id, name, source_cycle_id: None, fit_client_aspect: false, x, y, width, height, clients: Vec::new() });
        }
    }
    if let Some(map) = v.get("ClientRegionAssignments").and_then(|x| x.as_object()) {
        for (client, reg_id_val) in map {
            if let Some(reg_id) = reg_id_val.as_str() {
                if let Some(reg) = p.regions.iter_mut().find(|r| r.id == reg_id || r.name == reg_id) {
                    if !reg.clients.contains(client) {
                        reg.clients.push(client.clone());
                    }
                }
            }
        }
    }

    // PreviewApplications
    if let Some(arr) = v.get("PreviewApplications").and_then(|x| x.as_array()) {
        p.preview_apps = arr.iter().filter_map(|x| x.as_str().map(String::from)).collect();
    }

    // DisableThumbnail
    if let Some(map) = v.get("DisableThumbnail").and_then(|x| x.as_object()) {
        for (k, val) in map {
            if val.as_bool() == Some(true) {
                p.disabled_thumbnails.push(k.clone());
            }
        }
    }

    // PriorityClients
    if let Some(arr) = v.get("PriorityClients").and_then(|x| x.as_array()) {
        p.priority_clients = arr.iter().filter_map(|x| x.as_str().map(String::from)).collect();
    }

    p
}

fn apply_legacy_global_settings(global: &mut GlobalSettings, v: &Value) {
    if let Some(t) = v.get("Theme").and_then(|x| x.as_str()) {
        global.theme = match t.to_ascii_lowercase().as_str() {
            "obsidian" | "dark" => "obsidian".into(),
            "light" => "light".into(),
            "aurora" => "aurora".into(),
            _ => "tactical".into(),
        };
    }
    if let Some(cl) = v.get("CombatLogs").and_then(|x| x.as_object()) {
        if let Some(b) = cl.get("Enabled").and_then(|x| x.as_bool()) { global.combat.enabled = b; }
        if let Some(s) = cl.get("Directory").and_then(|x| x.as_str()) { global.combat.directory = s.to_string(); }
        if let Some(n) = cl.get("WindowSeconds").and_then(|x| x.as_u64()) { global.combat.window_seconds = n.clamp(3, 120) as u32; }
        if let Some(b) = cl.get("FlashIncomingDamage").and_then(|x| x.as_bool()) { global.combat.flash_incoming_damage = b; }
        if let Some(n) = cl.get("FlashTarget").and_then(|x| x.as_i64()) {
            global.combat.flash_target = match n { 1 => "thumbnail", 2 => "both", _ => "title" }.into();
        }
        if let Some(n) = cl.get("FlashAnimation").and_then(|x| x.as_i64()) {
            global.combat.flash_animation = match n { 1 => "blink", _ => "fade" }.into();
        }
        if let Some(n) = cl.get("FlashOpacityPercent").and_then(|x| x.as_u64()) { global.combat.flash_opacity_percent = n as u32; }
        if let Some(b) = cl.get("FlashPlayerOnly").and_then(|x| x.as_bool()) { global.combat.flash_player_only = b; }
        if let Some(s) = cl.get("FlashColor").and_then(|x| x.as_str()) { global.combat.flash_color = normalize_hex_color(s, "#FF5B5B"); }
        if let Some(n) = cl.get("FlashSeconds").and_then(|x| x.as_u64()) { global.combat.flash_seconds = n as u32; }
        if let Some(n) = cl.get("FlashIntervalMilliseconds").and_then(|x| x.as_u64()) { global.combat.flash_interval_ms = n as u32; }

        if let Some(ov) = cl.get("DefaultOverlay").and_then(|x| x.as_object()) {
            if let Some(b) = ov.get("Incoming").and_then(|x| x.as_bool()) { global.combat.show_incoming = b; }
            if let Some(b) = ov.get("Outgoing").and_then(|x| x.as_bool()) { global.combat.show_outgoing = b; }
            if let Some(b) = ov.get("Repairs").and_then(|x| x.as_bool()) { global.combat.show_repairs = b; }
            if let Some(b) = ov.get("SolarSystem").and_then(|x| x.as_bool()) { global.combat.show_solar_system = b; }
            if let Some(b) = ov.get("DamageEvents").and_then(|x| x.as_bool()) { global.combat.show_damage_events = b; }
            if let Some(n) = ov.get("FontSize").and_then(|x| x.as_u64()) {
                global.combat.text.font_size = n.clamp(8, 42) as u32;
                global.combat.system_text.font_size = global.combat.text.font_size;
            }
            if let Some(s) = ov.get("SystemColor").and_then(|x| x.as_str()) {
                global.combat.system_color = normalize_hex_color(s, "#C084FC");
            }
            if let Some(ca) = ov.get("CustomAppearance").and_then(|x| x.as_object()) {
                if let Some(s) = ca.get("IncomingColor").and_then(|x| x.as_str()) {
                    global.combat.incoming_color = normalize_hex_color(s, "#FF7A70");
                }
                if let Some(s) = ca.get("OutgoingColor").and_then(|x| x.as_str()) {
                    global.combat.outgoing_color = normalize_hex_color(s, "#63E6BE");
                }
                if let Some(rep) = ca.get("Repairs").and_then(|x| x.get("ShieldRepair")).and_then(|x| x.get("Color")).and_then(|x| x.as_str()) {
                    global.combat.repair_color = normalize_hex_color(rep, "#63B3FF");
                }
            }
        }
    }
}
