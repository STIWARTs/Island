//! Event-driven session lock and power-saver watcher over system D-Bus.
//!
//! Subscribes to `org.freedesktop.login1` Lock/Unlock and
//! `org.freedesktop.UPower.PowerProfiles` ActiveProfile changes so background
//! updates pause when nobody is at the computer or battery saver is active.

use std::collections::HashMap;
use std::pin::Pin;
use tokio::sync::mpsc;
use zbus::export::futures_core::Stream;
use zbus::zvariant::OwnedValue;
use zbus::{Connection, MatchRule, MessageStream};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    Locked(bool),
    BatterySaver(bool),
}

pub fn spawn_watcher(tx: mpsc::Sender<SessionEvent>) {
    tokio::spawn(async move {
        let Ok(conn) = Connection::system().await else {
            log::debug!("System D-Bus unavailable; session lock/power-saver watch disabled");
            return;
        };

        // Read initial power-saver profile once.
        if let Some(profile) = read_active_profile(&conn).await {
            let _ = tx
                .send(SessionEvent::BatterySaver(profile == "power-saver"))
                .await;
        }

        let lock_rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.login1.Session")
            .ok()
            .and_then(|b| b.member("Lock").ok())
            .map(|b| b.build());
        let unlock_rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.login1.Session")
            .ok()
            .and_then(|b| b.member("Unlock").ok())
            .map(|b| b.build());
        let profile_rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.DBus.Properties")
            .ok()
            .and_then(|b| b.member("PropertiesChanged").ok())
            .and_then(|b| b.path("/org/freedesktop/UPower/PowerProfiles").ok())
            .map(|b| b.build());

        let mut lock_stream = match lock_rule {
            Some(r) => MessageStream::for_match_rule(r, &conn, Some(4)).await.ok(),
            None => None,
        };
        let mut unlock_stream = match unlock_rule {
            Some(r) => MessageStream::for_match_rule(r, &conn, Some(4)).await.ok(),
            None => None,
        };
        let mut profile_stream = match profile_rule {
            Some(r) => MessageStream::for_match_rule(r, &conn, Some(4)).await.ok(),
            None => None,
        };

        loop {
            tokio::select! {
                Some(Ok(_)) = next_opt(&mut lock_stream) => {
                    let _ = tx.send(SessionEvent::Locked(true)).await;
                }
                Some(Ok(_)) = next_opt(&mut unlock_stream) => {
                    let _ = tx.send(SessionEvent::Locked(false)).await;
                }
                Some(Ok(msg)) = next_opt(&mut profile_stream) => {
                    if let Ok((_iface, changed, _inv)) = msg
                        .body()
                        .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
                    {
                        if let Some(p) = changed
                            .get("ActiveProfile")
                            .and_then(|v| v.downcast_ref::<&str>().ok())
                        {
                            let _ = tx.send(SessionEvent::BatterySaver(p == "power-saver")).await;
                        }
                    }
                }
            }
        }
    });
}

async fn next_opt(stream: &mut Option<MessageStream>) -> Option<zbus::Result<zbus::Message>> {
    match stream {
        Some(s) => std::future::poll_fn(|cx| Pin::new(&mut *s).poll_next(cx)).await,
        None => std::future::pending().await,
    }
}

async fn read_active_profile(conn: &Connection) -> Option<String> {
    let msg = conn
        .call_method(
            Some("org.freedesktop.UPower.PowerProfiles"),
            "/org/freedesktop/UPower/PowerProfiles",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.UPower.PowerProfiles", "ActiveProfile"),
        )
        .await
        .ok()?;
    let body = msg.body();
    let val: zbus::zvariant::Value<'_> = body.deserialize().ok()?;
    val.downcast_ref::<&str>().ok().map(str::to_string)
}
