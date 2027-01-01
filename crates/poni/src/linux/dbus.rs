//! Session D-Bus service for the Cutie Linux backend (`com.oyenza.Cutie1`).

use crate::linux::protocol::{
    self, err, initial_capabilities, is_valid_page, validate_arg_keys, validate_command_name,
    validate_string_len, CommandResult, BUS_NAME, OBJECT_PATH, PROTOCOL_MAJOR, PROTOCOL_MINOR,
};
use crate::linux::services::audio::{self, AudioSnapshot};
use crate::linux::services::bluetooth::{self, BluetoothSnapshot};
use crate::linux::services::clipboard;
use crate::linux::services::mpris::{MediaCommand, MediaSnapshot};
use crate::linux::services::phonedrop::PhoneDropSnapshot;
use crate::linux::services::power::{self, PowerSnapshot};
use crate::linux::services::system::{SystemSampler, SystemSnapshot};
use crate::linux::services::update;
use crate::linux::{autostart, clock, paths};
use poni_core::caffeine::{day_start, local_minute, Bean, Drink, Kind};
use poni_core::datetime::{fmt_clock, fmt_countdown, fmt_date_short};
use poni_core::pomodoro::{Phase, Pomodoro};
use poni_core::settings::{IdleStyle, MonitorChoice, Settings, Theme};
use poni_core::shelf;
use poni_core::store::{save_json_atomic, Store};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::{mpsc, watch, Notify, RwLock};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{interface, Connection, Result as ZbusResult};

const SYS_HISTORY_MAX: usize = 60;

/// Control commands sent from D-Bus to the Phone Drop server owner task.
#[derive(Debug, Clone)]
pub enum PhoneDropCmd {
    Start,
    Stop,
    Answer { id: u64, accept: bool },
    SyncOffer,
}

/// Authoritative backend state mirrored over D-Bus.
pub struct BackendState {
    pub status: String,
    pub expanded: bool,
    pub active_page: String,
    pub settings: Settings,
    pub store: Store,
    pub store_writable: bool,
    pub pomodoro: Pomodoro,
    pub media: MediaSnapshot,
    pub audio: AudioSnapshot,
    pub power: PowerSnapshot,
    pub bluetooth: BluetoothSnapshot,
    pub sys_sampler: SystemSampler,
    pub sys: SystemSnapshot,
    pub sys_cpu_hist: VecDeque<f64>,
    pub sys_gpu_hist: VecDeque<f64>,
    pub sys_mem_hist: VecDeque<f64>,
    pub sys_disk_hist: VecDeque<f64>,
    pub sys_net_hist: VecDeque<f64>,
    pub session_locked: bool,
    pub display_off: bool,
    pub battery_saver: bool,
    pub hud_seq: u64,
    pub hud_kind: String,
    pub hud_title: String,
    pub hud_subtitle: String,
    pub hud_pct: i32,
    pub hud_muted: bool,
    pub hud_on_ac: bool,
    pub update_available: bool,
    pub update_version: String,
    pub update_url: String,
    pub update_status: String,
    pub phonedrop: PhoneDropSnapshot,
    pub capabilities: BTreeMap<String, bool>,
    pub media_cmd_tx: Option<mpsc::Sender<MediaCommand>>,
    pub pd_cmd_tx: Option<mpsc::Sender<PhoneDropCmd>>,
    pub shelf_pick_tx: Option<mpsc::Sender<Vec<String>>>,
    pub wake: Arc<Notify>,
}

impl BackendState {
    pub fn new(settings: Settings, store: Store, store_writable: bool, wake: Arc<Notify>) -> Self {
        let pomodoro = Pomodoro::new(settings.pomodoro.clone());
        let power = power::read_power();
        let caps = initial_capabilities();
        Self {
            status: "ready".to_string(),
            expanded: false,
            active_page: "music".to_string(),
            settings,
            store,
            store_writable,
            pomodoro,
            media: MediaSnapshot::default(),
            audio: AudioSnapshot::default(),
            power,
            bluetooth: BluetoothSnapshot::default(),
            sys_sampler: SystemSampler::new(),
            sys: SystemSnapshot::default(),
            sys_cpu_hist: VecDeque::with_capacity(SYS_HISTORY_MAX),
            sys_gpu_hist: VecDeque::with_capacity(SYS_HISTORY_MAX),
            sys_mem_hist: VecDeque::with_capacity(SYS_HISTORY_MAX),
            sys_disk_hist: VecDeque::with_capacity(SYS_HISTORY_MAX),
            sys_net_hist: VecDeque::with_capacity(SYS_HISTORY_MAX),
            session_locked: false,
            display_off: false,
            battery_saver: false,
            hud_seq: 0,
            hud_kind: String::new(),
            hud_title: String::new(),
            hud_subtitle: String::new(),
            hud_pct: -1,
            hud_muted: false,
            hud_on_ac: false,
            update_available: false,
            update_version: String::new(),
            update_url: String::new(),
            update_status: String::new(),
            phonedrop: PhoneDropSnapshot::default(),
            capabilities: caps,
            media_cmd_tx: None,
            pd_cmd_tx: None,
            shelf_pick_tx: None,
            wake,
        }
    }

    pub fn save_settings(&self) {
        if let Err(e) = save_json_atomic(&paths::settings_path(), &self.settings) {
            log::error!("Failed to save settings.json: {e}");
        }
    }

