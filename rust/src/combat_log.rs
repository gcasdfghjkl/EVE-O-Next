use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::CombatConfig;

const MAX_EVENTS_PER_CHAR: usize = 500;
const MAX_GLOBAL_EVENTS: usize = 200;
const TAIL_CHUNK_BYTES: u64 = 256 * 1024;

// Fixed-width EVE UTC timestamps sort chronologically, including across midnight.
// At the same second a Local channel confirmation wins over a jump notification.
type SystemOrder = ([u8; 19], bool);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombatEventDto {
    pub time: String,
    #[serde(skip)]
    system_order: Option<SystemOrder>,
    pub character: String,
    pub direction: String, // "in" | "out"
    pub kind: String,      // "damage" | "repair" | "system" | "bounty" | "mining" | "ewar"
    pub amount: f64,
    pub counterparty: String,
    pub weapon: String,
    pub damage_type: String, // "EM" | "Thermal" | "Kinetic" | "Explosive" | "Mixed" | "Unknown"
    pub text: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct TimedEvent {
    at: Instant,
    direction_in: bool,
    kind: EventKind,
    amount: f64,
    is_player: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Damage,
    Repair,
    System,
    Bounty,
    Mining,
    Ewar,
}

impl EventKind {
    #[allow(dead_code)]
    pub fn as_str(&self) -> &'static str {
        match self {
            EventKind::Damage => "damage",
            EventKind::Repair => "repair",
            EventKind::System => "system",
            EventKind::Bounty => "bounty",
            EventKind::Mining => "mining",
            EventKind::Ewar => "ewar",
        }
    }
}

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct CharacterCombatSummary {
    pub solar_system: String,
    pub incoming_dps: f64,
    pub outgoing_dps: f64,
    pub incoming_rep: f64,
    pub outgoing_rep: f64,
    pub max_incoming_alpha: f64,
    pub max_outgoing_alpha: f64,
    pub flashing: bool,
    pub flash_intensity: f32, // 0.0..=1.0 for fade/blink overlay
    pub latest_event_line: String,
}

struct CharacterBucket {
    solar_system: String,
    system_order: Option<SystemOrder>,
    events: VecDeque<TimedEvent>,
    last_incoming_hit: Option<Instant>,
    last_damage_note: Option<(Instant, String)>,
}

impl Default for CharacterBucket {
    fn default() -> Self {
        Self {
            solar_system: String::new(),
            system_order: None,
            events: VecDeque::with_capacity(64),
            last_incoming_hit: None,
            last_damage_note: None,
        }
    }
}

impl CharacterBucket {
    fn observe_system(&mut self, event: &CombatEventDto, dirty: &mut bool) -> bool {
        if event.counterparty.is_empty() || event.system_order < self.system_order {
            return false;
        }
        *dirty |= self.solar_system != event.counterparty || self.system_order.is_some() != event.system_order.is_some();
        self.solar_system.clone_from(&event.counterparty);
        self.system_order = event.system_order;
        true
    }
}

struct TailedFile {
    file: File,
    offset: u64,
    character: String,
    is_utf16le: bool,
    partial_line: String,
    last_seen_mtime: std::time::SystemTime,
}

/// Zero-SQLite, pure in-memory EVE combat & chat log tailer + parser + simulator.
pub struct CombatEngine {
    log_root: PathBuf,
    locations_dirty: bool,
    buckets: HashMap<String, CharacterBucket>,
    global_events: VecDeque<CombatEventDto>,
    gamelog_tails: HashMap<PathBuf, TailedFile>,
    chatlog_tails: HashMap<PathBuf, TailedFile>,
    last_tail_poll: Instant,
    last_dir_scan: Instant,
    last_sim_tick: Instant,
    sim_seq: u64,
}

impl CombatEngine {
    pub fn new() -> Self {
        let past = Instant::now() - Duration::from_secs(30);
        Self {
            log_root: PathBuf::new(),
            locations_dirty: false,
            buckets: HashMap::new(),
            global_events: VecDeque::with_capacity(MAX_GLOBAL_EVENTS),
            gamelog_tails: HashMap::new(),
            chatlog_tails: HashMap::new(),
            last_tail_poll: past,
            last_dir_scan: past,
            last_sim_tick: Instant::now(),
            sim_seq: 0,
        }
    }

    pub fn reset(&mut self) {
        self.locations_dirty |= self.buckets.values().any(|b| !b.solar_system.is_empty());
        self.buckets.clear();
        self.global_events.clear();
        self.gamelog_tails.clear();
        self.chatlog_tails.clear();
        self.last_dir_scan = Instant::now() - Duration::from_secs(30);
    }

    pub fn recent_events(&self) -> Vec<CombatEventDto> {
        self.global_events.iter().cloned().collect()
    }

