//! D-Bus service implementation for Cutie Linux backend.
//!
//! Provides com.oyenza.Cutie1 interface on the session bus.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use zbus::{fdo, interface, Connection, Result};

const BUS_NAME: &str = "com.oyenza.Cutie";
const OBJECT_PATH: &str = "/com/oyenza/Cutie";

/// Cutie D-Bus service state
pub struct CutieService {
    state: Arc<RwLock<ServiceState>>,
}

#[derive(Default)]
struct ServiceState {
    is_running: bool,
    current_activity: String,
    is_expanded: bool,
    // Will be expanded in Phase 4
}

impl CutieService {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(ServiceState {
                is_running: true,
                current_activity: "idle".to_string(),
                is_expanded: false,
            })),
        }
    }
}

#[interface(name = "com.oyenza.Cutie1")]
impl CutieService {
    /// Get protocol version
    async fn get_version(&self) -> (u32, u32, u32) {
        // Parse version from CARGO_PKG_VERSION
        let version = env!("CARGO_PKG_VERSION");
        let parts: Vec<&str> = version.split('.').collect();
        let major = parts.get(0).and_then(|s| s.parse().ok()).unwrap_or(0);
        let minor = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(2);
        let patch = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(34);
        (major, minor, patch)
    }

    /// Get current state snapshot
    async fn get_state(&self) -> HashMap<String, zbus::zvariant::Value<'static>> {
        let state = self.state.read().await;
        let mut map = HashMap::new();

        map.insert(
            "activity".to_string(),
            zbus::zvariant::Value::new(state.current_activity.clone()),
        );
        map.insert(
            "expanded".to_string(),
            zbus::zvariant::Value::new(state.is_expanded),
        );
        map.insert(
            "running".to_string(),
            zbus::zvariant::Value::new(state.is_running),
        );

        // Phase 4+ will add: media, focus, tasks, etc.

        map
    }

    /// Execute a command
    async fn execute_command(
        &self,
        command: String,
        _args: HashMap<String, zbus::zvariant::Value<'_>>,
    ) -> (bool, String) {
        log::info!("Received command: {}", command);

        match command.as_str() {
            "quit" => {
                log::info!("Quit command received");
                (true, String::new())
            }
            "ping" => (true, "pong".to_string()),
            _ => {
                log::warn!("Unknown command: {}", command);
                (false, format!("Unknown command: {}", command))
            }
        }
    }

    /// Set expanded state from extension
    async fn set_expanded(&self, expanded: bool) {
        let mut state = self.state.write().await;
        state.is_expanded = expanded;
        log::debug!("Expanded state: {}", expanded);
    }

    /// Set active page from extension
    async fn set_active_page(&self, page: String) {
        log::debug!("Active page: {}", page);
        // Phase 4+ will track this
    }

    /// StateChanged signal
    #[zbus(signal)]
    async fn state_changed(
        ctxt: &zbus::object_server::SignalContext<'_>,
        changes: HashMap<String, zbus::zvariant::OwnedValue>,
    ) -> zbus::Result<()>;

    /// ActivityChanged signal
    #[zbus(signal)]
    async fn activity_changed(
        ctxt: &zbus::object_server::SignalContext<'_>,
        activity: String,
        data: HashMap<String, zbus::zvariant::OwnedValue>,
    ) -> zbus::Result<()>;

    // Properties

    #[zbus(property)]
    async fn is_running(&self) -> bool {
        self.state.read().await.is_running
    }

    #[zbus(property)]
    async fn current_activity(&self) -> String {
        self.state.read().await.current_activity.clone()
    }

    #[zbus(property)]
    async fn is_expanded(&self) -> bool {
        self.state.read().await.is_expanded
    }

    #[zbus(property)]
    async fn set_is_expanded(&self, expanded: bool) {
        self.set_expanded(expanded).await;
    }
}

/// Start the D-Bus service
pub async fn start_service() -> Result<Connection> {
    log::info!("Starting D-Bus service on session bus");
    log::info!("Bus name: {}", BUS_NAME);
    log::info!("Object path: {}", OBJECT_PATH);

    let connection = Connection::session().await?;

    let service = CutieService::new();

    connection.object_server().at(OBJECT_PATH, service).await?;

    connection.request_name(BUS_NAME).await?;

    log::info!("D-Bus service started successfully");
    log::info!("Interface: com.oyenza.Cutie1");

    Ok(connection)
}

/// Test the D-Bus service
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn service_version() {
        let service = CutieService::new();
        let (major, minor, patch) = service.get_version().await;
        assert!(major == 0 && minor >= 2);
        println!("Version: {}.{}.{}", major, minor, patch);
    }

    #[tokio::test]
    async fn service_state() {
        let service = CutieService::new();
        let state = service.get_state().await;
        assert!(state.contains_key("activity"));
        assert!(state.contains_key("running"));
    }

    #[tokio::test]
    async fn service_commands() {
        let service = CutieService::new();
        let (success, _) = service
            .execute_command("ping".to_string(), HashMap::new())
            .await;
        assert!(success);
    }
}