    pub fn current_activity(&self) -> &'static str {
        if self.pomodoro.is_running() {
            "focus"
        } else if self.media.is_playing() {
            "media"
        } else {
            "idle"
        }
    }

    pub fn paused_for_power(&self) -> bool {
        self.session_locked || self.display_off || self.battery_saver
    }

    pub fn save_store(&self) {
        if !self.store_writable {
            log::warn!("Skipping data.json save because loaded file was unreadable");
            return;
        }
        if let Err(e) = save_json_atomic(&paths::store_path(), &self.store) {
            log::error!("Failed to save data.json: {e}");
        }
    }

    pub fn clock_patch(&self) -> HashMap<String, OwnedValue> {
        let now = clock::local_now();
        let mut map = HashMap::new();
        insert_str(
            &mut map,
            "clock_text",
            &fmt_clock(&now, self.settings.use_24h),
        );
        insert_str(&mut map, "date_text", &fmt_date_short(&now));
        insert_bool(&mut map, "use_24h", self.settings.use_24h);
        map
    }

    pub fn focus_patch(&self) -> HashMap<String, OwnedValue> {
        let now = clock::mono();
        let day_key = clock::today_key();
        let sessions = self
            .store
            .focus_sessions
            .get(&day_key)
            .copied()
            .unwrap_or(0);
        let rem = self.pomodoro.remaining(now);
        let mut map = HashMap::new();
        insert_str(&mut map, "activity", self.current_activity());
        insert_str(&mut map, "focus_phase", self.pomodoro.phase.label());
        insert_bool(&mut map, "focus_running", self.pomodoro.is_running());
        insert_bool(&mut map, "focus_active", self.pomodoro.is_active());
        insert_u32(&mut map, "focus_remaining_s", rem.ceil().max(0.0) as u32);
        insert_str(&mut map, "focus_text", &fmt_countdown(rem));
        insert_f64(
            &mut map,
            "focus_progress",
            self.pomodoro.progress(now) as f64,
        );
        insert_u32(&mut map, "focus_sessions_today", sessions);
        insert_u32(&mut map, "focus_cycle_done", self.pomodoro.cycle_done);
        insert_u32(&mut map, "focus_long_every", self.pomodoro.cfg.long_every);
        insert_u32(&mut map, "focus_cfg_focus_min", self.pomodoro.cfg.focus_min);
        insert_u32(
            &mut map,
            "focus_cfg_short_min",
            self.pomodoro.cfg.short_break_min,
        );
        insert_u32(
            &mut map,
            "focus_cfg_long_min",
            self.pomodoro.cfg.long_break_min,
        );
        let end_text = if self.pomodoro.is_running() {
            let end_dt = clock::local_from_unix(clock::unix_now() + rem.ceil().max(0.0) as i64);
            format!("until {}", fmt_clock(&end_dt, self.settings.use_24h))
        } else {
            String::new()
        };
        insert_str(&mut map, "focus_end_text", &end_text);
        map
    }

    pub fn tasks_patch(&self) -> HashMap<String, OwnedValue> {
        let day_start = clock::local_day_start_unix();
        let (done_today, total_today) = self.store.tasks.today_progress(day_start);
        let items: Vec<HashMap<String, OwnedValue>> = self
            .store
            .tasks
            .display_order(day_start)
            .into_iter()
            .take(50)
            .map(|t| {
                let mut row = HashMap::new();
                insert_u64(&mut row, "id", t.id);
                insert_str(&mut row, "text", &t.text);
                insert_bool(&mut row, "done", t.done);
                row
            })
            .collect();

        let mut map = HashMap::new();
        insert_u32(&mut map, "tasks_open", self.store.tasks.open_count() as u32);
        insert_u32(&mut map, "tasks_done_today", done_today as u32);
        insert_u32(&mut map, "tasks_total_today", total_today as u32);
        if let Ok(val) = OwnedValue::try_from(Value::from(items)) {
            map.insert("tasks_items".to_string(), val);
        }
        map
    }

    pub fn media_patch(&self) -> HashMap<String, OwnedValue> {
        let mut map = HashMap::new();
        insert_str(&mut map, "activity", self.current_activity());
        insert_str(&mut map, "media_status", &self.media.status);
        insert_bool(&mut map, "media_playing", self.media.is_playing());
        insert_bool(&mut map, "media_has_track", self.media.has_track());
        insert_str(&mut map, "media_player", &self.media.active_player);
        insert_str(&mut map, "media_player_name", &self.media.player_name);
        insert_str(&mut map, "media_title", &self.media.title);
        insert_str(&mut map, "media_artist", &self.media.artist);
        insert_str(&mut map, "media_album", &self.media.album);
        insert_str(&mut map, "media_art_path", &self.media.art_path);
        insert_f64(&mut map, "media_duration_s", self.media.duration_s);
        insert_f64(&mut map, "media_position_s", self.media.position_s);
        insert_bool(&mut map, "media_can_next", self.media.can_go_next);
        insert_bool(&mut map, "media_can_prev", self.media.can_go_previous);
        insert_str(&mut map, "media_lyric_line", &self.media.lyric_line);
        insert_str(&mut map, "media_lyric_prev", &self.media.lyric_prev);
        insert_str(&mut map, "media_lyric_prev2", &self.media.lyric_prev2);
        insert_str(&mut map, "media_lyric_next", &self.media.lyric_next);
        insert_str(&mut map, "media_lyric_next2", &self.media.lyric_next2);
        insert_str(&mut map, "media_lyrics_status", &self.media.lyrics_status);
        if let Ok(val) = OwnedValue::try_from(Value::from(self.media.players.clone())) {
            map.insert("media_players".to_string(), val);
        }
        map
    }

    pub fn system_patch(&self) -> HashMap<String, OwnedValue> {
        let mut map = HashMap::new();
        insert_f64(&mut map, "sys_cpu_pct", self.sys.cpu_pct as f64);
        insert_str(&mut map, "sys_cpu_text", &self.sys.cpu_text);
        insert_u32(&mut map, "sys_cpu_cores", self.sys.cpu_cores);
        insert_f64(&mut map, "sys_mem_pct", self.sys.mem_pct as f64);
        insert_str(&mut map, "sys_mem_text", &self.sys.mem_text);
        insert_str(&mut map, "sys_mem_cached_text", &self.sys.mem_cached_text);
        insert_str(&mut map, "sys_mem_swap_text", &self.sys.mem_swap_text);
        insert_f64(&mut map, "sys_disk_pct", self.sys.disk_pct as f64);
        insert_str(&mut map, "sys_disk_text", &self.sys.disk_text);
        insert_u64(&mut map, "sys_disk_rw_bps", self.sys.disk_rw_bps);
        insert_str(&mut map, "sys_disk_rw_text", &self.sys.disk_rw_text);
        insert_u64(&mut map, "sys_net_rx_bps", self.sys.net_rx_bps);
        insert_u64(&mut map, "sys_net_tx_bps", self.sys.net_tx_bps);
        insert_str(&mut map, "sys_net_text", &self.sys.net_text);
        insert_str(&mut map, "sys_net_rx_text", &self.sys.net_rx_text);
        insert_str(&mut map, "sys_net_tx_text", &self.sys.net_tx_text);
        insert_str(&mut map, "sys_uptime_text", &self.sys.uptime_text);
        insert_bool(&mut map, "sys_gpu_available", self.sys.gpu_available);
        insert_str(&mut map, "sys_gpu_name", &self.sys.gpu_name);
        insert_f64(
            &mut map,
            "sys_gpu_pct",
            self.sys.gpu_busy_pct.unwrap_or(0.0) as f64,
        );
        insert_f64(
            &mut map,
            "sys_gpu_temp_c",
            self.sys.gpu_temp_c.unwrap_or(0.0) as f64,
        );
        insert_str(&mut map, "sys_gpu_vram_text", &self.sys.gpu_vram_text);
        insert_f64(
            &mut map,
            "sys_cpu_temp_c",
            self.sys.cpu_temp_c.unwrap_or(0.0) as f64,
        );
        insert_bool(&mut map, "power_has_battery", self.power.has_battery);
        insert_u32(&mut map, "power_pct", self.power.capacity_pct as u32);
        insert_str(&mut map, "power_status", &self.power.status);
        insert_bool(&mut map, "power_on_ac", self.power.on_ac);
        insert_bool(&mut map, "audio_available", self.audio.available);
        insert_u32(&mut map, "audio_volume_pct", self.audio.volume_pct as u32);
        insert_bool(&mut map, "audio_muted", self.audio.muted);
        insert_bool(&mut map, "bt_available", self.bluetooth.available);
        let bt_names: Vec<String> = self
            .bluetooth
            .devices
            .iter()
            .map(|d| match d.battery_pct {
                Some(pct) => format!("{} ({pct}%)", d.name),
                None => d.name.clone(),
            })
            .collect();
        if let Ok(val) = OwnedValue::try_from(Value::from(bt_names)) {
            map.insert("bt_devices".to_string(), val);
        }
        insert_bool(&mut map, "clipboard_enabled", clipboard::enabled());
        let cpu_h: Vec<f64> = self.sys_cpu_hist.iter().copied().collect();
        let gpu_h: Vec<f64> = self.sys_gpu_hist.iter().copied().collect();
        let mem_h: Vec<f64> = self.sys_mem_hist.iter().copied().collect();
        let disk_h: Vec<f64> = self.sys_disk_hist.iter().copied().collect();
        let net_h: Vec<f64> = self.sys_net_hist.iter().copied().collect();
        if let Ok(val) = OwnedValue::try_from(Value::from(cpu_h)) {
            map.insert("sys_cpu_history".to_string(), val);
        }
        if let Ok(val) = OwnedValue::try_from(Value::from(gpu_h)) {
            map.insert("sys_gpu_history".to_string(), val);
        }
        if let Ok(val) = OwnedValue::try_from(Value::from(mem_h)) {
            map.insert("sys_mem_history".to_string(), val);
        }
        if let Ok(val) = OwnedValue::try_from(Value::from(disk_h)) {
            map.insert("sys_disk_history".to_string(), val);
        }
        if let Ok(val) = OwnedValue::try_from(Value::from(net_h)) {
            map.insert("sys_net_history".to_string(), val);
        }
        map
    }

    pub fn shelf_patch(&self) -> HashMap<String, OwnedValue> {
        let items: Vec<HashMap<String, OwnedValue>> = self
            .store
            .shelf
            .items
            .iter()
            .take(50)
            .map(|it| {
                let mut row = HashMap::new();
                let path_obj = Path::new(&it.path);
                let mut ext = shelf::extension(&it.path);
                let is_dir = path_obj.is_dir();
                let mut is_app = false;
                let mut name = shelf::display_name(&it.path);
                let mut icon_name = String::new();
                if !is_dir && ext.eq_ignore_ascii_case("desktop") {
                    if let Some(entry) = parse_desktop_entry(path_obj) {
                        is_app = true;
                        ext = "app".to_string();
                        if !entry.name.is_empty() {
                            name = entry.name;
                        }
                        if is_safe_icon_ref(&entry.icon) {
                            icon_name = entry.icon;
                        }
                    }
                }
                let is_image = !is_app
                    && matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "avif"
                    );
                insert_str(&mut row, "path", &it.path);
                insert_str(&mut row, "name", &name);
                insert_str(&mut row, "ext", &ext);
                insert_bool(&mut row, "is_dir", is_dir);
                insert_bool(&mut row, "is_image", is_image);
                insert_bool(&mut row, "is_app", is_app);
                insert_str(&mut row, "icon_name", &icon_name);
                row
            })
            .collect();
        let mut map = HashMap::new();
        insert_u32(&mut map, "shelf_count", self.store.shelf.items.len() as u32);
        if let Ok(val) = OwnedValue::try_from(Value::from(items)) {
            map.insert("shelf_items".to_string(), val);
        }
        map
    }

    pub fn caffeine_patch(&self) -> HashMap<String, OwnedValue> {
        let now_m = local_minute(&clock::local_now());
        let start_m = day_start(now_m);
        let k = self.settings.caffeine.k();
        let current_mg = self.store.caffeine.in_body_at(now_m, k);
        let mut curve = Vec::with_capacity(25);
        for step in 0..=24 {
            let t = start_m + step * 60;
            curve.push(self.store.caffeine.in_body_at(t, k).max(0.0));
        }
        let mut map = HashMap::new();
        insert_f64(&mut map, "caffeine_in_body_mg", current_mg.max(0.0));
        insert_u32(
            &mut map,
            "caffeine_count",
            self.store.caffeine.drinks.len() as u32,
        );
        if let Ok(val) = OwnedValue::try_from(Value::from(curve)) {
            map.insert("caffeine_curve".to_string(), val);
        }
        map
    }

    pub fn power_state_patch(&self) -> HashMap<String, OwnedValue> {
        let mut map = HashMap::new();
        insert_bool(&mut map, "session_locked", self.session_locked);
        insert_bool(&mut map, "display_off", self.display_off);
        insert_bool(&mut map, "battery_saver", self.battery_saver);
        insert_bool(&mut map, "paused_for_power", self.paused_for_power());
        map
    }

    pub fn settings_patch(&self) -> HashMap<String, OwnedValue> {
        let s = &self.settings;
        let c = s.caffeine.sane();
        let theme = theme_name(s.theme);
        let idle_style = idle_style_name(s.idle_style);
        let mut map = HashMap::new();
        insert_str(&mut map, "theme", theme);
        insert_str(&mut map, "idle_style", idle_style);
        insert_bool(&mut map, "use_24h", s.use_24h);
        insert_u32(&mut map, "hover_delay_ms", s.hover_delay_ms);
        insert_u32(&mut map, "collapse_delay_ms", s.collapse_delay_ms);
        insert_f64(&mut map, "expanded_width", s.expanded_width as f64);
        insert_bool(&mut map, "hide_in_fullscreen", s.hide_in_fullscreen);
        insert_str(&mut map, "monitor", monitor_choice_name(s.monitor));
        let mon_center = s
            .island_monitor
            .map(|[cx, cy]| format!("{cx},{cy}"))
            .unwrap_or_default();
        insert_str(&mut map, "island_monitor", &mon_center);
        insert_f64(&mut map, "island_x", s.island_x.unwrap_or(0.5) as f64);
        insert_bool(&mut map, "step_aside", s.step_aside);
        insert_bool(&mut map, "remember_page", s.remember_page);
        insert_str(&mut map, "start_page", &s.start_page);
        if let Ok(val) = OwnedValue::try_from(Value::from(s.hidden_tabs.clone())) {
            map.insert("hidden_tabs".to_string(), val);
        }
        insert_bool(&mut map, "show_media_activity", s.show_media_activity);
        insert_bool(&mut map, "lyrics", s.lyrics);
        insert_bool(&mut map, "lyrics_pronunciation", s.lyrics_pronunciation);
        insert_i32(&mut map, "lyrics_offset_ms", s.lyrics_offset_ms);
        insert_bool(&mut map, "hud_volume", s.hud_volume);
        insert_bool(&mut map, "hud_power", s.hud_power);
        insert_bool(&mut map, "hud_bluetooth", s.hud_bluetooth);
        insert_bool(&mut map, "sounds", s.sounds);
        insert_bool(&mut map, "system_history", s.system_history);
        insert_bool(&mut map, "autostart", autostart::is_enabled());
        insert_u32(&mut map, "focus_cfg_focus_min", s.pomodoro.focus_min);
        insert_u32(&mut map, "focus_cfg_short_min", s.pomodoro.short_break_min);
        insert_u32(&mut map, "focus_cfg_long_min", s.pomodoro.long_break_min);
        insert_u32(&mut map, "focus_long_every", s.pomodoro.long_every);
        insert_bool(&mut map, "focus_auto_breaks", s.pomodoro.auto_start_breaks);
        insert_bool(&mut map, "focus_auto_focus", s.pomodoro.auto_start_focus);
        insert_u32(&mut map, "caffeine_bedtime_min", c.bedtime as u32);
        insert_f64(&mut map, "caffeine_half_life", c.half_life as f64);
        insert_u32(&mut map, "caffeine_bed_limit_mg", c.bed_limit_mg as u32);
        insert_u32(&mut map, "caffeine_day_limit_mg", c.day_limit_mg as u32);
        insert_bool(&mut map, "caffeine_remind", c.remind);
        map
    }

    pub fn hud_patch(&self) -> HashMap<String, OwnedValue> {
        let mut map = HashMap::new();
        insert_u64(&mut map, "hud_seq", self.hud_seq);
        insert_str(&mut map, "hud_kind", &self.hud_kind);
        insert_str(&mut map, "hud_title", &self.hud_title);
        insert_str(&mut map, "hud_subtitle", &self.hud_subtitle);
        insert_i32(&mut map, "hud_pct", self.hud_pct);
        insert_bool(&mut map, "hud_muted", self.hud_muted);
        insert_bool(&mut map, "hud_on_ac", self.hud_on_ac);
        map
    }

    pub fn update_patch(&self) -> HashMap<String, OwnedValue> {
        let mut map = HashMap::new();
        insert_bool(&mut map, "update_available", self.update_available);
        insert_str(&mut map, "update_version", &self.update_version);
        insert_str(&mut map, "update_url", &self.update_url);
        insert_str(&mut map, "update_status", &self.update_status);
        map
    }

    pub fn phonedrop_patch(&self) -> HashMap<String, OwnedValue> {
        let pd = &self.phonedrop;
        let mut map = HashMap::new();
        insert_bool(&mut map, "phonedrop_active", pd.active);
        insert_str(&mut map, "phonedrop_url", &pd.url);
        insert_str(&mut map, "phonedrop_status", &pd.status);
        insert_u64(&mut map, "phonedrop_ask_id", pd.ask_id);
        insert_str(&mut map, "phonedrop_ask_title", &pd.ask_title);
        insert_str(&mut map, "phonedrop_ask_detail", &pd.ask_detail);
        insert_str(&mut map, "phonedrop_ask_size", &pd.ask_size);
        if let Ok(val) = OwnedValue::try_from(Value::from(pd.qr_rows.clone())) {
            map.insert("phonedrop_qr_rows".to_string(), val);
        }
        map
    }

    pub fn snapshot(&self) -> HashMap<String, OwnedValue> {
        let mut map = HashMap::new();
        insert_u32(&mut map, "protocol_major", PROTOCOL_MAJOR);
        insert_u32(&mut map, "protocol_minor", PROTOCOL_MINOR);
        insert_str(&mut map, "app_version", env!("CARGO_PKG_VERSION"));
        insert_str(&mut map, "status", &self.status);
        insert_str(&mut map, "activity", self.current_activity());
        insert_bool(&mut map, "expanded", self.expanded);
        insert_str(&mut map, "active_page", &self.active_page);
        map.extend(self.settings_patch());
        map.extend(self.power_state_patch());
        map.extend(self.hud_patch());
        map.extend(self.update_patch());
        map.extend(self.phonedrop_patch());
        map.extend(self.clock_patch());
        map.extend(self.focus_patch());
        map.extend(self.tasks_patch());
        map.extend(self.media_patch());
        map.extend(self.system_patch());
        map.extend(self.shelf_patch());
        map.extend(self.caffeine_patch());
        map
    }
}

fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::Classic => "classic",
        Theme::Oyen => "oyen",
        Theme::Glass => "glass",
        Theme::Pill => "pill",
        Theme::Diorama => "diorama",
    }
}

fn parse_theme(raw: &str) -> Option<Theme> {
    match raw {
        "classic" => Some(Theme::Classic),
        "oyen" => Some(Theme::Oyen),
        "glass" => Some(Theme::Glass),
        "pill" => Some(Theme::Pill),
        "diorama" => Some(Theme::Diorama),
        _ => None,
    }
}

fn idle_style_name(style: IdleStyle) -> &'static str {
    match style {
        IdleStyle::Clock => "clock",
        IdleStyle::Eyes => "eyes",
        IdleStyle::Minimal => "minimal",
        IdleStyle::Hidden => "hidden",
        IdleStyle::Status => "status",
    }
}

fn parse_idle_style(raw: &str) -> Option<IdleStyle> {
    match raw {
        "clock" => Some(IdleStyle::Clock),
        "eyes" => Some(IdleStyle::Eyes),
        "minimal" => Some(IdleStyle::Minimal),
        "hidden" => Some(IdleStyle::Hidden),
        "status" => Some(IdleStyle::Status),
        _ => None,
    }
}

fn monitor_choice_name(choice: MonitorChoice) -> &'static str {
    match choice {
        MonitorChoice::Primary => "primary",
        MonitorChoice::Cursor => "cursor",
    }
}

fn parse_monitor_choice(raw: &str) -> Option<MonitorChoice> {
    match raw {
        "primary" => Some(MonitorChoice::Primary),
        "cursor" => Some(MonitorChoice::Cursor),
        _ => None,
    }
}

fn parse_monitor_center(raw: &str) -> Option<Option<[i32; 2]>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(None);
    }
    let mut parts = trimmed.split(',');
    let x = parts.next()?.trim().parse::<i32>().ok()?;
    let y = parts.next()?.trim().parse::<i32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(Some([x, y]))
}

#[derive(Default)]
struct SettingScope {
    clock: bool,
    focus: bool,
    caffeine: bool,
    lyrics: bool,
}

fn value_as_f64(val: &Value<'_>) -> Option<f64> {
    if let Ok(v) = val.downcast_ref::<f64>() {
        return v.is_finite().then_some(v);
    }
    if let Ok(v) = val.downcast_ref::<i64>() {
        return Some(v as f64);
    }
    if let Ok(v) = val.downcast_ref::<u64>() {
        return Some(v as f64);
    }
    if let Ok(v) = val.downcast_ref::<i32>() {
        return Some(v as f64);
    }
    if let Ok(v) = val.downcast_ref::<u32>() {
        return Some(v as f64);
    }
    None
}

