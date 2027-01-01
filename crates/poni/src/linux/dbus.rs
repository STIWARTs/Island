//! Session D-Bus service for the Cutie Linux backend (`com.oyenza.Cutie1`).

use crate::linux::clock;
use crate::linux::protocol::{
    self, err, initial_capabilities, is_valid_page, validate_arg_keys, validate_command_name,
    validate_string_len, CommandResult, BUS_NAME, OBJECT_PATH, PROTOCOL_MAJOR, PROTOCOL_MINOR,
};
use poni_core::datetime::{fmt_clock, fmt_date_short};
use poni_core::settings::Settings;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use tokio::sync::{watch, RwLock};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{interface, Connection, Result as ZbusResult};

/// Internal backend state mirrored over D-Bus.
#[derive(Debug, Clone)]
pub struct BackendState {
    pub status: String,
    pub activity: String,
    pub expanded: bool,
    pub active_page: String,
    pub use_24h: bool,
    pub theme: String,
    pub idle_style: String,
    pub hover_delay_ms: u32,
    pub collapse_delay_ms: u32,
    pub session_locked: bool,
    pub display_off: bool,
    pub battery_saver: bool,
    pub capabilities: BTreeMap<String, bool>,
}

impl BackendState {
    pub fn from_settings(settings: &Settings) -> Self {
        let theme = format!("{:?}", settings.theme).to_lowercase();
        let idle_style = format!("{:?}", settings.idle_style).to_lowercase();
        Self {
            status: "ready".to_string(),
            activity: "idle".to_string(),
            expanded: false,
            active_page: "clock".to_string(),
            use_24h: settings.use_24h,
            theme,
            idle_style,
            hover_delay_ms: settings.hover_delay_ms,
            collapse_delay_ms: settings.collapse_delay_ms,
            session_locked: false,
            display_off: false,
            battery_saver: false,
            capabilities: initial_capabilities(),
        }
    }

    pub fn snapshot(&self) -> HashMap<String, OwnedValue> {
        let now = clock::local_now();
        let mut map = HashMap::new();
        insert_u32(&mut map, "protocol_major", PROTOCOL_MAJOR);
        insert_u32(&mut map, "protocol_minor", PROTOCOL_MINOR);
        insert_str(&mut map, "app_version", env!("CARGO_PKG_VERSION"));
        insert_str(&mut map, "status", &self.status);
        insert_str(&mut map, "activity", &self.activity);
        insert_bool(&mut map, "expanded", self.expanded);
        insert_str(&mut map, "active_page", &self.active_page);
        insert_str(&mut map, "clock_text", &fmt_clock(&now, self.use_24h));
        insert_str(&mut map, "date_text", &fmt_date_short(&now));
        insert_bool(&mut map, "use_24h", self.use_24h);
        insert_str(&mut map, "theme", &self.theme);
        insert_str(&mut map, "idle_style", &self.idle_style);
        insert_u32(&mut map, "hover_delay_ms", self.hover_delay_ms);
        insert_u32(&mut map, "collapse_delay_ms", self.collapse_delay_ms);
        insert_bool(&mut map, "session_locked", self.session_locked);
        insert_bool(&mut map, "display_off", self.display_off);
        insert_bool(&mut map, "battery_saver", self.battery_saver);
        insert_bool(
            &mut map,
            "paused_for_power",
            self.session_locked || self.display_off || self.battery_saver,
        );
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
        self.state.read().await.activity.clone()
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
    async fn snapshot_contains_required_fields() {
        let settings = Settings::default();
        let st = BackendState::from_settings(&settings);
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
            "use_24h",
            "theme",
            "idle_style",
            "hover_delay_ms",
            "collapse_delay_ms",
            "paused_for_power",
        ] {
            assert!(snap.contains_key(key), "snapshot missing key {key}");
        }
    }

    #[tokio::test]
    async fn capabilities_report_clock_available() {
        let caps = initial_capabilities();
        assert_eq!(caps.get("clock"), Some(&true));
        assert_eq!(caps.get("gpu"), Some(&false));
    }
}