    /// Poll open active log handles every 500ms (<0.05ms via `GetFileInformationByHandle`),
    /// while scanning directories for newly created log files only once every 4 seconds.
    /// Returns true when the client list needs a location refresh.
    pub fn tick(&mut self, cfg: &CombatConfig, active_characters: &[String]) -> bool {
        if !cfg.enabled && !cfg.simulating {
            return std::mem::take(&mut self.locations_dirty);
        }
        let now = Instant::now();

        if cfg.enabled {
            let root = if cfg.directory.trim().is_empty() {
                cfg.detected_directory.trim()
            } else {
                cfg.directory.trim()
            };
            if self.log_root != Path::new(root) {
                self.reset();
                self.log_root = root.into();
                self.last_tail_poll = now - Duration::from_millis(500);
            }
        }

        if cfg.simulating && now.duration_since(self.last_sim_tick) >= Duration::from_millis(650) {
            self.last_sim_tick = now;
            self.generate_simulated_event(active_characters, cfg);
        }

        if cfg.enabled && now.duration_since(self.last_tail_poll) >= Duration::from_millis(500) {
            self.last_tail_poll = now;
            let root = self.log_root.clone();
            if root.is_dir() {
                if now.duration_since(self.last_dir_scan) >= Duration::from_secs(4) {
                    self.last_dir_scan = now;
                    self.discover_directory(&root);
                }
                self.poll_open_tails(false, cfg);
                self.poll_open_tails(true, cfg);
            }
        }
        std::mem::take(&mut self.locations_dirty)
    }

    /// Compute rolling window DPS, repair/s, solar system, and flash intensity for a character.
    pub fn summary_for(&self, character: &str, cfg: &CombatConfig) -> CharacterCombatSummary {
        let Some(bucket) = self.buckets.get(character) else {
            return CharacterCombatSummary::default();
        };
        let now = Instant::now();
        let win_secs = cfg.window_seconds.max(1) as f64;
        let cutoff = Duration::from_secs(cfg.window_seconds.max(1) as u64);

        let mut in_dmg = 0.0;
        let mut out_dmg = 0.0;
        let mut in_rep = 0.0;
        let mut out_rep = 0.0;
        let mut max_in = 0.0f64;
        let mut max_out = 0.0f64;

        for ev in bucket.events.iter().rev() {
            if now.duration_since(ev.at) > cutoff {
                break;
            }
            match ev.kind {
                EventKind::Damage => {
                    if ev.direction_in {
                        in_dmg += ev.amount;
                        if ev.amount > max_in { max_in = ev.amount; }
                    } else {
                        out_dmg += ev.amount;
                        if ev.amount > max_out { max_out = ev.amount; }
                    }
                }
                EventKind::Repair => {
                    if ev.direction_in {
                        in_rep += ev.amount;
                    } else {
                        out_rep += ev.amount;
                    }
                }
                _ => {}
            }
        }

        let mut flashing = false;
        let mut flash_intensity = 0.0f32;
        if cfg.flash_incoming_damage {
            if let Some(hit_at) = bucket.last_incoming_hit {
                let elapsed = now.duration_since(hit_at).as_secs_f64();
                let dur = cfg.flash_seconds.max(1) as f64;
                if elapsed < dur {
                    flashing = true;
                    if cfg.flash_animation == "blink" {
                        let interval = (cfg.flash_interval_ms.max(80) as f64) / 1000.0;
                        let phase = ((elapsed / interval) as u64) % 2;
                        flash_intensity = if phase == 0 { 1.0 } else { 0.0 };
                    } else {
                        // Smooth linear fade
                        flash_intensity = (1.0 - (elapsed / dur)) as f32;
                    }
                }
            }
        }

        let latest_event_line = bucket
            .last_damage_note
            .as_ref()
            .and_then(|(at, text)| {
                if now.duration_since(*at) <= cutoff {
                    Some(text.clone())
                } else {
                    None
                }
            })
            .unwrap_or_default();

        CharacterCombatSummary {
            solar_system: if cfg.simulating || bucket.system_order.is_some() {
                bucket.solar_system.clone()
            } else {
                String::new()
            },
            incoming_dps: ((in_dmg / win_secs) * 10.0).round() / 10.0,
            outgoing_dps: ((out_dmg / win_secs) * 10.0).round() / 10.0,
            incoming_rep: ((in_rep / win_secs) * 10.0).round() / 10.0,
            outgoing_rep: ((out_rep / win_secs) * 10.0).round() / 10.0,
            max_incoming_alpha: max_in,
            max_outgoing_alpha: max_out,
            flashing,
            flash_intensity,
            latest_event_line,
        }
    }

    /// Record a parsed event into per-character ring buffer (`<= 500`) and global feed (`<= 200`).
    pub fn record_event(&mut self, ev: CombatEventDto, is_player: bool, cfg: &CombatConfig) {
        let kind = match ev.kind.as_str() {
            "damage" => EventKind::Damage,
            "repair" => EventKind::Repair,
            "system" => EventKind::System,
            "bounty" => EventKind::Bounty,
            "mining" => EventKind::Mining,
            "ewar" => EventKind::Ewar,
            _ => EventKind::Damage,
        };
        let direction_in = ev.direction == "in";
        let now = Instant::now();

        let bucket = self.buckets.entry(ev.character.clone()).or_default();
        if kind == EventKind::System && !bucket.observe_system(&ev, &mut self.locations_dirty) {
            return;
        }
        if kind == EventKind::Damage && ev.amount > 0.0 {
            if direction_in && (!cfg.flash_player_only || is_player) {
                bucket.last_incoming_hit = Some(now);
            }
            let sign = if direction_in { "-" } else { "+" };
            let target_short: String = if !ev.counterparty.is_empty() {
                ev.counterparty.chars().take(14).collect()
            } else {
                ev.weapon.chars().take(14).collect()
            };
            bucket.last_damage_note = Some((
                now,
                format!("{}{:.0} {}", sign, ev.amount, target_short),
            ));
        }

        if bucket.events.len() >= MAX_EVENTS_PER_CHAR {
            bucket.events.pop_front();
        }
        bucket.events.push_back(TimedEvent {
            at: now,
            direction_in,
            kind,
            amount: ev.amount,
            is_player,
        });

        if self.global_events.len() >= MAX_GLOBAL_EVENTS {
            self.global_events.pop_front();
        }
        self.global_events.push_back(ev);
    }

