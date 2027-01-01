//! Event-driven MPRIS2 client over the user session D-Bus.
//!
//! Discovers `org.mpris.MediaPlayer2.*` players via `NameOwnerChanged`,
//! tracks metadata and playback status via `PropertiesChanged` signals (no
//! polling), sanitizes artwork paths, and forwards playback controls.

use crate::linux::services::lyrics;
use poni_core::lrc::Lyrics;
use std::collections::HashMap;
use std::path::Path;
use std::pin::Pin;
use tokio::sync::mpsc;
use zbus::export::futures_core::Stream;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream};

pub const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
pub const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
pub const MPRIS_PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
pub const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";

/// Normalized player snapshot sent from the MPRIS watcher to backend state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaSnapshot {
    pub players: Vec<String>,
    pub active_player: String,
    pub player_name: String,
    pub status: String, // "Stopped" | "Playing" | "Paused"
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art_path: String, // Safe local path only (empty if unavailable or remote)
    pub track_url: String,
    pub duration_s: f64,
    pub position_s: f64,
    pub can_go_next: bool,
    pub can_go_previous: bool,
    pub can_play: bool,
    pub can_pause: bool,
    pub lyric_line: String,
    pub lyric_prev: String,
    pub lyric_next: String,
    pub lyric_next2: String,
    pub lyric_prev2: String,
}

impl MediaSnapshot {
    pub fn is_playing(&self) -> bool {
        self.status == "Playing"
    }

    pub fn has_track(&self) -> bool {
        !self.active_player.is_empty() && (!self.title.is_empty() || self.is_playing())
    }
}

/// Commands accepted by the MPRIS controller.
#[derive(Debug, Clone)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Previous,
    Seek(i64), // Offset in microseconds
    SelectPlayer(String),
}

/// Return a short friendly player label derived from the MPRIS bus name.
pub fn friendly_player_name(bus_name: &str) -> String {
    let raw = bus_name.strip_prefix(MPRIS_PREFIX).unwrap_or(bus_name);
    let base = raw.split('.').next().unwrap_or(raw);
    let mut chars = base.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
        None => "Player".to_string(),
    }
}

/// Validate artwork URLs: only accept existing local image files under `file://`.
/// Arbitrary remote URLs are excluded so the extension never fetches untrusted content.
pub fn sanitize_art_url(url: &str) -> String {
    let Some(rest) = url.strip_prefix("file://") else {
        return String::new();
    };
    let Some(decoded) = lyrics::percent_decode(rest) else {
        return String::new();
    };
    let path = Path::new(&decoded);
    if !path.is_absolute() || !path.is_file() {
        return String::new();
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
        decoded
    } else {
        String::new()
    }
}

/// Extract a string from an MPRIS metadata dictionary value.
fn meta_str(meta: &HashMap<String, OwnedValue>, key: &str) -> String {
    meta.get(key)
        .and_then(|v| v.downcast_ref::<&str>().ok())
        .map(str::to_string)
        .unwrap_or_default()
}

/// Extract artist list joined by ", " from `xesam:artist`.
fn meta_artists(meta: &HashMap<String, OwnedValue>) -> String {
    let Some(val) = meta.get("xesam:artist") else {
        return String::new();
    };
    if let Ok(arr) = val.downcast_ref::<zbus::zvariant::Array<'_>>() {
        let mut names = Vec::new();
        for item in arr.iter() {
            if let Ok(s) = item.downcast_ref::<&str>() {
                if !s.trim().is_empty() {
                    names.push(s.to_string());
                }
            }
        }
        return names.join(", ");
    }
    val.downcast_ref::<&str>()
        .map(str::to_string)
        .unwrap_or_default()
}

/// Extract duration in seconds from `mpris:length` (microseconds).
fn meta_duration_s(meta: &HashMap<String, OwnedValue>) -> f64 {
    let Some(val) = meta.get("mpris:length") else {
        return 0.0;
    };
    if let Ok(v) = val.downcast_ref::<i64>() {
        return (v.max(0) as f64) / 1_000_000.0;
    }
    if let Ok(v) = val.downcast_ref::<u64>() {
        return (v as f64) / 1_000_000.0;
    }
    0.0
}