fn apply_setting_entry(
    st: &mut BackendState,
    key: &str,
    val: &Value<'_>,
    scope: &mut SettingScope,
) -> Result<(), CommandResult> {
    const START_PAGES: &[&str] = &[
        "music", "today", "shelf", "tasks", "focus", "system", "caffeine",
    ];
    let need_bool = |v: &Value<'_>, k: &str| {
        v.downcast_ref::<bool>()
            .map_err(|_| CommandResult::err(err::INVALID_ARGS, format!("{k} must be boolean")))
    };

    match key {
        "theme" => {
            let raw = val
                .downcast_ref::<&str>()
                .map_err(|_| CommandResult::err(err::INVALID_ARGS, "theme must be string"))?;
            let Some(theme) = parse_theme(raw) else {
                return Err(CommandResult::err(err::INVALID_ARGS, "Unknown theme"));
            };
            st.settings.theme = theme;
        }
        "idle_style" => {
            let raw = val
                .downcast_ref::<&str>()
                .map_err(|_| CommandResult::err(err::INVALID_ARGS, "idle_style must be string"))?;
            let Some(style) = parse_idle_style(raw) else {
                return Err(CommandResult::err(err::INVALID_ARGS, "Unknown idle_style"));
            };
            st.settings.idle_style = style;
        }
        "use_24h" => {
            st.settings.use_24h = need_bool(val, key)?;
            scope.clock = true;
            scope.focus = true;
        }
        "hover_delay_ms" => {
            let n = value_as_u64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "hover_delay_ms must be numeric")
            })?;
            st.settings.hover_delay_ms = (n as u32).clamp(50, 2000);
        }
        "collapse_delay_ms" => {
            let n = value_as_u64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "collapse_delay_ms must be numeric")
            })?;
            st.settings.collapse_delay_ms = (n as u32).min(5000);
        }
        "expanded_width" => {
            let n = value_as_f64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "expanded_width must be numeric")
            })?;
            st.settings.expanded_width = (n as f32).clamp(480.0, 900.0);
        }
        "hide_in_fullscreen" => st.settings.hide_in_fullscreen = need_bool(val, key)?,
        "monitor" => {
            let raw = val
                .downcast_ref::<&str>()
                .map_err(|_| CommandResult::err(err::INVALID_ARGS, "monitor must be string"))?;
            let Some(choice) = parse_monitor_choice(raw) else {
                return Err(CommandResult::err(
                    err::INVALID_ARGS,
                    "Unknown monitor choice",
                ));
            };
            st.settings.monitor = choice;
        }
        "island_monitor" => {
            let raw = val.downcast_ref::<&str>().map_err(|_| {
                CommandResult::err(err::INVALID_ARGS, "island_monitor must be string")
            })?;
            let Some(parsed) = parse_monitor_center(raw) else {
                return Err(CommandResult::err(
                    err::INVALID_ARGS,
                    "Invalid island_monitor coordinates",
                ));
            };
            st.settings.island_monitor = parsed;
        }
        "island_x" => {
            let n = value_as_f64(val)
                .ok_or_else(|| CommandResult::err(err::INVALID_ARGS, "island_x must be numeric"))?;
            st.settings.island_x = Some((n as f32).clamp(0.0, 1.0));
        }
        "remember_page" => st.settings.remember_page = need_bool(val, key)?,
        "start_page" => {
            let raw = val
                .downcast_ref::<&str>()
                .map_err(|_| CommandResult::err(err::INVALID_ARGS, "start_page must be string"))?;
            if !START_PAGES.contains(&raw) {
                return Err(CommandResult::err(err::INVALID_ARGS, "Unknown start_page"));
            }
            st.settings.start_page = raw.to_string();
        }
        "hidden_tabs" => {
            let arr = val
                .downcast_ref::<zbus::zvariant::Array<'_>>()
                .map_err(|_| {
                    CommandResult::err(err::INVALID_ARGS, "hidden_tabs must be string array")
                })?;
            if arr.len() > 32 {
                return Err(CommandResult::err(err::TOO_LARGE, "Too many hidden_tabs"));
            }
            let mut list = Vec::with_capacity(arr.len());
            for item in arr.iter() {
                let s = item.downcast_ref::<&str>().map_err(|_| {
                    CommandResult::err(err::INVALID_ARGS, "hidden_tabs entries must be strings")
                })?;
                if s.is_empty()
                    || s.len() > 32
                    || !s.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                    })
                {
                    return Err(CommandResult::err(err::INVALID_ARGS, "Invalid tab key"));
                }
                if !list.iter().any(|existing: &String| existing == s) {
                    list.push(s.to_string());
                }
            }
            st.settings.hidden_tabs = list;
        }
        "show_media_activity" => st.settings.show_media_activity = need_bool(val, key)?,
        "lyrics" => {
            st.settings.lyrics = need_bool(val, key)?;
            scope.lyrics = true;
        }
        "lyrics_pronunciation" => st.settings.lyrics_pronunciation = need_bool(val, key)?,
        "lyrics_offset_ms" => {
            let n = value_as_i64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "lyrics_offset_ms must be numeric")
            })?;
            st.settings.lyrics_offset_ms = n.clamp(-5000, 5000) as i32;
            scope.lyrics = true;
        }
        "hud_volume" => st.settings.hud_volume = need_bool(val, key)?,
        "hud_power" => st.settings.hud_power = need_bool(val, key)?,
        "hud_bluetooth" => st.settings.hud_bluetooth = need_bool(val, key)?,
        "sounds" => st.settings.sounds = need_bool(val, key)?,
        "system_history" => st.settings.system_history = need_bool(val, key)?,
        "focus_cfg_focus_min" => {
            let n = value_as_u64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "focus_cfg_focus_min must be numeric")
            })?;
            st.settings.pomodoro.focus_min = (n as u32).clamp(1, 180);
            st.pomodoro.cfg.focus_min = st.settings.pomodoro.focus_min;
            scope.focus = true;
        }
        "focus_cfg_short_min" => {
            let n = value_as_u64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "focus_cfg_short_min must be numeric")
            })?;
            st.settings.pomodoro.short_break_min = (n as u32).clamp(1, 60);
            st.pomodoro.cfg.short_break_min = st.settings.pomodoro.short_break_min;
            scope.focus = true;
        }
        "focus_cfg_long_min" => {
            let n = value_as_u64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "focus_cfg_long_min must be numeric")
            })?;
            st.settings.pomodoro.long_break_min = (n as u32).clamp(1, 120);
            st.pomodoro.cfg.long_break_min = st.settings.pomodoro.long_break_min;
            scope.focus = true;
        }
        "focus_long_every" => {
            let n = value_as_u64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "focus_long_every must be numeric")
            })?;
            st.settings.pomodoro.long_every = (n as u32).min(12);
            st.pomodoro.cfg.long_every = st.settings.pomodoro.long_every;
            scope.focus = true;
        }
        "focus_auto_breaks" => {
            let b = need_bool(val, key)?;
            st.settings.pomodoro.auto_start_breaks = b;
            st.pomodoro.cfg.auto_start_breaks = b;
            scope.focus = true;
        }
        "focus_auto_focus" => {
            let b = need_bool(val, key)?;
            st.settings.pomodoro.auto_start_focus = b;
            st.pomodoro.cfg.auto_start_focus = b;
            scope.focus = true;
        }
        "caffeine_bedtime_min" => {
            let n = value_as_u64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "caffeine_bedtime_min must be numeric")
            })?;
            st.settings.caffeine.bedtime = (n % 1440) as u16;
            st.settings.caffeine = st.settings.caffeine.sane();
            scope.caffeine = true;
        }
        "caffeine_half_life" => {
            let n = value_as_f64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "caffeine_half_life must be numeric")
            })?;
            st.settings.caffeine.half_life = (n as f32).clamp(1.0, 24.0);
            st.settings.caffeine = st.settings.caffeine.sane();
            scope.caffeine = true;
        }
        "caffeine_bed_limit_mg" => {
            let n = value_as_u64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "caffeine_bed_limit_mg must be numeric")
            })?;
            st.settings.caffeine.bed_limit_mg = (n as u16).clamp(5, 200);
            scope.caffeine = true;
        }
        "caffeine_day_limit_mg" => {
            let n = value_as_u64(val).ok_or_else(|| {
                CommandResult::err(err::INVALID_ARGS, "caffeine_day_limit_mg must be numeric")
            })?;
            st.settings.caffeine.day_limit_mg = (n as u16).clamp(50, 2000);
            scope.caffeine = true;
        }
        "caffeine_remind" => {
            st.settings.caffeine.remind = need_bool(val, key)?;
            scope.caffeine = true;
        }
        _ => return Err(CommandResult::err(err::INVALID_ARGS, "Unknown setting key")),
    }
    Ok(())
}

pub fn insert_str(map: &mut HashMap<String, OwnedValue>, key: &str, value: &str) {
    if let Ok(v) = OwnedValue::try_from(Value::from(value)) {
        map.insert(key.to_string(), v);
    }
}

pub fn insert_bool(map: &mut HashMap<String, OwnedValue>, key: &str, value: bool) {
    map.insert(key.to_string(), OwnedValue::from(value));
}

pub fn insert_u32(map: &mut HashMap<String, OwnedValue>, key: &str, value: u32) {
    map.insert(key.to_string(), OwnedValue::from(value));
}

pub fn insert_i32(map: &mut HashMap<String, OwnedValue>, key: &str, value: i32) {
    map.insert(key.to_string(), OwnedValue::from(value));
}

pub fn insert_u64(map: &mut HashMap<String, OwnedValue>, key: &str, value: u64) {
    map.insert(key.to_string(), OwnedValue::from(value));
}

pub fn insert_f64(map: &mut HashMap<String, OwnedValue>, key: &str, value: f64) {
    map.insert(key.to_string(), OwnedValue::from(value));
}

fn value_as_u64(val: &Value<'_>) -> Option<u64> {
    if let Ok(v) = val.downcast_ref::<u64>() {
        return Some(v);
    }
    if let Ok(v) = val.downcast_ref::<i64>() {
        return u64::try_from(v).ok();
    }
    if let Ok(v) = val.downcast_ref::<u32>() {
        return Some(v as u64);
    }
    if let Ok(v) = val.downcast_ref::<i32>() {
        return u64::try_from(v).ok();
    }
    None
}

fn value_as_i64(val: &Value<'_>) -> Option<i64> {
    if let Ok(v) = val.downcast_ref::<i64>() {
        return Some(v);
    }
    if let Ok(v) = val.downcast_ref::<i32>() {
        return Some(v as i64);
    }
    if let Ok(v) = val.downcast_ref::<f64>() {
        if v.is_finite() {
            return Some(v as i64);
        }
    }
    None
}

#[derive(Debug, Default, PartialEq, Eq)]
struct DesktopEntry {
    name: String,
    icon: String,
    is_application: bool,
    hidden: bool,
}

fn parse_desktop_entry_text(contents: &str) -> Option<DesktopEntry> {
    let mut in_main = false;
    let mut found_main = false;
    let mut entry = DesktopEntry::default();
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_main = trimmed == "[Desktop Entry]";
            if in_main {
                found_main = true;
            }
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "Type" => entry.is_application = val == "Application",
            "Name" if entry.name.is_empty() => entry.name = val.to_string(),
            "Icon" if entry.icon.is_empty() => entry.icon = val.to_string(),
            "NoDisplay" | "Hidden" if val.eq_ignore_ascii_case("true") => entry.hidden = true,
            _ => {}
        }
    }
    found_main.then_some(entry)
}

fn parse_desktop_entry(path: &Path) -> Option<DesktopEntry> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 64 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    parse_desktop_entry_text(&text)
}

fn is_safe_icon_ref(icon: &str) -> bool {
    if icon.is_empty() || icon.len() > 256 || icon.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return false;
    }
    if icon.starts_with('/') {
        return Path::new(icon).is_file();
    }
    icon.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
}