    fn discover_directory(&mut self, root: &Path) {
        // The override may point directly at one of the two log directories.
        if let Some(folder) = root.file_name().and_then(|s| s.to_str()) {
            if folder.eq_ignore_ascii_case("Gamelogs") || folder.eq_ignore_ascii_case("Chatlogs") {
                return self.discover_folder(root, folder.eq_ignore_ascii_case("Chatlogs"));
            }
        }
        let gamelogs = root.join("Gamelogs");
        if gamelogs.is_dir() {
            self.discover_folder(&gamelogs, false);
        }
        let chatlogs = root.join("Chatlogs");
        if chatlogs.is_dir() {
            self.discover_folder(&chatlogs, true);
        }
    }

    fn discover_folder(&mut self, dir: &Path, is_chatlog: bool) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let now_sys = std::time::SystemTime::now();
        let fresh_cutoff = Duration::from_secs(36 * 3600);
        let map = if is_chatlog {
            &mut self.chatlog_tails
        } else {
            &mut self.gamelog_tails
        };
        let mut fresh: Vec<(std::time::SystemTime, std::fs::DirEntry)> = Vec::with_capacity(32);

        for entry in rd.flatten() {
            let os_name = entry.file_name();
            let Some(fname) = os_name.to_str() else { continue };
            if !fname.ends_with(".txt") {
                continue;
            }
            if is_chatlog && !fname.starts_with("Local_") && !fname.starts_with("本地_") {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if let Ok(mtime) = meta.modified() {
                    let is_fresh = now_sys
                        .duration_since(mtime)
                        .map(|age| age <= fresh_cutoff)
                        .unwrap_or(true);
                    if is_fresh {
                        fresh.push((mtime, entry));
                    }
                }
            }
        }

        // Do not seed from arbitrarily old sessions if logging is disabled.
        const MAX_TAILS: usize = 64;
        fresh.sort_by(|a, b| b.0.cmp(&a.0));
        fresh.truncate(MAX_TAILS);

        for (mtime, entry) in fresh {
            let path = entry.path();
            if let Some(existing) = map.get_mut(&path) {
                existing.last_seen_mtime = mtime;
                continue;
            }
            let Ok(mut file) = File::open(&path) else { continue };
            let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
            if let Some((character, is_utf16le, start_offset)) = inspect_log_header(&mut file, file_len) {
                let mut offset = start_offset;
                let mut partial_line = String::new();
                if file_len > start_offset {
                    if let Ok((chunk, consumed)) = read_tail_chunk(&mut file, start_offset, file_len, is_utf16le) {
                        offset = start_offset + consumed as u64;
                        let (complete, pending) = chunk.rsplit_once('\n').unwrap_or(("", &chunk));
                        partial_line.push_str(pending);
                        // Seed location only; historical damage must not trigger a fresh alarm.
                        let latest = complete.lines()
                            .filter(|s| s.contains("Channel") || s.contains("频道") || s.contains("Jumping")
                                || s.contains("Undocking") || s.contains('跳') || s.contains("离站"))
                            .filter_map(|line| parse_eve_log_line(line, &character).map(|p| p.0))
                            .filter(|ev| ev.kind == "system")
                            .max_by_key(|ev| ev.system_order);
                        if let Some(ev) = latest {
                            self.buckets.entry(character.clone()).or_default()
                                .observe_system(&ev, &mut self.locations_dirty);
                        }
                    }
                }
                map.insert(
                    path,
                    TailedFile {
                        file,
                        offset,
                        character,
                        is_utf16le,
                        partial_line,
                        last_seen_mtime: mtime,
                    },
                );
            }
        }