/// Spawn the event-driven MPRIS watcher task on the current Tokio runtime.
pub fn spawn_watcher(
    conn: Connection,
    mut cmd_rx: mpsc::Receiver<MediaCommand>,
    updates_tx: mpsc::Sender<MediaSnapshot>,
) {
    tokio::spawn(async move {
        let mut players = list_mpris_players(&conn).await;
        let mut preferred = String::new();
        let mut cached_lyrics: Option<(String, Lyrics)> = None;

        let initial = fetch_active_snapshot(&conn, &players, &preferred, &mut cached_lyrics).await;
        let _ = updates_tx.send(initial).await;

        let owner_rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.DBus")
            .ok()
            .and_then(|b| b.member("NameOwnerChanged").ok())
            .map(|b| b.build());

        let props_rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(PROPS_IFACE)
            .ok()
            .and_then(|b| b.member("PropertiesChanged").ok())
            .and_then(|b| b.path(MPRIS_PATH).ok())
            .map(|b| b.build());

        let mut owner_stream = match owner_rule {
            Some(r) => MessageStream::for_match_rule(r, &conn, Some(16)).await.ok(),
            None => None,
        };
        let mut props_stream = match props_rule {
            Some(r) => MessageStream::for_match_rule(r, &conn, Some(32)).await.ok(),
            None => None,
        };

        loop {
            tokio::select! {
                cmd = cmd_rx.recv() => {
                    let Some(cmd) = cmd else { break };
                    match cmd {
                        MediaCommand::SelectPlayer(name) => {
                            if players.contains(&name) {
                                preferred = name;
                                let snap = fetch_active_snapshot(
                                    &conn, &players, &preferred, &mut cached_lyrics
                                ).await;
                                let _ = updates_tx.send(snap).await;
                            }
                        }
                        other => {
                            let target = pick_active_player(&players, &preferred);
                            if !target.is_empty() {
                                send_player_command(&conn, &target, other).await;
                            }
                        }
                    }
                }
                msg = next_optional(&mut owner_stream) => {
                    let Some(Ok(msg)) = msg else { continue };
                    if let Ok((name, old_owner, new_owner)) =
                        msg.body().deserialize::<(String, String, String)>()
                    {
                        if !name.starts_with(MPRIS_PREFIX) {
                            continue;
                        }
                        if new_owner.is_empty() && !old_owner.is_empty() {
                            players.retain(|p| p != &name);
                            if preferred == name {
                                preferred.clear();
                            }
                        } else if !new_owner.is_empty() && !players.contains(&name) {
                            players.push(name);
                            players.sort();
                        }
                        let snap = fetch_active_snapshot(
                            &conn, &players, &preferred, &mut cached_lyrics
                        ).await;
                        let _ = updates_tx.send(snap).await;
                    }
                }
                msg = next_optional(&mut props_stream) => {
                    let Some(Ok(_)) = msg else { continue };
                    let snap = fetch_active_snapshot(
                        &conn, &players, &preferred, &mut cached_lyrics
                    ).await;
                    let _ = updates_tx.send(snap).await;
                }
            }
        }
    });
}

async fn next_optional(stream: &mut Option<MessageStream>) -> Option<zbus::Result<zbus::Message>> {
    match stream {
        Some(s) => std::future::poll_fn(|cx| Pin::new(&mut *s).poll_next(cx)).await,
        None => std::future::pending().await,
    }
}

async fn list_mpris_players(conn: &Connection) -> Vec<String> {
    let reply = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ListNames",
            &(),
        )
        .await;
    let Ok(msg) = reply else {
        return Vec::new();
    };
    let mut names: Vec<String> = msg
        .body()
        .deserialize::<Vec<String>>()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.starts_with(MPRIS_PREFIX))
        .collect();
    names.sort();
    names
}

fn pick_active_player<'a>(players: &'a [String], preferred: &str) -> String {
    if !preferred.is_empty() && players.iter().any(|p| p == preferred) {
        return preferred.to_string();
    }
    players.first().cloned().unwrap_or_default()
}

async fn send_player_command(conn: &Connection, dest: &str, cmd: MediaCommand) {
    let res = match cmd {
        MediaCommand::PlayPause => {
            conn.call_method(
                Some(dest),
                MPRIS_PATH,
                Some(MPRIS_PLAYER_IFACE),
                "PlayPause",
                &(),
            )
            .await
        }
        MediaCommand::Next => {
            conn.call_method(
                Some(dest),
                MPRIS_PATH,
                Some(MPRIS_PLAYER_IFACE),
                "Next",
                &(),
            )
            .await
        }
        MediaCommand::Previous => {
            conn.call_method(
                Some(dest),
                MPRIS_PATH,
                Some(MPRIS_PLAYER_IFACE),
                "Previous",
                &(),
            )
            .await
        }
        MediaCommand::Seek(offset_us) => {
            conn.call_method(
                Some(dest),
                MPRIS_PATH,
                Some(MPRIS_PLAYER_IFACE),
                "Seek",
                &(offset_us,),
            )
            .await
        }
        MediaCommand::SelectPlayer(_) => return,
    };
    if let Err(e) = res {
        log::debug!("MPRIS command failed for {dest}: {e}");
    }
}