fn collect_desktop_apps() -> Vec<(String, String)> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        let hp = std::path::PathBuf::from(home);
        dirs.push(hp.join(".local/share/applications"));
        dirs.push(hp.join(".local/share/flatpak/exports/share/applications"));
    }
    dirs.push(std::path::PathBuf::from(
        "/var/lib/flatpak/exports/share/applications",
    ));
    dirs.push(std::path::PathBuf::from("/usr/local/share/applications"));
    dirs.push(std::path::PathBuf::from("/usr/share/applications"));

    let mut seen = std::collections::HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for ent in entries.flatten() {
            let path = ent.path();
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("desktop"))
            {
                continue;
            }
            let Some(parsed) = parse_desktop_entry(&path) else {
                continue;
            };
            if !parsed.is_application || parsed.hidden || parsed.name.is_empty() {
                continue;
            }
            let key = parsed.name.to_ascii_lowercase();
            if seen.insert(key) {
                if let Some(p_str) = path.to_str() {
                    apps.push((p_str.to_string(), parsed.name));
                }
            }
        }
    }
    apps.sort_by(|a, b| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()));
    apps
}

/// D-Bus object exported at `/com/oyenza/Cutie`.
pub struct CutieService {
    state: Arc<RwLock<BackendState>>,
    quit_tx: watch::Sender<bool>,
}

impl CutieService {
    pub fn new(state: Arc<RwLock<BackendState>>, quit_tx: watch::Sender<bool>) -> Self {
        Self { state, quit_tx }
    }

    async fn apply_ui_state(
        &self,
        key: &str,
        value: &Value<'_>,
        emitter: &SignalEmitter<'_>,
    ) -> CommandResult {
        match key {
            "expanded" => match value.downcast_ref::<bool>() {
                Ok(expanded) => {
                    let (changed, refresh_media, wake) = {
                        let mut st = self.state.write().await;
                        let prev = st.expanded;
                        st.expanded = expanded;
                        let refresh = if expanded && st.active_page == "music" {
                            st.media_cmd_tx.clone()
                        } else {
                            None
                        };
                        (prev != expanded, refresh, st.wake.clone())
                    };
                    if let Some(tx) = refresh_media {
                        let _ = tx.try_send(MediaCommand::Refresh);
                    }
                    if changed {
                        wake.notify_one();
                        let mut patch = HashMap::new();
                        insert_bool(&mut patch, "expanded", expanded);
                        let _ = Self::state_changed(emitter, patch).await;
                    }
                    CommandResult::ok("")
                }
                Err(_) => CommandResult::err(err::INVALID_ARGS, "expanded must be boolean"),
            },
            "active_page" => match value.downcast_ref::<&str>() {
                Ok(page) => {
                    if let Err(res) = validate_string_len(page) {
                        return res;
                    }
                    if !is_valid_page(page) {
                        return CommandResult::err(err::INVALID_ARGS, "Unknown page identifier");
                    }
                    let (changed, refresh_media, wake) = {
                        let mut st = self.state.write().await;
                        let prev = st.active_page.clone();
                        st.active_page = page.to_string();
                        let refresh = if page == "music" {
                            st.media_cmd_tx.clone()
                        } else {
                            None
                        };
                        (prev != page, refresh, st.wake.clone())
                    };
                    if let Some(tx) = refresh_media {
                        let _ = tx.try_send(MediaCommand::Refresh);
                    }
                    if changed {
                        wake.notify_one();
                        let mut patch = HashMap::new();
                        insert_str(&mut patch, "active_page", page);
                        let _ = Self::state_changed(emitter, patch).await;
                    }
                    CommandResult::ok("")
                }
                Err(_) => CommandResult::err(err::INVALID_ARGS, "active_page must be string"),
            },
            _ => CommandResult::err(err::INVALID_ARGS, "Unsupported UI state key"),
        }
    }

    async fn handle_focus_command(
        &self,
        command: &str,
        args: &HashMap<String, Value<'_>>,
        emitter: &SignalEmitter<'_>,
    ) -> CommandResult {
        let now = clock::mono();
        let (patch, wake) = {
            let mut st = self.state.write().await;
            match command {
                "focus.toggle" => st.pomodoro.toggle(now),
                "focus.start" => st.pomodoro.start(now),
                "focus.pause" => st.pomodoro.pause(now),
                "focus.reset" => st.pomodoro.reset(),
                "focus.skip" => {
                    let _ = st.pomodoro.skip(now);
                }
                "focus.set_phase" => {
                    let Some(phase_name) = args
                        .get("phase")
                        .and_then(|v| v.downcast_ref::<&str>().ok())
                    else {
                        return CommandResult::err(err::INVALID_ARGS, "Missing phase argument");
                    };
                    let phase = match phase_name {
                        "focus" => Phase::Focus,
                        "short_break" => Phase::ShortBreak,
                        "long_break" => Phase::LongBreak,
                        _ => return CommandResult::err(err::INVALID_ARGS, "Unknown focus phase"),
                    };
                    st.pomodoro.set_phase(phase);
                }
                _ => return CommandResult::err(err::UNKNOWN_COMMAND, "Unknown focus command"),
            }
            (st.focus_patch(), st.wake.clone())
        };
        wake.notify_one();
        let _ = Self::state_changed(emitter, patch).await;
        CommandResult::ok("")
    }

    async fn handle_task_command(
        &self,
        command: &str,
        args: &HashMap<String, Value<'_>>,
        emitter: &SignalEmitter<'_>,
    ) -> CommandResult {
        let now_unix = clock::unix_now();
        let patch = {
            let mut st = self.state.write().await;
            match command {
                "task.add" => {
                    let Some(text) = args.get("text").and_then(|v| v.downcast_ref::<&str>().ok())
                    else {
                        return CommandResult::err(err::INVALID_ARGS, "Missing text argument");
                    };
                    if st.store.tasks.add(text, now_unix).is_none() {
                        return CommandResult::err(
                            err::INVALID_ARGS,
                            "Task text is blank or task list is full",
                        );
                    }
                    st.save_store();
                }
                "task.toggle" => {
                    let Some(id) = args.get("id").and_then(value_as_u64) else {
                        return CommandResult::err(err::INVALID_ARGS, "Missing numeric id");
                    };
                    if !st.store.tasks.toggle(id, now_unix) {
                        return CommandResult::err(err::INVALID_ARGS, "Task not found");
                    }
                    st.save_store();
                }
                "task.remove" => {
                    let Some(id) = args.get("id").and_then(value_as_u64) else {
                        return CommandResult::err(err::INVALID_ARGS, "Missing numeric id");
                    };
                    if !st.store.tasks.remove(id) {
                        return CommandResult::err(err::INVALID_ARGS, "Task not found");
                    }
                    st.save_store();
                }
                "task.clear_done" => {
                    if st.store.tasks.clear_done() > 0 {
                        st.save_store();
                    }
                }
                _ => return CommandResult::err(err::UNKNOWN_COMMAND, "Unknown task command"),
            }
            st.tasks_patch()
        };
        let _ = Self::state_changed(emitter, patch).await;
        CommandResult::ok("")
    }

    async fn handle_media_command(
        &self,
        command: &str,
        args: &HashMap<String, Value<'_>>,
    ) -> CommandResult {
        let tx = {
            let st = self.state.read().await;
            st.media_cmd_tx.clone()
        };
        let Some(tx) = tx else {
            return CommandResult::err(err::UNAVAILABLE, "Media service unavailable");
        };
        let cmd = match command {
            "media.play_pause" => MediaCommand::PlayPause,
            "media.next" => MediaCommand::Next,
            "media.previous" => MediaCommand::Previous,
            "media.seek" => {
                let Some(offset_s) = args.get("offset_s").and_then(value_as_i64) else {
                    return CommandResult::err(err::INVALID_ARGS, "Missing offset_s argument");
                };
                MediaCommand::Seek(offset_s.clamp(-3600, 3600) * 1_000_000)
            }
            "media.set_position" => {
                let Some(pos_s) = args.get("position_s").and_then(value_as_f64) else {
                    return CommandResult::err(err::INVALID_ARGS, "Missing position_s argument");
                };
                let pos_us = (pos_s.clamp(0.0, 86_400.0) * 1_000_000.0).round() as i64;
                MediaCommand::SetPosition(pos_us)
            }
            "media.select_player" => {
                let Some(bus) = args
                    .get("bus_name")
                    .and_then(|v| v.downcast_ref::<&str>().ok())
                else {
                    return CommandResult::err(err::INVALID_ARGS, "Missing bus_name argument");
                };
                if !bus.starts_with(crate::linux::services::mpris::MPRIS_PREFIX) {
                    return CommandResult::err(err::INVALID_ARGS, "Invalid MPRIS player name");
                }
                MediaCommand::SelectPlayer(bus.to_string())
            }
            _ => return CommandResult::err(err::UNKNOWN_COMMAND, "Unknown media command"),
        };
        if tx.send(cmd).await.is_err() {
            return CommandResult::err(err::UNAVAILABLE, "Media watcher stopped");
        }
        CommandResult::ok("")
    }