        if map.len() > MAX_TAILS {
            let mut keys_by_age: Vec<(std::time::SystemTime, PathBuf)> =
                map.iter().map(|(k, v)| (v.last_seen_mtime, k.clone())).collect();
            keys_by_age.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, stale_key) in keys_by_age.into_iter().skip(MAX_TAILS) {
                map.remove(&stale_key);
            }
        }
    }

    fn poll_open_tails(&mut self, is_chatlog: bool, cfg: &CombatConfig) {
        let mut parsed_events: Vec<(CombatEventDto, bool)> = Vec::new();
        {
            let map = if is_chatlog {
                &mut self.chatlog_tails
            } else {
                &mut self.gamelog_tails
            };
            for tail in map.values_mut() {
                let Ok(meta) = tail.file.metadata() else { continue };
                let file_len = meta.len();
                if file_len < tail.offset {
                    let Some((character, utf16, offset)) = inspect_log_header(&mut tail.file, file_len) else { continue };
                    tail.character = character;
                    tail.is_utf16le = utf16;
                    tail.offset = offset;
                    tail.partial_line.clear();
                }
                if file_len <= tail.offset {
                    continue;
                }
                if let Ok((chunk, consumed)) =
                    read_tail_chunk(&mut tail.file, tail.offset, file_len, tail.is_utf16le)
                {
                    if consumed == 0 {
                        continue;
                    }
                    tail.offset += consumed as u64;
                    if let Ok(mtime) = meta.modified() {
                        tail.last_seen_mtime = mtime;
                    }
                    tail.partial_line.push_str(&chunk);
                    while let Some(nl) = tail.partial_line.find('\n') {
                        let line = tail.partial_line[..nl].trim_end_matches('\r').to_string();
                        tail.partial_line.drain(..=nl);
                        if let Some((ev, is_player)) = parse_eve_log_line(&line, &tail.character) {
                            if !is_chatlog || ev.kind == "system" {
                                parsed_events.push((ev, is_player));
                            }
                        }
                    }
                }
            }
        }

        for (ev, is_player) in parsed_events {
            self.record_event(ev, is_player, cfg);
        }
    }

    fn generate_simulated_event(&mut self, active_characters: &[String], cfg: &CombatConfig) {
        self.sim_seq = self.sim_seq.wrapping_add(1);
        let fallback_chars = ["black meow cat", "Wingman Alpha", "Nova Logistics"];
        let char_name = if !active_characters.is_empty() {
            active_characters[(self.sim_seq as usize) % active_characters.len()].clone()
        } else {
            fallback_chars[(self.sim_seq as usize) % fallback_chars.len()].to_string()
        };

        let secs = (self.sim_seq % 60) as u32;
        let mins = ((self.sim_seq / 60) % 60) as u32;
        let time = format!("12:{:02}:{:02}", mins, secs);

        let lines = [
            format!("[ 2026.12.29 {} ] (combat) <color=0xffcc0000><b>{}</b> <color=0x77ffffff><font size=10>来自</font> <b><color=0xffffffff>萨沙领主</b><font size=10><color=0x77ffffff> - 重型脉冲激光器 II - 命中", time, 180 + (self.sim_seq * 37) % 340),
            format!("[ 2026.12.29 {} ] (combat) <color=0xff00ffff><b>{}</b> <color=0x77ffffff><font size=10>对</font> <b><color=0xffffffff>萨沙领主</b><font size=10><color=0x77ffffff> - 岗哨无人机 II - 穿透", time, 420 + (self.sim_seq * 53) % 520),
            format!("[ 2026.12.29 {} ] (combat) <color=0xffcc0000><b>{}</b> <color=0x77ffffff><font size=10>from</font> <b><color=0xffffffff>Sansha's Lord</b><font size=10><color=0x77ffffff> - Heavy Pulse Laser II - Hits", time, 150 + (self.sim_seq * 29) % 280),
            format!("[ 2026.12.29 {} ] (combat) <color=0xff00ffff><b>{}</b> <color=0x77ffffff><font size=10>to</font> <b><color=0xffffffff>Sansha's Lord</b><font size=10><color=0x77ffffff> - Garde II - Smashes", time, 510 + (self.sim_seq * 41) % 490),
            format!("[ 2026.12.29 {} ] (combat) <color=0xff66ccff><b>{}</b> remote shield boosted by <b>Wingman Alpha</b> - Large Remote Shield Booster II", time, 260 + (self.sim_seq * 19) % 180),
            format!("[ 2026.12.29 {} ] (none) Channel changed to Local : Jita", time),
        ];

        let line = &lines[(self.sim_seq as usize) % lines.len()];
        if let Some((mut ev, is_player)) = parse_eve_log_line(line, &char_name) {
            // Simulated Local is lower priority than every real observation.
            ev.system_order = None;
            self.record_event(ev, is_player, cfg);
        }
    }
}

fn inspect_log_header(f: &mut File, file_len: u64) -> Option<(String, bool, u64)> {
    f.seek(SeekFrom::Start(0)).ok()?;
    let read_len = file_len.min(2048) as usize;
    let mut buf = vec![0u8; read_len];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);

    let is_utf16le = buf.len() >= 2 && buf[0] == 0xFF && buf[1] == 0xFE;
    let header_text = if is_utf16le {
        decode_utf16le(&buf[2..])
    } else {
        String::from_utf8_lossy(&buf).into_owned()
    };

    // A newly created log may not have its listener yet. Retry on the next scan
    // rather than permanently assigning the filename (or a partial name).
    let listener = header_text.split_inclusive('\n').take(20).find_map(|line| {
        let (key, value) = line.strip_suffix('\n')?.split_once([':', '：'])?;
        let value = value.trim_matches(log_space);
        match key.trim_matches(log_space) {
            "Listener" | "收听者" | "侦听者" if !value.is_empty() => Some(value.to_string()),
            _ => None,
        }
    })?;

    // A busy Local can easily push the last channel notice past 16 KiB.
    let mut start_offset = file_len.saturating_sub(TAIL_CHUNK_BYTES);
    if is_utf16le && start_offset < 2 {
        start_offset = 2;
    }
    if is_utf16le && (start_offset % 2 != 0) {
        start_offset -= 1;
    }
    Some((listener, is_utf16le, start_offset))
}

