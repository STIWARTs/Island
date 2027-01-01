//! Session D-Bus service for the Cutie Linux backend (`com.oyenza.Cutie1`).

use crate::linux::protocol::{
    self, err, initial_capabilities, is_valid_page, validate_arg_keys, validate_command_name,
    validate_string_len, CommandResult, BUS_NAME, OBJECT_PATH, PROTOCOL_MAJOR, PROTOCOL_MINOR,
};
use crate::linux::services::mpris::{MediaCommand, MediaSnapshot};
use crate::linux::{clock, paths};
use poni_core::datetime::{fmt_clock, fmt_countdown, fmt_date_short};
use poni_core::pomodoro::{Phase, Pomodoro};
use poni_core::settings::Settings;
use poni_core::store::{save_json_atomic, Store};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use tokio::sync::{mpsc, watch, Notify, RwLock};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{interface, Connection, Result as ZbusResult};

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
        Self {
            status: "ready".to_string(),
            expanded: false,
            active_page: "clock".to_string(),
            settings,
            store,
            store_writable,
            pomodoro,
            media: MediaSnapshot::default(),
            session_locked: false,
            display_off: false,
            battery_saver: false,
            capabilities: initial_capabilities(),
            media_cmd_tx: None,
            wake,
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

    pub fn save_store(&self) {
        if !self.store_writable {
            log::warn!("Skipping data.json save because loaded file was unreadable");
            return;
        }
        if let Err(e) = save_json_atomic(&paths::store_path(), &self.store) {
            log::error!("Failed to save data.json: {e}");
        }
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
        if let Ok(val) = OwnedValue::try_from(Value::from(self.media.players.clone())) {
            map.insert("media_players".to_string(), val);
        }
        map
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
        insert_bool(&mut map, "session_locked", self.session_locked);
        insert_bool(&mut map, "display_off", self.display_off);
        insert_bool(&mut map, "battery_saver", self.battery_saver);
        insert_bool(
            &mut map,
            "paused_for_power",
            self.session_locked || self.display_off || self.battery_saver,
        );
        map.extend(self.clock_patch());
        map.extend(self.focus_patch());
        map.extend(self.tasks_patch());
        map.extend(self.media_patch());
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
                    let removed = st.store.tasks.clear_done();
                    if removed > 0 {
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
                let clamped = offset_s.clamp(-600, 600);
                MediaCommand::Seek(clamped * 1_000_000)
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
    async fn snapshot_contains_required_core_fields() {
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
        ] {
            assert!(snap.contains_key(key), "snapshot missing key {key}");
        }
    }

    #[tokio::test]
    async fn capabilities_report_core_features_available() {
        let caps = initial_capabilities();
        for k in ["clock", "focus", "tasks", "media", "lyrics"] {
            assert_eq!(caps.get(k), Some(&true), "expected {k} available");
        }
        assert_eq!(caps.get("gpu"), Some(&false));
    }
}