async fn fetch_active_snapshot(
    conn: &Connection,
    players: &[String],
    preferred: &str,
    cached_lyrics: &mut Option<(String, Lyrics)>,
) -> MediaSnapshot {
    let mut snap = MediaSnapshot {
        players: players.to_vec(),
        ..Default::default()
    };

    if players.is_empty() {
        *cached_lyrics = None;
        return snap;
    }

    // Prefer an explicitly selected player; otherwise pick the first Playing player,
    // falling back to the first discovered player.
    let mut chosen = String::new();
    if !preferred.is_empty() && players.iter().any(|p| p == preferred) {
        chosen = preferred.to_string();
    } else {
        for p in players {
            if let Some(status) = get_string_prop(conn, p, "PlaybackStatus").await {
                if status == "Playing" {
                    chosen = p.clone();
                    break;
                }
            }
        }
        if chosen.is_empty() {
            chosen = players[0].clone();
        }
    }

    snap.active_player = chosen.clone();
    snap.player_name = friendly_player_name(&chosen);
    snap.status = get_string_prop(conn, &chosen, "PlaybackStatus")
        .await
        .unwrap_or_else(|| "Stopped".to_string());
    snap.can_go_next = get_bool_prop(conn, &chosen, "CanGoNext")
        .await
        .unwrap_or(false);
    snap.can_go_previous = get_bool_prop(conn, &chosen, "CanGoPrevious")
        .await
        .unwrap_or(false);
    snap.can_play = get_bool_prop(conn, &chosen, "CanPlay")
        .await
        .unwrap_or(true);
    snap.can_pause = get_bool_prop(conn, &chosen, "CanPause")
        .await
        .unwrap_or(true);

    if let Some(pos_us) = get_i64_prop(conn, &chosen, "Position").await {
        snap.position_s = (pos_us.max(0) as f64) / 1_000_000.0;
    }

    if let Some(meta) = get_metadata(conn, &chosen).await {
        snap.title = meta_str(&meta, "xesam:title");
        snap.artist = meta_artists(&meta);
        snap.album = meta_str(&meta, "xesam:album");
        snap.track_url = meta_str(&meta, "xesam:url");
        snap.art_path = sanitize_art_url(&meta_str(&meta, "mpris:artUrl"));
        snap.duration_s = meta_duration_s(&meta);
    }

    let lyric_key = format!("{}|{}|{}", snap.title, snap.artist, snap.album);
    if !snap.title.is_empty() {
        let needs_load = cached_lyrics
            .as_ref()
            .map(|(k, _)| k != &lyric_key)
            .unwrap_or(true);
        if needs_load {
            let loaded = lyrics::load_local(
                &snap.title,
                &snap.artist,
                &snap.album,
                snap.duration_s.round() as u32,
                &snap.track_url,
            );
            *cached_lyrics = loaded.map(|l| (lyric_key, l));
        }
        if let Some((_, lyr)) = cached_lyrics.as_ref() {
            let idx = lyr.line_index_at(snap.position_s).unwrap_or(0);
            if let Some(line) = lyr.lines.get(idx) {
                snap.lyric_line = line.text.clone();
            }
            if idx >= 1 {
                if let Some(l) = lyr.lines.get(idx - 1) {
                    snap.lyric_prev = l.text.clone();
                }
            }
            if idx >= 2 {
                if let Some(l) = lyr.lines.get(idx - 2) {
                    snap.lyric_prev2 = l.text.clone();
                }
            }
            if let Some(l) = lyr.lines.get(idx + 1) {
                snap.lyric_next = l.text.clone();
            }
            if let Some(l) = lyr.lines.get(idx + 2) {
                snap.lyric_next2 = l.text.clone();
            }
        }
    } else {
        *cached_lyrics = None;
    }

    snap
}

async fn get_prop(conn: &Connection, dest: &str, name: &str) -> Option<OwnedValue> {
    let msg = conn
        .call_method(
            Some(dest),
            MPRIS_PATH,
            Some(PROPS_IFACE),
            "Get",
            &(MPRIS_PLAYER_IFACE, name),
        )
        .await
        .ok()?;
    let body = msg.body();
    let val: Value<'_> = body.deserialize().ok()?;
    OwnedValue::try_from(val).ok()
}

async fn get_string_prop(conn: &Connection, dest: &str, name: &str) -> Option<String> {
    let v = get_prop(conn, dest, name).await?;
    v.downcast_ref::<&str>().ok().map(str::to_string)
}

async fn get_bool_prop(conn: &Connection, dest: &str, name: &str) -> Option<bool> {
    let v = get_prop(conn, dest, name).await?;
    v.downcast_ref::<bool>().ok()
}

async fn get_i64_prop(conn: &Connection, dest: &str, name: &str) -> Option<i64> {
    let v = get_prop(conn, dest, name).await?;
    v.downcast_ref::<i64>().ok()
}

async fn get_metadata(conn: &Connection, dest: &str) -> Option<HashMap<String, OwnedValue>> {
    let v = get_prop(conn, dest, "Metadata").await?;
    let dict = v.downcast_ref::<zbus::zvariant::Dict<'_, '_>>().ok()?;
    let mut out = HashMap::new();
    for (k, val) in dict.iter() {
        if let (Ok(key), Ok(owned)) = (k.downcast_ref::<&str>(), OwnedValue::try_from(val)) {
            out.insert(key.to_string(), owned);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_player_name_strips_prefix() {
        assert_eq!(
            friendly_player_name("org.mpris.MediaPlayer2.spotify"),
            "Spotify"
        );
        assert_eq!(
            friendly_player_name("org.mpris.MediaPlayer2.vlc.instance42"),
            "Vlc"
        );
    }

    #[test]
    fn sanitize_art_url_rejects_remote_and_non_images() {
        assert_eq!(sanitize_art_url("https://example.com/art.png"), "");
        assert_eq!(sanitize_art_url("file:///etc/passwd"), "");
        assert_eq!(sanitize_art_url(""), "");
    }
}