fn read_tail_chunk(f: &mut File, offset: u64, end: u64, is_utf16le: bool) -> std::io::Result<(String, usize)> {
    f.seek(SeekFrom::Start(offset))?;
    let mut to_read = (end - offset).min(TAIL_CHUNK_BYTES) as usize;
    if is_utf16le {
        to_read &= !1;
    }
    if to_read == 0 {
        return Ok((String::new(), 0));
    }
    let mut buf = vec![0u8; to_read];
    let mut n = f.read(&mut buf)?;
    if is_utf16le {
        n &= !1;
        if n >= 2 && (0xd800..=0xdbff).contains(&u16::from_le_bytes([buf[n - 2], buf[n - 1]])) {
            n -= 2;
        }
    } else if let Err(err) = std::str::from_utf8(&buf[..n]) {
        if err.error_len().is_none() {
            n = err.valid_up_to(); // leave a split UTF-8 code point for the next poll
        }
    }
    buf.truncate(n);
    let text = if is_utf16le {
        decode_utf16le(&buf)
    } else {
        String::from_utf8_lossy(&buf).into_owned()
    };
    Ok((text, n))
}

fn decode_utf16le(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i + 1 < bytes.len() {
        units.push(u16::from_le_bytes([bytes[i], bytes[i + 1]]));
        i += 2;
    }
    String::from_utf16_lossy(&units)
}

/// Strip HTML/XML-style EVE tags (`<color=...>`, `<b>`, `<font size=10>`, etc.) cleanly without regex.
pub fn strip_eve_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Classify damage type from weapon / ammo / enemy description (English & Chinese).
pub fn classify_damage_type(weapon: &str, text: &str) -> &'static str {
    let w = weapon.to_ascii_lowercase();
    let t = text.to_ascii_lowercase();
    if w.contains("em")
        || w.contains("pulse")
        || w.contains("beam")
        || w.contains("laser")
        || w.contains("tachyon")
        || w.contains("mjolnir")
        || weapon.contains("激光")
        || weapon.contains("脉冲")
        || weapon.contains("光束")
        || weapon.contains("电磁")
    {
        "EM"
    } else if w.contains("thermal")
        || w.contains("blaster")
        || w.contains("plasma")
        || w.contains("disintegrator")
        || w.contains("inferno")
        || weapon.contains("疾速")
        || weapon.contains("热能")
        || weapon.contains("分解")
        || weapon.contains("等离子")
    {
        "Thermal"
    } else if w.contains("kinetic")
        || w.contains("railgun")
        || w.contains("scourge")
        || w.contains("hybrid")
        || weapon.contains("磁轨")
        || weapon.contains("动能")
        || weapon.contains("混合")
    {
        "Kinetic"
    } else if w.contains("explosive")
        || w.contains("artillery")
        || w.contains("autocannon")
        || w.contains("howitzer")
        || w.contains("nova")
        || weapon.contains("加农")
        || weapon.contains("榴弹")
        || weapon.contains("爆炸")
        || weapon.contains("射弹")
    {
        "Explosive"
    } else if w.contains("drone")
        || w.contains("garde")
        || w.contains("bouncer")
        || w.contains("curator")
        || w.contains("warden")
        || w.contains("hammerhead")
        || w.contains("hobgoblin")
        || w.contains("ogre")
        || w.contains("missile")
        || w.contains("torpedo")
        || w.contains("rocket")
        || w.contains("smartbomb")
        || w.contains("vorton")
        || weapon.contains("无人机")
        || weapon.contains("导弹")
        || weapon.contains("鱼雷")
        || weapon.contains("火箭")
        || weapon.contains("炸弹")
        || t.contains("drone")
    {
        "Mixed"
    } else {
        "Unknown"
    }
}

