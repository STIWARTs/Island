//! Session D-Bus service for the Cutie Linux backend (`com.oyenza.Cutie1`).

use crate::linux::protocol::{
    self, err, initial_capabilities, is_valid_page, validate_arg_keys, validate_command_name,
    validate_string_len, CommandResult, BUS_NAME, OBJECT_PATH, PROTOCOL_MAJOR, PROTOCOL_MINOR,
};
use crate::linux::services::audio::{self, AudioSnapshot};
use crate::linux::services::bluetooth::{self, BluetoothSnapshot};
use crate::linux::services::clipboard;
use crate::linux::services::mpris::{MediaCommand, MediaSnapshot};
use crate::linux::services::power::{self, PowerSnapshot};
use crate::linux::services::system::{SystemSampler, SystemSnapshot};
use crate::linux::{clock, paths};
use poni_core::caffeine::{day_start, local_minute, Bean, Drink, Kind};
use poni_core::datetime::{fmt_clock, fmt_countdown, fmt_date_short};
use poni_core::pomodoro::{Phase, Pomodoro};
use poni_core::settings::Settings;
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
    pub sys_mem_hist: VecDeque<f64>,
    pub session_locked: bool,
    pub display_off: bool,
    pub battery_saver: bool,
    pub capabilities: BTreeMap<String, bool>,
    pub media_cmd_tx: Option<mpsc::Sender<MediaCommand>>,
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
            sys_mem_hist: VecDeque::with_capacity(SYS_HISTORY_MAX),
            session_locked: false,
            display_off: false,
            battery_saver: false,
            capabilities: caps,
            media_cmd_tx: None,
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
        if let Ok(val) = OwnedValue::try_from(Value::from(self.media.players.clone())) {
            map.insert("media_players".to_string(), val);
        }
        map
    }

    pub fn system_patch(&self) -> HashMap<String, OwnedValue> {
        let mut map = HashMap::new();
        insert_f64(&mut map, "sys_cpu_pct", self.sys.cpu_pct as f64);
        insert_str(&mut map, "sys_cpu_text", &self.sys.cpu_text);
        insert_f64(&mut map, "sys_mem_pct", self.sys.mem_pct as f64);
        insert_str(&mut map, "sys_mem_text", &self.sys.mem_text);
        insert_f64(&mut map, "sys_disk_pct", self.sys.disk_pct as f64);
        insert_str(&mut map, "sys_disk_text", &self.sys.disk_text);
        insert_str(&mut map, "sys_uptime_text", &self.sys.uptime_text);
        insert_bool(&mut map, "sys_gpu_available", self.sys.gpu_available);
        insert_f64(
            &mut map,
            "sys_gpu_pct",
            self.sys.gpu_busy_pct.unwrap_or(0.0) as f64,
        );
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
        let mem_h: Vec<f64> = self.sys_mem_hist.iter().copied().collect();
        if let Ok(val) = OwnedValue::try_from(Value::from(cpu_h)) {
            map.insert("sys_cpu_history".to_string(), val);
        }
        if let Ok(val) = OwnedValue::try_from(Value::from(mem_h)) {
            map.insert("sys_mem_history".to_string(), val);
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
                insert_str(&mut row, "path", &it.path);
                insert_str(&mut row, "name", &shelf::display_name(&it.path));
                insert_str(&mut row, "ext", &shelf::extension(&it.path));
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

    pub fn snapshot(&self) -> HashMap<String, OwnedValue> {
        let theme = format!("{:?}", self.settings.theme).to_lowercase();
        let idle_style = format!("{:?}", self.settings.idle_style).to_lowercase();
        let mut map = HashMap::new();
        insert_u32(&mut map, "protocol_major", PROTOCOL_MAJOR);
        insert_u32(&mut map, "protocol_minor", PROTOCOL_MINOR);
        insert_str(&mut map, "app_version", env!("CARGO_PKG_VERSION"));
        insert_str(&mut map, "status", &self.status);
        insert_str(&mut map, "activity", self.current_activity());
        insert_bool(&mut map, "expanded", self.expanded);
        insert_str(&mut map, "active_page", &self.active_page);
        insert_str(&mut map, "theme", &theme);
        insert_str(&mut map, "idle_style", &idle_style);
        insert_u32(&mut map, "hover_delay_ms", self.settings.hover_delay_ms);
        insert_u32(
            &mut map,
            "collapse_delay_ms",
            self.settings.collapse_delay_ms,
        );
        map.extend(self.power_state_patch());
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
                    let changed = {
                        let mut st = self.state.write().await;
                        let prev = st.expanded;
                        st.expanded = expanded;
                        prev != expanded
                    };
                    if changed {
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
                    let changed = {
                        let mut st = self.state.write().await;
                        let prev = st.active_page.clone();
                        st.active_page = page.to_string();
                        prev != page
                    };
                    if changed {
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
                MediaCommand::Seek(offset_s.clamp(-600, 600) * 1_000_000)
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
                    let mem_v = st.sys.mem_pct as f64;
                    if st.sys_cpu_hist.len() >= SYS_HISTORY_MAX {
                        st.sys_cpu_hist.pop_front();
                    }
                    st.sys_cpu_hist.push_back(cpu_v);
                    if st.sys_mem_hist.len() >= SYS_HISTORY_MAX {
                        st.sys_mem_hist.pop_front();
                    }
                    st.sys_mem_hist.push_back(mem_v);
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
        let patch = {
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
            st.shelf_patch()
        };
        let _ = Self::state_changed(emitter, patch).await;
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
        if command.starts_with("shelf.") {
            return self.handle_shelf_command(command, args, emitter).await;
        }
        if command.starts_with("caffeine.") {
            return self.handle_caffeine_command(command, args, emitter).await;
        }
        if command == "settings.set_use_24h" {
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
            return CommandResult::ok("");
        }
        if command == "shelf.open" {
            let Some(path) = args.get("path").and_then(|v| v.downcast_ref::<&str>().ok()) else {
                return CommandResult::err(err::INVALID_ARGS, "Missing path argument");
            };
            let allowed = {
                let st = self.state.read().await;
                st.store.shelf.items.iter().any(|it| it.path == path)
            };
            if !allowed || !Path::new(path).exists() {
                return CommandResult::err(err::INVALID_ARGS, "Path is not on shelf");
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
        ] {
            assert!(snap.contains_key(key), "snapshot missing key {key}");
        }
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
        assert_eq!(caps.get("phonedrop"), Some(&false));
    }
}