    async fn handle_system_command(
        &self,
        command: &str,
        emitter: &SignalEmitter<'_>,
    ) -> CommandResult {
        match command {
            "system.refresh" => {
                let (patch, caps_changed) = {
                    let mut st = self.state.write().await;
                    st.sys = st.sys_sampler.sample();
                    st.power = power::read_power();
                    st.audio = audio::read_volume();
                    let cpu_v = st.sys.cpu_pct as f64;
                    let gpu_v = st.sys.gpu_busy_pct.unwrap_or(0.0) as f64;
                    let mem_v = st.sys.mem_pct as f64;
                    let disk_v = st.sys.disk_rw_bps as f64;
                    let net_v = st.sys.net_rx_bps.saturating_add(st.sys.net_tx_bps) as f64;
                    let push = |q: &mut VecDeque<f64>, v: f64| {
                        if q.len() >= SYS_HISTORY_MAX {
                            q.pop_front();
                        }
                        q.push_back(v);
                    };
                    push(&mut st.sys_cpu_hist, cpu_v);
                    push(&mut st.sys_gpu_hist, gpu_v);
                    push(&mut st.sys_mem_hist, mem_v);
                    push(&mut st.sys_disk_hist, disk_v);
                    push(&mut st.sys_net_hist, net_v);
                    let gpu_avail = st.sys.gpu_available;
                    let has_bat = st.power.has_battery;
                    let prev_gpu = st.capabilities.insert("gpu".to_string(), gpu_avail);
                    let prev_bat = st.capabilities.insert("battery".to_string(), has_bat);
                    let changed = prev_gpu != Some(gpu_avail) || prev_bat != Some(has_bat);
                    let caps = changed.then(|| {
                        st.capabilities
                            .iter()
                            .map(|(k, v)| (k.clone(), *v))
                            .collect::<HashMap<String, bool>>()
                    });
                    (st.system_patch(), caps)
                };
                if let Some(c) = caps_changed {
                    let _ = Self::feature_availability_changed(emitter, c).await;
                }
                let _ = Self::state_changed(emitter, patch).await;
                CommandResult::ok("")
            }
            "bluetooth.refresh" => {
                let bt = bluetooth::query_bluez().await;
                let (patch, caps_changed) = {
                    let mut st = self.state.write().await;
                    let prev = st
                        .capabilities
                        .insert("bluetooth".to_string(), bt.available);
                    let caps = (prev != Some(bt.available)).then(|| {
                        st.capabilities
                            .iter()
                            .map(|(k, v)| (k.clone(), *v))
                            .collect::<HashMap<String, bool>>()
                    });
                    st.bluetooth = bt;
                    (st.system_patch(), caps)
                };
                if let Some(c) = caps_changed {
                    let _ = Self::feature_availability_changed(emitter, c).await;
                }
                let _ = Self::state_changed(emitter, patch).await;
                CommandResult::ok("")
            }
            _ => CommandResult::err(err::UNKNOWN_COMMAND, "Unknown system command"),
        }
    }

    async fn handle_audio_command(
        &self,
        command: &str,
        args: &HashMap<String, Value<'_>>,
        emitter: &SignalEmitter<'_>,
    ) -> CommandResult {
        if !audio::audio_control_available() {
            return CommandResult::err(err::UNAVAILABLE, "wpctl is not installed");
        }
        match command {
            "audio.refresh" => {}
            "audio.set_volume" => {
                let Some(pct) = args.get("pct").and_then(value_as_u64) else {
                    return CommandResult::err(err::INVALID_ARGS, "Missing numeric pct");
                };
                if !audio::set_volume(pct.min(100) as u8) {
                    return CommandResult::err(err::INTERNAL, "Failed to set volume");
                }
            }
            "audio.toggle_mute" => {
                if !audio::toggle_mute() {
                    return CommandResult::err(err::INTERNAL, "Failed to toggle mute");
                }
            }
            _ => return CommandResult::err(err::UNKNOWN_COMMAND, "Unknown audio command"),
        }
        let snap = audio::read_volume();
        let patch = {
            let mut st = self.state.write().await;
            st.audio = snap;
            st.system_patch()
        };
        let _ = Self::state_changed(emitter, patch).await;
        CommandResult::ok("")
    }