/// High-speed bilingual (English + Simplified Chinese) EVE log line parser.
/// Returns `Some((CombatEventDto, is_player_counterparty))`.
pub fn parse_eve_log_line(raw_line: &str, character: &str) -> Option<(CombatEventDto, bool)> {
    let line = raw_line.trim_matches(log_space);
    if line.len() < 24 || !line.starts_with('[') {
        return None;
    }
    let close_bracket = line.find(']')?;
    let ts_part = line[1..close_bracket].trim();
    // Timestamp is usually "2026.12.29 06:12:04" -> extract "06:12:04"
    let time = ts_part.split_whitespace().last().unwrap_or(ts_part).to_string();

    let after_ts = line[close_bracket + 1..].trim_matches(log_space);

    // Extract optional category "(combat)", "(bounty)", "(mining)", "(none)"
    let (category, body_raw) = if after_ts.starts_with('(') {
        if let Some(close_p) = after_ts.find(')') {
            (&after_ts[1..close_p], after_ts[close_p + 1..].trim())
        } else {
            ("", after_ts)
        }
    } else {
        ("", after_ts)
    };

    let clean = strip_eve_tags(body_raw);
    let clean_trim = clean.trim_matches(log_space);
    if clean_trim.is_empty() {
        return None;
    }

    // 1. Solar System changes (Chatlogs Local/本地 & Gamelogs jump/undock)
    if let Some((sys, local)) = parse_solar_system(clean_trim) {
        let stamp: [u8; 19] = ts_part.as_bytes().try_into().ok()?;
        if !stamp.iter().enumerate().all(|(i, &b)| match i {
            4 | 7 => b == b'.', 10 => b == b' ', 13 | 16 => b == b':', _ => b.is_ascii_digit(),
        }) {
            return None;
        }
        return Some((
            CombatEventDto {
                system_order: Some((stamp, local)),
                time,
                character: character.to_string(),
                direction: "in".into(),
                kind: "system".into(),
                amount: 0.0,
                counterparty: sys,
                weapon: String::new(),
                damage_type: "Unknown".into(),
                text: clean_trim.to_string(),
            },
            false,
        ));
    }

    // 2. Bounty (EN ISK + ZH 星币)
    if category.eq_ignore_ascii_case("bounty")
        || (clean_trim.contains("ISK") || clean_trim.contains("星币"))
            && (clean_trim.contains("bounty") || clean_trim.contains("赏金"))
    {
        let amt = extract_first_number(clean_trim).unwrap_or(0.0);
        if amt > 0.0 {
            return Some((
                CombatEventDto {
                    system_order: None,
                    time,
                    character: character.to_string(),
                    direction: "in".into(),
                    kind: "bounty".into(),
                    amount: amt,
                    counterparty: "CONCORD".into(),
                    weapon: String::new(),
                    damage_type: "Unknown".into(),
                    text: clean_trim.to_string(),
                },
                false,
            ));
        }
    }

    // 3. Mining
    if category.eq_ignore_ascii_case("mining")
        || clean_trim.contains("You mined ")
        || clean_trim.contains("你开采了")
    {
        let amt = extract_first_number(clean_trim).unwrap_or(0.0);
        return Some((
            CombatEventDto {
                system_order: None,
                time,
                character: character.to_string(),
                direction: "out".into(),
                kind: "mining".into(),
                amount: amt,
                counterparty: String::new(),
                weapon: "Mining Laser".into(),
                damage_type: "Unknown".into(),
                text: clean_trim.to_string(),
            },
            false,
        ));
    }

    // 4. Remote Repairs (Shield / Armor / Hull, EN + ZH)
    if let Some((dir, amount, counterparty, module)) = parse_repair_line(clean_trim) {
        return Some((
            CombatEventDto {
                system_order: None,
                time,
                character: character.to_string(),
                direction: dir.into(),
                kind: "repair".into(),
                amount,
                counterparty,
                weapon: module,
                damage_type: "Unknown".into(),
                text: clean_trim.to_string(),
            },
            true,
        ));
    }

    // 5. EWAR (Warp scramble / disrupt / web / neut / ECM, EN + ZH)
    if category.eq_ignore_ascii_case("combat") && is_ewar_line(clean_trim) {
        let dir = if clean_trim.contains("from ") || clean_trim.contains("来自") || clean_trim.contains("to you") || clean_trim.contains("对你") {
            "in"
        } else {
            "out"
        };
        return Some((
            CombatEventDto {
                system_order: None,
                time,
                character: character.to_string(),
                direction: dir.into(),
                kind: "ewar".into(),
                amount: 0.0,
                counterparty: String::new(),
                weapon: "EWAR".into(),
                damage_type: "Unknown".into(),
                text: clean_trim.to_string(),
            },
            false,
        ));
    }

    // 6. Combat Damage (EN `from` / `to` & ZH `来自` / `对`)
    if category.eq_ignore_ascii_case("combat") || category.is_empty() {
        if let Some((dir, amount, counterparty, weapon)) = parse_damage_line(clean_trim) {
            let is_player = counterparty.contains('[') && counterparty.contains(']');
            let dmg_type = classify_damage_type(&weapon, clean_trim);
            return Some((
                CombatEventDto {
                    system_order: None,
                    time,
                    character: character.to_string(),
                    direction: dir.into(),
                    kind: "damage".into(),
                    amount,
                    counterparty,
                    weapon,
                    damage_type: dmg_type.into(),
                    text: clean_trim.to_string(),
                },
                is_player,
            ));
        }
    }

    None
}

fn log_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{feff}' | '\u{200b}' | '\u{200e}' | '\u{200f}')
}

fn parse_solar_system(clean: &str) -> Option<(String, bool)> {
    // A pilot quoting a system notice in Local must never move another client.
    let body = if let Some((sender, message)) = clean.split_once('>') {
        match sender.trim_matches(log_space) {
            "EVE System" | "EVE系统" | "EVE 系统" => message.trim_start_matches(log_space),
            _ => return None,
        }
    } else {
        clean
    };
    let (destination, local) = if body.starts_with("Channel") || body.starts_with("频道") {
        let (notice, destination) = body.split_once([':', '：'])?;
        let notice: String = notice.chars().filter(|&c| !log_space(c)).collect();
        match notice.as_str() {
            "ChannelchangedtoLocal" | "频道更换为本地" | "频道已更改为本地" | "频道已切换至本地"
                | "频道已变更为本地" | "频道已切换为本地" => (destination, true),
            _ => return None,
        }
    } else if let Some(rest) = body.strip_prefix("Jumping from ").or_else(|| body.strip_prefix("Undocking from ")) {
        (rest.rsplit_once(" to ")?.1, false)
    } else {
        // Warp (跃迁) is travel within a solar system, not a gate jump.
        let message = body.strip_prefix("正在").unwrap_or(body).trim_start();
        let destination = if let Some(rest) = message.strip_prefix('从') {
            ["离站进入", "跳到", "跳跃至", "跳跃到"].iter().find_map(|pat| rest.rsplit_once(pat).map(|(_, d)| d))?
        } else {
            message.strip_prefix("星门跳跃至").or_else(|| message.strip_prefix("跳跃至"))?
        };
        (destination, false)
    };
    let name = destination.trim_matches(log_space)
        .trim_end_matches(|c| log_space(c) || matches!(c, '*' | '.' | '。'));
    let name = name.strip_suffix(" solar system").or_else(|| name.strip_suffix("恒星系"))
        .unwrap_or(name).trim_end_matches(|c| log_space(c) || c == '*');
    if name.is_empty() || name.len() > 64 || name.contains([':', '：', '>', '\n']) {
        return None;
    }
    Some((name.to_string(), local))
}

