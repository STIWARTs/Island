//! BlueZ system D-Bus reader (lazy, read-only, graceful when Bluetooth is absent).

use std::collections::HashMap;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::Connection;

const BLUEZ_DEST: &str = "org.bluez";
const OBJ_MANAGER_IFACE: &str = "org.freedesktop.DBus.ObjectManager";
const DEVICE_IFACE: &str = "org.bluez.Device1";
const BATTERY_IFACE: &str = "org.bluez.Battery1";

/// Connected Bluetooth device summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BluetoothDevice {
    pub name: String,
    pub connected: bool,
    pub battery_pct: Option<u8>,
}

/// Bluetooth availability and connected device snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BluetoothSnapshot {
    pub available: bool,
    pub devices: Vec<BluetoothDevice>,
}

/// Query BlueZ once on demand. Returns `available = false` if BlueZ or adapter is missing.
pub async fn query_bluez() -> BluetoothSnapshot {
    let Ok(conn) = Connection::system().await else {
        return BluetoothSnapshot::default();
    };
    let reply = conn
        .call_method(
            Some(BLUEZ_DEST),
            "/",
            Some(OBJ_MANAGER_IFACE),
            "GetManagedObjects",
            &(),
        )
        .await;
    let Ok(msg) = reply else {
        return BluetoothSnapshot::default();
    };
    type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;
    let Ok(objects) = msg.body().deserialize::<Objects>() else {
        return BluetoothSnapshot::default();
    };

    let mut has_adapter = false;
    let mut devices = Vec::new();
    for ifaces in objects.values() {
        if ifaces.contains_key("org.bluez.Adapter1") {
            has_adapter = true;
        }
        if let Some(dev) = ifaces.get(DEVICE_IFACE) {
            let connected = dev
                .get("Connected")
                .and_then(|v| v.downcast_ref::<bool>().ok())
                .unwrap_or(false);
            if !connected {
                continue;
            }
            let name = dev
                .get("Alias")
                .or_else(|| dev.get("Name"))
                .and_then(|v| v.downcast_ref::<&str>().ok())
                .unwrap_or("Bluetooth device")
                .to_string();
            let battery_pct = ifaces
                .get(BATTERY_IFACE)
                .and_then(|b| b.get("Percentage"))
                .and_then(|v| v.downcast_ref::<u8>().ok());
            devices.push(BluetoothDevice {
                name,
                connected,
                battery_pct,
            });
        }
    }

    devices.sort_by(|a, b| a.name.cmp(&b.name));
    BluetoothSnapshot {
        available: has_adapter,
        devices,
    }
}