    async fn handle_shelf_command(
        &self,
        command: &str,
        args: &HashMap<String, Value<'_>>,
        emitter: &SignalEmitter<'_>,
    ) -> CommandResult {
        let now_unix = clock::unix_now();
        if command == "shelf.pick_files" || command == "shelf.pick_folder" {
            let pick_folder = command == "shelf.pick_folder";
            let pick_tx = {
                let st = self.state.read().await;
                st.shelf_pick_tx.clone()
            };
            let Some(tx) = pick_tx else {
                return CommandResult::err(err::UNAVAILABLE, "File picker unavailable");
            };
            let _ = std::thread::Builder::new()
                .name("cutie-shelf-pick".into())
                .spawn(move || {
                    let mut cmd = std::process::Command::new("zenity");
                    cmd.arg("--file-selection")
                        .arg("--multiple")
                        .arg("--separator=\n");
                    if pick_folder {
                        cmd.arg("--directory")
                            .arg("--title=Add folders to Cutie Shelf");
                    } else {
                        cmd.arg("--title=Add files to Cutie Shelf");
                    }
                    let Ok(out) = cmd.output() else {
                        return;
                    };
                    if !out.status.success() {
                        return;
                    }
                    let paths: Vec<String> = String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !paths.is_empty() {
                        let _ = tx.blocking_send(paths);
                    }
                });
            return CommandResult::ok("");
        }
        if command == "shelf.pick_app" {
            let pick_tx = {
                let st = self.state.read().await;
                st.shelf_pick_tx.clone()
            };
            let Some(tx) = pick_tx else {
                return CommandResult::err(err::UNAVAILABLE, "App picker unavailable");
            };
            let _ = std::thread::Builder::new()
                .name("cutie-shelf-app-pick".into())
                .spawn(move || {
                    let apps = collect_desktop_apps();
                    if apps.is_empty() {
                        return;
                    }
                    let mut cmd = std::process::Command::new("zenity");
                    cmd.args([
                        "--list",
                        "--multiple",
                        "--separator=\n",
                        "--print-column=1",
                        "--hide-column=1",
                        "--width=480",
                        "--height=480",
                        "--title=Add applications to Cutie Shelf",
                        "--column=Path",
                        "--column=Application",
                        "--",
                    ]);
                    for (path, name) in apps {
                        cmd.arg(path).arg(name);
                    }
                    let Ok(out) = cmd.output() else {
                        return;
                    };
                    if !out.status.success() {
                        return;
                    }
                    let paths: Vec<String> = String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !paths.is_empty() {
                        let _ = tx.blocking_send(paths);
                    }
                });
            return CommandResult::ok("");
        }

        let (patch, sync_tx) = {
            let mut st = self.state.write().await;
            match command {
                "shelf.add" => {
                    let Some(path) = args.get("path").and_then(|v| v.downcast_ref::<&str>().ok())
                    else {
                        return CommandResult::err(err::INVALID_ARGS, "Missing path argument");
                    };
                    if path.contains('\0') || !Path::new(path).is_absolute() {
                        return CommandResult::err(err::INVALID_ARGS, "Path must be absolute");
                    }
                    if !Path::new(path).exists() {
                        return CommandResult::err(err::INVALID_ARGS, "Path does not exist");
                    }
                    if st.store.shelf.add_paths(&[path], now_unix) > 0 {
                        st.save_store();
                    }
                }
                "shelf.add_text" => {
                    let Some(raw) = args.get("text").and_then(|v| v.downcast_ref::<&str>().ok())
                    else {
                        return CommandResult::err(err::INVALID_ARGS, "Missing text argument");
                    };
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        return CommandResult::err(err::INVALID_ARGS, "Clipboard is empty");
                    }
                    let mut added = false;
                    // Support pasted file:// URI lists or existing absolute paths.
                    for line in trimmed.lines() {
                        let item = line.trim();
                        let decoded = item
                            .strip_prefix("file://")
                            .and_then(crate::linux::services::lyrics::percent_decode)
                            .unwrap_or_else(|| item.to_string());
                        if Path::new(&decoded).is_absolute() && Path::new(&decoded).exists() {
                            if st.store.shelf.add_paths(&[decoded.as_str()], now_unix) > 0 {
                                added = true;
                            }
                        }
                    }
                    if !added {
                        let notes_dir = paths::data_dir().join("shelf-notes");
                        if std::fs::create_dir_all(&notes_dir).is_ok() {
                            let file_path = notes_dir.join(format!("note-{now_unix}.txt"));
                            if std::fs::write(&file_path, trimmed).is_ok() {
                                if let Some(s) = file_path.to_str() {
                                    st.store.shelf.add_paths(&[s], now_unix);
                                    added = true;
                                }
                            }
                        }
                    }
                    if added {
                        st.save_store();
                    }
                }
                "shelf.remove" => {
                    let Some(path) = args.get("path").and_then(|v| v.downcast_ref::<&str>().ok())
                    else {
                        return CommandResult::err(err::INVALID_ARGS, "Missing path argument");
                    };
                    if st.store.shelf.remove(path) {
                        st.save_store();
                    }
                }
                "shelf.clear" => {
                    st.store.shelf.clear();
                    st.save_store();
                }
                _ => return CommandResult::err(err::UNKNOWN_COMMAND, "Unknown shelf command"),
            }
            (st.shelf_patch(), st.pd_cmd_tx.clone())
        };
        if let Some(tx) = sync_tx {
            let _ = tx.try_send(PhoneDropCmd::SyncOffer);
        }
        let _ = Self::state_changed(emitter, patch).await;
        CommandResult::ok("")
    }

    async fn handle_phonedrop_command(
        &self,
        command: &str,
        args: &HashMap<String, Value<'_>>,
    ) -> CommandResult {
        let tx = {
            let st = self.state.read().await;
            st.pd_cmd_tx.clone()
        };
        let Some(tx) = tx else {
            return CommandResult::err(err::UNAVAILABLE, "Phone Drop unavailable");
        };
        let cmd = match command {
            "phonedrop.start" => PhoneDropCmd::Start,
            "phonedrop.stop" => PhoneDropCmd::Stop,
            "phonedrop.accept" | "phonedrop.decline" => {
                let Some(id) = args.get("id").and_then(value_as_u64) else {
                    return CommandResult::err(err::INVALID_ARGS, "Missing numeric id");
                };
                PhoneDropCmd::Answer {
                    id,
                    accept: command == "phonedrop.accept",
                }
            }
            _ => return CommandResult::err(err::UNKNOWN_COMMAND, "Unknown phonedrop command"),
        };
        if tx.send(cmd).await.is_err() {
            return CommandResult::err(err::UNAVAILABLE, "Phone Drop task stopped");
        }
        CommandResult::ok("")
    }

    async fn handle_caffeine_command(
        &self,
        command: &str,
        args: &HashMap<String, Value<'_>>,
        emitter: &SignalEmitter<'_>,
    ) -> CommandResult {
        let now_m = local_minute(&clock::local_now());
        let patch = {
            let mut st = self.state.write().await;
            match command {
                "caffeine.add" => {
                    let kind = Kind::Espresso;
                    let bean = Bean::Arabica;
                    let amount = args
                        .get("amount")
                        .and_then(value_as_u64)
                        .unwrap_or(kind.default_amount() as u64)
                        .clamp(1, 6) as u8;
                    st.store.caffeine.add(Drink {
                        id: 0,
                        kind,
                        name: String::new(),
                        amount,
                        bean: Some(bean),
                        at: now_m,
                        mg: kind.mg(amount, bean),
                    });
                    st.store.caffeine.tidy(now_m);
                    st.save_store();
                }
                "caffeine.remove" => {
                    let Some(id) = args.get("id").and_then(value_as_u64) else {
                        return CommandResult::err(err::INVALID_ARGS, "Missing numeric id");
                    };
                    if st.store.caffeine.remove(id as u32) {
                        st.save_store();
                    }
                }
                "caffeine.clear" => {
                    st.store.caffeine.drinks.clear();
                    st.save_store();
                }
                _ => return CommandResult::err(err::UNKNOWN_COMMAND, "Unknown caffeine command"),
            }
            st.caffeine_patch()
        };
        let _ = Self::state_changed(emitter, patch).await;
        CommandResult::ok("")
    }

    async fn handle_settings_command(
        &self,
        command: &str,
        args: &HashMap<String, Value<'_>>,
        emitter: &SignalEmitter<'_>,
    ) -> CommandResult {
        match command {
            "settings.set_use_24h" => {
                let Some(val) = args
                    .get("use_24h")
                    .and_then(|v| v.downcast_ref::<bool>().ok())
                else {
                    return CommandResult::err(err::INVALID_ARGS, "Missing boolean use_24h");
                };
                let patch = {
                    let mut st = self.state.write().await;
                    st.settings.use_24h = val;
                    st.save_settings();
                    let mut p = st.clock_patch();
                    p.extend(st.focus_patch());
                    p
                };
                let _ = Self::state_changed(emitter, patch).await;
                CommandResult::ok("")
            }
            "settings.update" => {
                if args.is_empty() {
                    return CommandResult::err(err::INVALID_ARGS, "No settings supplied");
                }
                let (patch, wake, notify_focus) = {
                    let mut st = self.state.write().await;
                    let mut scope = SettingScope::default();
                    let backup = st.settings.clone();
                    let backup_cfg = st.pomodoro.cfg.clone();
                    for (k, v) in args {
                        if let Err(res) = apply_setting_entry(&mut st, k, v, &mut scope) {
                            st.settings = backup;
                            st.pomodoro.cfg = backup_cfg;
                            return res;
                        }
                    }
                    st.save_settings();
                    let mut p = st.settings_patch();
                    if scope.clock {
                        p.extend(st.clock_patch());
                    }
                    if scope.focus {
                        p.extend(st.focus_patch());
                    }
                    if scope.caffeine {
                        p.extend(st.caffeine_patch());
                    }
                    (p, st.wake.clone(), scope.focus || scope.lyrics)
                };
                if notify_focus {
                    wake.notify_one();
                }
                let _ = Self::state_changed(emitter, patch).await;
                CommandResult::ok("")
            }
            "settings.set_autostart" => {
                let Some(enabled) = args
                    .get("enabled")
                    .and_then(|v| v.downcast_ref::<bool>().ok())
                else {
                    return CommandResult::err(err::INVALID_ARGS, "Missing boolean enabled");
                };
                if let Err(e) = autostart::set_enabled(enabled) {
                    return CommandResult::err(
                        err::INTERNAL,
                        format!("Failed to update autostart: {e}"),
                    );
                }
                let mut patch = HashMap::new();
                insert_bool(&mut patch, "autostart", autostart::is_enabled());
                let _ = Self::state_changed(emitter, patch).await;
                CommandResult::ok("")
            }
            "settings.check_update" => {
                let res = tokio::task::spawn_blocking(update::check_latest_release)
                    .await
                    .unwrap_or_else(|_| Err("Update check failed".to_string()));
                match res {
                    Ok(status) => {
                        let patch = {
                            let mut st = self.state.write().await;
                            st.update_available = status.available;
                            st.update_version = if status.available {
                                status.latest_version.clone()
                            } else {
                                String::new()
                            };
                            st.update_url = if status.available {
                                status.release_url.clone()
                            } else {
                                String::new()
                            };
                            st.update_status = status.message.clone();
                            let mut p = st.update_patch();
                            if status.available && !st.session_locked {
                                st.hud_seq = st.hud_seq.wrapping_add(1);
                                st.hud_kind = "update".to_string();
                                st.hud_title = "Update available".to_string();
                                st.hud_subtitle = format!("v{} on GitHub", status.latest_version);
                                st.hud_pct = -1;
                                st.hud_muted = false;
                                st.hud_on_ac = false;
                                p.extend(st.hud_patch());
                            }
                            p
                        };
                        let _ = Self::state_changed(emitter, patch).await;
                        CommandResult::ok(status.message)
                    }
                    Err(msg) => {
                        let patch = {
                            let mut st = self.state.write().await;
                            st.update_status = msg.clone();
                            st.update_patch()
                        };
                        let _ = Self::state_changed(emitter, patch).await;
                        CommandResult::err(err::UNAVAILABLE, msg)
                    }
                }
            }
            "settings.open_update" => {
                let url = {
                    let st = self.state.read().await;
                    if update::is_allowed_release_url(&st.update_url) {
                        st.update_url.clone()
                    } else {
                        update::RELEASES_PAGE_URL.to_string()
                    }
                };
                let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
                CommandResult::ok("")
            }
            "settings.open_config" => {
                let _ = paths::ensure_dirs();
                let path = paths::settings_path();
                if !path.exists() {
                    let st = self.state.read().await;
                    st.save_settings();
                }
                let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
                CommandResult::ok("")
            }
            "settings.open_data" => {
                let _ = paths::ensure_dirs();
                let path = paths::data_dir();
                let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
                CommandResult::ok("")
            }
            _ => CommandResult::err(err::UNKNOWN_COMMAND, "Unknown settings command"),
        }
    }

    async fn dispatch_command(
        &self,
        command: &str,
        args: &HashMap<String, Value<'_>>,
        emitter: &SignalEmitter<'_>,
    ) -> CommandResult {
        if let Err(res) = validate_command_name(command) {
            return res;
        }
        if let Err(res) = validate_arg_keys(args.len(), args.keys().map(String::as_str)) {
            return res;
        }
        for value in args.values() {
            if let Ok(s) = value.downcast_ref::<&str>() {
                if let Err(res) = validate_string_len(s) {
                    return res;
                }
            }
        }

        if command.starts_with("focus.") {
            return self.handle_focus_command(command, args, emitter).await;
        }
        if command.starts_with("task.") {
            return self.handle_task_command(command, args, emitter).await;
        }
        if command.starts_with("media.") {
            return self.handle_media_command(command, args).await;
        }
        if command.starts_with("system.") || command.starts_with("bluetooth.") {
            return self.handle_system_command(command, emitter).await;
        }
        if command.starts_with("audio.") {
            return self.handle_audio_command(command, args, emitter).await;
        }
        if command.starts_with("shelf.") && command != "shelf.open" {
            return self.handle_shelf_command(command, args, emitter).await;
        }
        if command.starts_with("phonedrop.") {
            return self.handle_phonedrop_command(command, args).await;
        }
        if command.starts_with("caffeine.") {
            return self.handle_caffeine_command(command, args, emitter).await;
        }
        if command.starts_with("settings.") {
            return self.handle_settings_command(command, args, emitter).await;
        }
        if command == "shelf.open" {
            let Some(path) = args.get("path").and_then(|v| v.downcast_ref::<&str>().ok()) else {
                return CommandResult::err(err::INVALID_ARGS, "Missing path argument");
            };
            let allowed = {
                let st = self.state.read().await;
                st.store.shelf.items.iter().any(|it| it.path == path)
            };
            let path_obj = Path::new(path);
            if !allowed || !path_obj.exists() {
                return CommandResult::err(err::INVALID_ARGS, "Path is not on shelf");
            }
            if path_obj
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("desktop"))
            {
                if std::process::Command::new("gio")
                    .arg("launch")
                    .arg(path)
                    .spawn()
                    .is_ok()
                {
                    return CommandResult::ok("");
                }
            }
            let _ = std::process::Command::new("xdg-open").arg(path).spawn();
            return CommandResult::ok("");
        }

        match command {
            "ping" => CommandResult::ok("pong"),
            "quit" => {
                log::info!("D-Bus quit command accepted");
                let _ = self.quit_tx.send(true);
                CommandResult::ok("stopping")
            }
            "set_expanded" => match args.get("expanded") {
                Some(v) => self.apply_ui_state("expanded", v, emitter).await,
                None => CommandResult::err(err::INVALID_ARGS, "Missing expanded argument"),
            },
            "set_active_page" => match args.get("page") {
                Some(v) => self.apply_ui_state("active_page", v, emitter).await,
                None => CommandResult::err(err::INVALID_ARGS, "Missing page argument"),
            },
            other => {
                log::debug!("Rejected unknown D-Bus command: {other}");
                CommandResult::err(err::UNKNOWN_COMMAND, "Unknown command")
            }
        }
    }
}