fn parse_repair_line(clean: &str) -> Option<(&'static str, f64, String, String)> {
    let is_rep = clean.contains("remote shield")
        || clean.contains("remote armor")
        || clean.contains("remote hull")
        || clean.contains("远程护盾")
        || clean.contains("远程装甲")
        || clean.contains("远程结构")
        || clean.contains("护盾回充");
    if !is_rep {
        return None;
    }
    let trimmed = clean.trim_start_matches('+').trim();
    let amount = extract_leading_number(trimmed)?;
    let (dir, rest) = if let Some(idx) = trimmed.find(" by ") {
        ("in", &trimmed[idx + 4..])
    } else if let Some(idx) = trimmed.find(" from ") {
        ("in", &trimmed[idx + 6..])
    } else if let Some(idx) = trimmed.find(" to ") {
        ("out", &trimmed[idx + 4..])
    } else if let Some(idx) = trimmed.find("来自") {
        ("in", trimmed[idx + "来自".len()..].trim())
    } else if let Some(idx) = trimmed.find("量由") {
        ("in", trimmed[idx + "量由".len()..].trim())
    } else if let Some(idx) = trimmed.find("量至") {
        ("out", trimmed[idx + "量至".len()..].trim())
    } else if let Some(idx) = trimmed.find("至") {
        ("out", trimmed[idx + "至".len()..].trim())
    } else if let Some(idx) = trimmed.find("由") {
        ("in", trimmed[idx + "由".len()..].trim())
    } else if let Some(idx) = trimmed.find("对") {
        ("out", trimmed[idx + "对".len()..].trim())
    } else {
        return None;
    };

    let (target, module) = split_counterparty_weapon(rest);
    Some((dir, amount, target, module))
}

fn parse_damage_line(clean: &str) -> Option<(&'static str, f64, String, String)> {
    let amount = extract_leading_number(clean)?;
    let after_num = clean
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == ',' || c == '.')
        .trim();

    let (dir, rest) = if let Some(r) = after_num.strip_prefix("from ") {
        ("in", r.trim())
    } else if let Some(r) = after_num.strip_prefix("to ") {
        ("out", r.trim())
    } else if let Some(r) = after_num.strip_prefix("来自") {
        ("in", r.trim())
    } else if let Some(r) = after_num.strip_prefix("对") {
        ("out", r.trim())
    } else {
        return None;
    };

    let (counterparty, weapon) = split_counterparty_weapon(rest);
    Some((dir, amount, counterparty, weapon))
}

fn split_counterparty_weapon(rest: &str) -> (String, String) {
    let mut parts = rest.split(" - ");
    let counterparty = parts.next().unwrap_or("").trim().to_string();
    let weapon = parts.next().unwrap_or("").trim().to_string();
    (counterparty, weapon)
}

fn is_ewar_line(clean: &str) -> bool {
    clean.contains("Warp scramble")
        || clean.contains("Warp disrupt")
        || clean.contains("webified")
        || clean.contains("energy neutralized")
        || clean.contains("energy drained")
        || clean.contains("ECM")
        || clean.contains("跃迁扰频")
        || clean.contains("跃迁扰断")
        || clean.contains("停滞缠绕")
        || clean.contains("能量中和")
        || clean.contains("电子干扰")
}

fn extract_leading_number(s: &str) -> Option<f64> {
    let mut buf = [0u8; 32];
    let mut len = 0usize;
    for b in s.bytes() {
        if b.is_ascii_digit() || b == b'.' {
            if len < buf.len() {
                buf[len] = b;
                len += 1;
            }
        } else if b == b',' {
            continue;
        } else {
            break;
        }
    }
    if len == 0 {
        return None;
    }
    std::str::from_utf8(&buf[..len]).ok()?.parse::<f64>().ok()
}

