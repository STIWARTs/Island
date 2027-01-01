//! Event-driven system HUD watchers (Volume, Bluetooth, Power).
//!
//! Zero polling:
//! - Volume listens to `pactl subscribe` events (PulseAudio/PipeWire).
//! - Bluetooth listens to `org.bluez.Device1` `PropertiesChanged` on system D-Bus.
//! - Power listens to `org.freedesktop.UPower` `PropertiesChanged` on system D-Bus.
//! Each watcher degrades gracefully when the underlying daemon is unavailable.

use crate::linux::services::audio::{self, AudioSnapshot};
use crate::linux::services::bluetooth::{self, BluetoothDevice, BluetoothSnapshot};
use crate::linux::services::power::{self, PowerSnapshot};
use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::pin::Pin;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use zbus::export::futures_core::Stream;
use zbus::zvariant::Value;
use zbus::{Connection, MatchRule, MessageStream};

/// Events pushed from HUD watchers to the backend event loop.
#[derive(Debug, Clone)]
pub enum HudEvent {
    Volume(AudioSnapshot),
    Bluetooth {
        snapshot: BluetoothSnapshot,
        connected: Option<BluetoothDevice>,
    },
    Power {
        snapshot: PowerSnapshot,
        notify: Option<&'static str>, // "charging" | "battery" | "low"
    },
}

/// Guard that kills the `pactl subscribe` child process on shutdown.
pub struct HudGuard {
    pactl_child: Arc<Mutex<Option<Child>>>,
}

impl Drop for HudGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.pactl_child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

/// Spawn Volume, Bluetooth, and Power event watchers.
pub fn spawn_watchers(tx: mpsc::Sender<HudEvent>) -> HudGuard {
    let pactl_child = Arc::new(Mutex::new(None));
    spawn_volume_watcher(tx.clone(), pactl_child.clone());
    spawn_bluetooth_watcher(tx.clone());
    spawn_power_watcher(tx);
    HudGuard { pactl_child }
}

fn spawn_volume_watcher(tx: mpsc::Sender<HudEvent>, child_slot: Arc<Mutex<Option<Child>>>) {
    if !audio::audio_control_available() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("cutie-vol-hud".into())
        .spawn(move || {
            let Ok(mut child) = Command::new("pactl")
                .arg("subscribe")
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                log::debug!("pactl unavailable; volume HUD watcher disabled");
                return;
            };
            let Some(stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                return;
            };
            if let Ok(mut slot) = child_slot.lock() {
                *slot = Some(child);
            }

            let mut last = audio::read_volume();
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(text) = line else { break };
                if !is_sink_change_line(&text) {
                    continue;
                }
                let cur = audio::read_volume();
                if cur.available && (cur.volume_pct != last.volume_pct || cur.muted != last.muted) {
                    last = cur.clone();
                    if tx.blocking_send(HudEvent::Volume(cur)).is_err() {
                        break;
                    }
                }
            }
        });
}

fn spawn_bluetooth_watcher(tx: mpsc::Sender<HudEvent>) {
    tokio::spawn(async move {
        let Ok(conn) = Connection::system().await else {
            return;
        };
        let initial = bluetooth::query_bluez().await;
        let mut connected_names: HashSet<String> =
            initial.devices.iter().map(|d| d.name.clone()).collect();
        let _ = tx
            .send(HudEvent::Bluetooth {
                snapshot: initial,
                connected: None,
            })
            .await;

        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.DBus.Properties")
            .ok()
            .and_then(|b| b.member("PropertiesChanged").ok())
            .map(|b| b.build());
        let Some(rule) = rule else { return };
        let Ok(mut stream) = MessageStream::for_match_rule(rule, &conn, Some(32)).await else {
            return;
        };

        while let Some(Ok(msg)) = next_msg(&mut stream).await {
            let body = msg.body();
            let Ok((iface, changed, _invalidated)): Result<
                (
                    String,
                    std::collections::HashMap<String, Value<'_>>,
                    Vec<String>,
                ),
                _,
            > = body.deserialize() else {
                continue;
            };
            if !is_bluez_device_change(&iface, &changed) {
                continue;
            }
            let snap = bluetooth::query_bluez().await;
            let cur_names: HashSet<String> = snap.devices.iter().map(|d| d.name.clone()).collect();
            let newly = snap
                .devices
                .iter()
                .find(|d| !connected_names.contains(&d.name))
                .cloned();
            connected_names = cur_names;
            if tx
                .send(HudEvent::Bluetooth {
                    snapshot: snap,
                    connected: newly,
                })
                .await
                .is_err()
            {
                break;
            }
        }
    });
}

fn spawn_power_watcher(tx: mpsc::Sender<HudEvent>) {
    tokio::spawn(async move {
        let Ok(conn) = Connection::system().await else {
            return;
        };
        let mut last = power::read_power();
        let mut warned_low = last.has_battery && !last.on_ac && last.capacity_pct <= 20;

        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.DBus.Properties")
            .ok()
            .and_then(|b| b.member("PropertiesChanged").ok())
            .and_then(|b| b.path_namespace("/org/freedesktop/UPower").ok())
            .map(|b| b.build());
        let Some(rule) = rule else { return };
        let Ok(mut stream) = MessageStream::for_match_rule(rule, &conn, Some(16)).await else {
            return;
        };

        while let Some(Ok(msg)) = next_msg(&mut stream).await {
            let body = msg.body();
            let Ok((iface, _changed, _inv)): Result<
                (
                    String,
                    std::collections::HashMap<String, Value<'_>>,
                    Vec<String>,
                ),
                _,
            > = body.deserialize() else {
                continue;
            };
            if !iface.starts_with("org.freedesktop.UPower") {
                continue;
            }
            let cur = power::read_power();
            let mut notify = None;
            if cur.has_battery && cur.on_ac != last.on_ac {
                notify = Some(if cur.on_ac { "charging" } else { "battery" });
                if cur.on_ac {
                    warned_low = false;
                }
            } else if cur.has_battery && !cur.on_ac && cur.capacity_pct <= 20 && !warned_low {
                notify = Some("low");
                warned_low = true;
            } else if cur.capacity_pct > 25 {
                warned_low = false;
            }
            if cur != last || notify.is_some() {
                last = cur.clone();
                if tx
                    .send(HudEvent::Power {
                        snapshot: cur,
                        notify,
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    });
}

async fn next_msg(stream: &mut MessageStream) -> Option<zbus::Result<zbus::Message>> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

/// Match `pactl subscribe` output lines such as `Event 'change' on sink #53`.
pub fn is_sink_change_line(line: &str) -> bool {
    let low = line.to_ascii_lowercase();
    low.contains("'change'") && low.contains("on sink #")
}

fn is_bluez_device_change(
    iface: &str,
    changed: &std::collections::HashMap<String, Value<'_>>,
) -> bool {
    (iface == "org.bluez.Device1" && changed.contains_key("Connected"))
        || (iface == "org.bluez.Battery1" && changed.contains_key("Percentage"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_pactl_sink_change_events_only() {
        assert!(is_sink_change_line("Event 'change' on sink #53"));
        assert!(!is_sink_change_line("Event 'change' on sink-input #12"));
        assert!(!is_sink_change_line("Event 'new' on card #4"));
    }
}