#[interface(name = "com.oyenza.Cutie1")]
impl CutieService {
    async fn get_protocol_version(&self) -> (u32, u32) {
        (PROTOCOL_MAJOR, PROTOCOL_MINOR)
    }

    async fn get_snapshot(&self) -> HashMap<String, OwnedValue> {
        self.state.read().await.snapshot()
    }

    async fn get_capabilities(&self) -> HashMap<String, bool> {
        self.state
            .read()
            .await
            .capabilities
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    }

    async fn execute_command(
        &self,
        command: String,
        args: HashMap<String, Value<'_>>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> (bool, String, String) {
        self.dispatch_command(&command, &args, &emitter)
            .await
            .into_tuple()
    }

    async fn set_ui_state(
        &self,
        key: String,
        value: Value<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> (bool, String, String) {
        if let Err(res) = validate_arg_keys(1, [key.as_str()]) {
            return res.into_tuple();
        }
        self.apply_ui_state(&key, &value, &emitter)
            .await
            .into_tuple()
    }

    #[zbus(signal)]
    pub async fn state_changed(
        emitter: &SignalEmitter<'_>,
        patch: HashMap<String, OwnedValue>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    pub async fn backend_status(
        emitter: &SignalEmitter<'_>,
        status: &str,
        message: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    pub async fn feature_availability_changed(
        emitter: &SignalEmitter<'_>,
        features: HashMap<String, bool>,
    ) -> zbus::Result<()>;

    #[zbus(property)]
    async fn protocol_major(&self) -> u32 {
        PROTOCOL_MAJOR
    }

    #[zbus(property)]
    async fn protocol_minor(&self) -> u32 {
        PROTOCOL_MINOR
    }

    #[zbus(property)]
    async fn app_version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_string()
    }

    #[zbus(property)]
    async fn status(&self) -> String {
        self.state.read().await.status.clone()
    }

    #[zbus(property)]
    async fn current_activity(&self) -> String {
        self.state.read().await.current_activity().to_string()
    }

    #[zbus(property)]
    async fn is_expanded(&self) -> bool {
        self.state.read().await.expanded
    }

    #[zbus(property)]
    async fn active_page(&self) -> String {
        self.state.read().await.active_page.clone()
    }
}

/// Start the session D-Bus service and export `com.oyenza.Cutie1`.
pub async fn start_service(
    state: Arc<RwLock<BackendState>>,
    quit_tx: watch::Sender<bool>,
) -> ZbusResult<Connection> {
    let conn = Connection::session().await?;
    let service = CutieService::new(state, quit_tx);
    conn.object_server().at(OBJECT_PATH, service).await?;
    conn.request_name(BUS_NAME).await?;

    if let Ok(iface) = conn
        .object_server()
        .interface::<_, CutieService>(OBJECT_PATH)
        .await
    {
        let _ = CutieService::backend_status(iface.signal_emitter(), "ready", "").await;
    }

    log::info!(
        "D-Bus service exported: bus={BUS_NAME} path={OBJECT_PATH} iface={}",
        protocol::INTERFACE_NAME
    );
    Ok(conn)
}

/// Emit a partial state update signal to connected extensions.
pub async fn emit_patch(conn: &Connection, patch: HashMap<String, OwnedValue>) {
    if patch.is_empty() {
        return;
    }
    if let Ok(iface) = conn
        .object_server()
        .interface::<_, CutieService>(OBJECT_PATH)
        .await
    {
        let _ = CutieService::state_changed(iface.signal_emitter(), patch).await;
    }
}

/// Broadcast a graceful shutdown status before releasing the bus name.
pub async fn announce_stopping(conn: &Connection) {
    if let Ok(iface) = conn
        .object_server()
        .interface::<_, CutieService>(OBJECT_PATH)
        .await
    {
        let _ = CutieService::backend_status(iface.signal_emitter(), "stopping", "shutdown").await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn snapshot_contains_required_core_and_service_fields() {
        let st = BackendState::new(
            Settings::default(),
            Store::default(),
            false,
            Arc::new(Notify::new()),
        );
        let snap = st.snapshot();

        for key in [
            "protocol_major",
            "protocol_minor",
            "app_version",
            "status",
            "activity",
            "expanded",
            "active_page",
            "clock_text",
            "date_text",
            "focus_phase",
            "focus_text",
            "tasks_open",
            "tasks_items",
            "media_status",
            "media_players",
            "sys_cpu_text",
            "sys_mem_text",
            "power_has_battery",
            "audio_available",
            "bt_available",
            "clipboard_enabled",
            "shelf_items",
            "caffeine_in_body_mg",
            "expanded_width",
            "hide_in_fullscreen",
            "monitor",
            "island_monitor",
            "island_x",
            "lyrics",
            "lyrics_pronunciation",
            "lyrics_offset_ms",
            "show_media_activity",
            "hud_volume",
            "hud_power",
            "hud_bluetooth",
            "sounds",
            "autostart",
            "remember_page",
            "start_page",
            "hidden_tabs",
            "focus_cfg_focus_min",
            "focus_auto_breaks",
            "caffeine_bedtime_min",
            "caffeine_half_life",
            "caffeine_day_limit_mg",
        ] {
            assert!(snap.contains_key(key), "snapshot missing key {key}");
        }
    }

    #[test]
    fn settings_update_validates_and_clamps_values() {
        let mut st = BackendState::new(
            Settings::default(),
            Store::default(),
            false,
            Arc::new(Notify::new()),
        );
        let mut scope = SettingScope::default();

        apply_setting_entry(&mut st, "expanded_width", &Value::from(1500i64), &mut scope).unwrap();
        assert_eq!(st.settings.expanded_width, 900.0);

        apply_setting_entry(
            &mut st,
            "lyrics_offset_ms",
            &Value::from(-9000i64),
            &mut scope,
        )
        .unwrap();
        assert_eq!(st.settings.lyrics_offset_ms, -5000);

        apply_setting_entry(
            &mut st,
            "focus_cfg_focus_min",
            &Value::from(45u64),
            &mut scope,
        )
        .unwrap();
        assert_eq!(st.settings.pomodoro.focus_min, 45);
        assert_eq!(st.pomodoro.cfg.focus_min, 45);
        assert!(scope.focus);

        apply_setting_entry(
            &mut st,
            "caffeine_day_limit_mg",
            &Value::from(9999u64),
            &mut scope,
        )
        .unwrap();
        assert_eq!(st.settings.caffeine.day_limit_mg, 2000);
        assert!(scope.caffeine);

        let tabs = Value::from(vec!["today", "shelf", "today"]);
        apply_setting_entry(&mut st, "hidden_tabs", &tabs, &mut scope).unwrap();
        assert_eq!(st.settings.hidden_tabs, vec!["today", "shelf"]);

        assert!(
            apply_setting_entry(&mut st, "unknown_key", &Value::from(true), &mut scope).is_err()
        );
        assert!(apply_setting_entry(
            &mut st,
            "start_page",
            &Value::from("invalid_page"),
            &mut scope
        )
        .is_err());
        assert!(apply_setting_entry(&mut st, "theme", &Value::from("neon"), &mut scope).is_err());

        apply_setting_entry(&mut st, "monitor", &Value::from("cursor"), &mut scope).unwrap();
        assert_eq!(st.settings.monitor, MonitorChoice::Cursor);
        apply_setting_entry(
            &mut st,
            "island_monitor",
            &Value::from("2880,540"),
            &mut scope,
        )
        .unwrap();
        assert_eq!(st.settings.island_monitor, Some([2880, 540]));
        apply_setting_entry(&mut st, "island_monitor", &Value::from(""), &mut scope).unwrap();
        assert_eq!(st.settings.island_monitor, None);
        assert!(
            apply_setting_entry(&mut st, "island_monitor", &Value::from("bad"), &mut scope)
                .is_err()
        );

        apply_setting_entry(&mut st, "island_x", &Value::from(1.8f64), &mut scope).unwrap();
        assert_eq!(st.settings.island_x, Some(1.0));
        apply_setting_entry(&mut st, "island_x", &Value::from(-0.25f64), &mut scope).unwrap();
        assert_eq!(st.settings.island_x, Some(0.0));
    }

    #[tokio::test]
    async fn capabilities_report_core_and_service_availability() {
        let caps = initial_capabilities();
        for k in [
            "clock", "focus", "tasks", "media", "lyrics", "system", "shelf", "caffeine",
        ] {
            assert_eq!(caps.get(k), Some(&true), "expected {k} available");
        }
        assert_eq!(caps.get("clipboard"), Some(&false));
        assert_eq!(caps.get("phonedrop"), Some(&true));
    }

    #[test]
    fn parses_desktop_entries_and_validates_icon_refs() {
        let sample = "\
[Desktop Entry]
Type=Application
Name=Files
Name[fr]=Fichiers
Icon=org.gnome.Nautilus
NoDisplay=false
[Desktop Action new-window]
Name=New Window
";
        let entry = parse_desktop_entry_text(sample).unwrap();
        assert!(entry.is_application);
        assert!(!entry.hidden);
        assert_eq!(entry.name, "Files");
        assert_eq!(entry.icon, "org.gnome.Nautilus");

        let hidden = "[Desktop Entry]\nType=Application\nName=Helper\nNoDisplay=true\n";
        assert!(parse_desktop_entry_text(hidden).unwrap().hidden);

        assert!(is_safe_icon_ref("brave-browser"));
        assert!(is_safe_icon_ref("org.gnome.Nautilus"));
        assert!(!is_safe_icon_ref("bad icon; rm -rf /"));
        assert!(!is_safe_icon_ref(""));
    }
}