fn extract_first_number(s: &str) -> Option<f64> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    extract_leading_number(&s[i..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    #[test]
    fn accepts_local_notices_and_gate_travel_but_not_player_chat_or_warp() {
        for (body, expected) in [
            ("\u{200e}EVE System > Channel changed to Local : <b>New Caldari</b>*", "New Caldari"),
            ("EVE 系统 > 频道已更改为 本地 ： 吉他*", "吉他"),
            ("(None) Jumping from Jita to 1DQ1-A.", "1DQ1-A"),
            ("(notify) Undocking from Jita IV to Jita solar system.", "Jita"),
            ("(None) 正在从 吉他 IV 离站进入 吉他* 恒星系。", "吉他"),
            ("(None) 正在从吉他跳跃至佩里米特。", "佩里米特"),
        ] {
            let line = format!("\u{feff}[ 2026.12.30 00:01:00 ] {body}");
            let (ev, _) = parse_eve_log_line(&line, "A").unwrap();
            assert_eq!(ev.counterparty, expected);
            assert_eq!(ev.time, "00:01:00");
            assert!(serde_json::to_value(ev).unwrap().get("systemOrder").is_none());
        }
        for body in [
            "Pilot B > EVE System > Channel changed to Local : Jita",
            "路人 > 频道更换为本地：吉他", "Pilot B > Jumping from Jita to Amarr",
            "(notify) 正在跃迁至 吉他 IV - 卫星 4", "(notify) Warp to Jita",
            "EVE System > Channel changed to Fleet : Alpha", "EVE系统 > 频道更换为本地：*",
        ] {
            let line = format!("[ 2026.12.30 00:02:00 ] {body}");
            assert!(parse_eve_log_line(&line, "A").is_none(), "{body}");
        }
    }

    #[test]
    fn location_uses_event_time_not_file_order_and_never_simulated_time() {
        let mut engine = CombatEngine::new();
        let mut cfg = CombatConfig { simulating: true, ..Default::default() };
        for line in [
            "[ 2026.12.30 00:00:01 ] EVE System > Channel changed to Local : Amarr",
            "[ 2026.12.29 23:59:59 ] EVE System > Channel changed to Local : Jita",
            "[ 2026.12.30 00:00:01 ] (None) Jumping from Jita to Perimeter",
        ] {
            engine.record_event(parse_eve_log_line(line, "A").unwrap().0, false, &cfg);
        }
        engine.sim_seq = 4;
        engine.generate_simulated_event(&["A".into()], &cfg);
        engine.sim_seq = 4;
        engine.generate_simulated_event(&["B".into()], &cfg);
        assert_eq!(engine.summary_for("A", &cfg).solar_system, "Amarr");
        assert_eq!(engine.summary_for("B", &cfg).solar_system, "Jita");
        cfg.simulating = false;
        assert_eq!(engine.summary_for("B", &cfg).solar_system, "");
    }

    #[test]
    fn seed_and_follow_two_pilots_across_logs_and_split_writes() {
        let root = std::env::temp_dir().join(format!("eveo-location-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut cfg = CombatConfig { directory: root.to_string_lossy().into_owned(), ..Default::default() };
        let game = root.join("Gamelogs");
        let chat = root.join("Chatlogs");
        fs::create_dir(&game).unwrap();
        fs::create_dir(&chat).unwrap();
        fs::write(game.join("a.txt"), concat!(
            "Listener: A\r\n",
            "[ 2026.12.30 00:00:00 ] (None) Jumping from Jita to Perimeter\r\n",
            "[ 2026.12.29 23:59:58 ] (None) Jumping from Amarr to Jita\r\n",
        )).unwrap();
        let local = chat.join("Local_a.txt");
        let mut data = "\u{feff}Listener : A\n[ 2026.12.29 23:59:59 ] EVE System > Channel changed to Local : Jita\n[ 2026.12.30 00:00:02 ] EVE系统 > 频道更换为本地：".as_bytes().to_vec();
        data.push("吉".as_bytes()[0]);
        fs::write(&local, data).unwrap();
        let other = "\u{feff}收听者：B\n[ 2026.12.30 00:00:00 ] EVE系统 > 频道更换为本地：艾玛*\r\n".to_string() + &"filler\n".repeat(2000);
        fs::write(chat.join("本地_b.txt"), other.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()).unwrap();
        let mut engine = CombatEngine::new();
        assert!(engine.tick(&cfg, &[]));
        assert_eq!(engine.summary_for("A", &cfg).solar_system, "Perimeter");
        assert_eq!(engine.summary_for("B", &cfg).solar_system, "艾玛");
        assert!(engine.recent_events().is_empty());
        assert!(!engine.tick(&cfg, &[]));
        OpenOptions::new().append(true).open(&local).unwrap().write_all(&"吉他*\r\n".as_bytes()[1..]).unwrap();
        engine.last_tail_poll -= Duration::from_secs(1);
        assert!(engine.tick(&cfg, &[]));
        assert_eq!(engine.summary_for("A", &cfg).solar_system, "吉他");
        assert_eq!(engine.summary_for("B", &cfg).solar_system, "艾玛");
        cfg.directory = root.join("empty").to_string_lossy().into_owned();
        assert!(engine.tick(&cfg, &[]));
        assert_eq!(engine.summary_for("A", &cfg).solar_system, "");
        assert!(engine.chatlog_tails.is_empty());
        cfg.directory = chat.to_string_lossy().into_owned();
        assert!(engine.tick(&cfg, &[]));
        assert_eq!(engine.summary_for("A", &cfg).solar_system, "吉他");
        assert_eq!(engine.summary_for("B", &cfg).solar_system, "艾玛");
        drop(engine);
        fs::remove_dir_all(root).unwrap();
    }
}
