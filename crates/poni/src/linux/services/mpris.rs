//! Event-driven MPRIS2 client over the user session D-Bus.
//!
//! Discovers `org.mpris.MediaPlayer2.*` players via `NameOwnerChanged`,
//! tracks metadata, playback status, and `Seeked` signals without polling,
//! caches local (including extensionless Chromium temp files) and HTTPS album
//! artwork into `$XDG_CACHE_HOME/cutie/`, and forwards playback controls.

use crate::linux::paths;
use crate::linux::services::lyrics;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;
use zbus::export::futures_core::Stream;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream};

pub const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
pub const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
pub const MPRIS_PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
pub const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";

const MAX_LOCAL_ART_BYTES: u64 = 10 * 1024 * 1024;
const MAX_REMOTE_ART_ARG: usize = 2048;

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
    pub art_path: String, // Safe cached local path with image extension
    pub track_url: String,
    pub track_id: String, // MPRIS object path (`mpris:trackid`) for SetPosition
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
    pub lyrics_status: String, // "" | "loading" | "ok" | "missing"
}

impl MediaSnapshot {
    pub fn is_playing(&self) -> bool {
        self.status == "Playing"
    }

    pub fn has_track(&self) -> bool {
        !self.active_player.is_empty() && (!self.title.is_empty() || self.is_playing())
    }
}

pub const MPRIS_NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
const MAX_SEEK_POS_US: i64 = 86_400 * 1_000_000;

/// Commands accepted by the MPRIS controller.
#[derive(Debug, Clone)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Previous,
    Seek(i64),        // Relative offset in microseconds
    SetPosition(i64), // Absolute target position in microseconds
    SelectPlayer(String),
    Refresh,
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

/// Detect image file extension from magic bytes (supports PNG, JPEG, WebP, GIF).
pub fn detect_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("png");
    }
    if bytes.len() >= 3 && &bytes[..3] == b"\xff\xd8\xff" {
        return Some("jpg");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("gif");
    }
    None
}

fn fnv1a_hex(data: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn write_cached_cover(cache_dir: &Path, key: &str, ext: &str, bytes: &[u8]) -> Option<PathBuf> {
    fs::create_dir_all(cache_dir).ok()?;
    let target = cache_dir.join(format!("cover-{key}.{ext}"));
    if target.is_file() {
        return Some(target);
    }
    // Remove previous cover-* files so cache stays bounded to one cover image.
    if let Ok(entries) = fs::read_dir(cache_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if name_s.starts_with("cover-") && entry.path() != target {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    let tmp = cache_dir.join(format!("cover-{key}.{ext}.tmp"));
    fs::write(&tmp, bytes).ok()?;
    fs::rename(&tmp, &target).ok()?;
    Some(target)
}

/// Validate and cache a local `file://` artwork file (including extensionless
/// Chromium/Brave temp files) into `cache_dir` with the detected image extension.
pub fn cache_local_art(url: &str, cache_dir: &Path) -> String {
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
    let Ok(meta) = fs::metadata(path) else {
        return String::new();
    };
    let len = meta.len();
    if !(12..=MAX_LOCAL_ART_BYTES).contains(&len) {
        return String::new();
    }
    let Ok(mut file) = fs::File::open(path) else {
        return String::new();
    };
    let mut header = [0u8; 12];
    if file.read_exact(&mut header).is_err() {
        return String::new();
    }
    let Some(ext) = detect_image_ext(&header) else {
        return String::new();
    };
    // Read full image bytes only after magic bytes confirm a real bounded image.
    let mut bytes = Vec::with_capacity(len as usize);
    bytes.extend_from_slice(&header);
    if file.read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_LOCAL_ART_BYTES {
        return String::new();
    }
    let hash = fnv1a_hex(&bytes);
    write_cached_cover(cache_dir, &hash, ext, &bytes)
        .and_then(|p| p.to_str().map(str::to_string))
        .unwrap_or_default()
}

/// Validate artwork URL for immediate local caching (rejects remote and non-images).
#[allow(dead_code)]
pub fn sanitize_art_url(url: &str) -> String {
    cache_local_art(url, &paths::cache_dir())
}

/// Fetch an HTTPS cover image safely using `curl`, verify magic bytes, and cache it.
fn fetch_remote_art(url: &str, cache_dir: &Path) -> String {
    if !url.starts_with("https://")
        || url.len() > MAX_REMOTE_ART_ARG
        || url.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return String::new();
    }
    let output = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--max-time",
            "6",
            "--max-filesize",
            "2097152",
            "--",
            url,
        ])
        .output();
    let Ok(out) = output else {
        return String::new();
    };
    if !out.status.success() || out.stdout.len() < 12 {
        return String::new();
    }
    let Some(ext) = detect_image_ext(&out.stdout) else {
        return String::new();
    };
    let hash = fnv1a_hex(&out.stdout);
    write_cached_cover(cache_dir, &hash, ext, &out.stdout)
        .and_then(|p| p.to_str().map(str::to_string))
        .unwrap_or_default()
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

/// Extract `mpris:trackid` from metadata, handling both D-Bus `ObjectPath` and string values.
fn meta_track_id(meta: &HashMap<String, OwnedValue>) -> String {
    let Some(val) = meta.get("mpris:trackid") else {
        return String::new();
    };
    if let Ok(path) = val.downcast_ref::<zbus::zvariant::ObjectPath<'_>>() {
        return path.as_str().to_string();
    }
    val.downcast_ref::<&str>()
        .map(str::to_string)
        .unwrap_or_default()
}

/// Return true if `track_id` is a valid MPRIS track object path suitable for `SetPosition`.
pub fn is_usable_track_id(track_id: &str) -> bool {
    !track_id.is_empty()
        && track_id != MPRIS_NO_TRACK
        && track_id.starts_with('/')
        && zbus::zvariant::ObjectPath::try_from(track_id).is_ok()
}

/// Clamp an absolute seek target (in microseconds) to the track duration or 24 hours.
pub fn clamp_position_us(pos_us: i64, duration_s: f64) -> i64 {
    let max_us = if duration_s.is_finite() && duration_s > 0.0 {
        (duration_s * 1_000_000.0).round() as i64
    } else {
        MAX_SEEK_POS_US
    };
    pos_us.clamp(0, max_us.max(0))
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

struct ArtCache {
    last_url: String,
    cached_path: String,
    gen: Arc<AtomicU64>,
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
        let (art_tx, mut art_rx) = mpsc::channel::<(u64, String, String)>(4);
        let mut art_cache = ArtCache {
            last_url: String::new(),
            cached_path: String::new(),
            gen: Arc::new(AtomicU64::new(0)),
        };

        let mut last_snap =
            fetch_active_snapshot(&conn, &players, &preferred, &mut art_cache, &art_tx).await;
        let _ = updates_tx.send(last_snap.clone()).await;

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

        let seek_rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(MPRIS_PLAYER_IFACE)
            .ok()
            .and_then(|b| b.member("Seeked").ok())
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
        let mut seek_stream = match seek_rule {
            Some(r) => MessageStream::for_match_rule(r, &conn, Some(16)).await.ok(),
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
                                last_snap = fetch_active_snapshot(
                                    &conn, &players, &preferred, &mut art_cache, &art_tx
                                ).await;
                                let _ = updates_tx.send(last_snap.clone()).await;
                            }
                        }
                        MediaCommand::Refresh => {
                            last_snap = fetch_active_snapshot(
                                &conn, &players, &preferred, &mut art_cache, &art_tx
                            ).await;
                            let _ = updates_tx.send(last_snap.clone()).await;
                        }
                        other => {
                            let target = pick_active_player(&players, &preferred);
                            if !target.is_empty() {
                                let is_seek = matches!(
                                    other,
                                    MediaCommand::Seek(_) | MediaCommand::SetPosition(_)
                                );
                                match other {
                                    MediaCommand::SetPosition(pos_us) => {
                                        let (track_id, dur_s, cur_pos_s) =
                                            if last_snap.active_player == target {
                                                (
                                                    last_snap.track_id.as_str(),
                                                    last_snap.duration_s,
                                                    last_snap.position_s,
                                                )
                                            } else {
                                                ("", 0.0, 0.0)
                                            };
                                        set_player_position(
                                            &conn,
                                            &target,
                                            track_id,
                                            pos_us,
                                            dur_s,
                                            cur_pos_s,
                                        )
                                        .await;
                                    }
                                    cmd => send_player_command(&conn, &target, cmd).await,
                                }
                                if is_seek {
                                    // Refresh position promptly for players that omit Seeked.
                                    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                                    last_snap = fetch_active_snapshot(
                                        &conn, &players, &preferred, &mut art_cache, &art_tx
                                    ).await;
                                    let _ = updates_tx.send(last_snap.clone()).await;
                                }
                            }
                        }
                    }
                }
                Some((gen, url, path)) = art_rx.recv() => {
                    if gen == art_cache.gen.load(Ordering::Relaxed) && art_cache.last_url == url && !path.is_empty() {
                        art_cache.cached_path = path.clone();
                        last_snap.art_path = path;
                        let _ = updates_tx.send(last_snap.clone()).await;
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
                        last_snap = fetch_active_snapshot(
                            &conn, &players, &preferred, &mut art_cache, &art_tx
                        ).await;
                        let _ = updates_tx.send(last_snap.clone()).await;
                    }
                }
                msg = next_optional(&mut props_stream) => {
                    let Some(Ok(_)) = msg else { continue };
                    last_snap = fetch_active_snapshot(
                        &conn, &players, &preferred, &mut art_cache, &art_tx
                    ).await;
                    let _ = updates_tx.send(last_snap.clone()).await;
                }
                msg = next_optional(&mut seek_stream) => {
                    let Some(Ok(msg)) = msg else { continue };
                    if let Ok(pos_us) = msg.body().deserialize::<i64>() {
                        last_snap.position_s = (pos_us.max(0) as f64) / 1_000_000.0;
                        let _ = updates_tx.send(last_snap.clone()).await;
                    }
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

fn pick_active_player(players: &[String], preferred: &str) -> String {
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
        MediaCommand::SetPosition(_) | MediaCommand::SelectPlayer(_) | MediaCommand::Refresh => {
            return
        }
    };
    if let Err(e) = res {
        log::debug!("MPRIS command failed for {dest}: {e}");
    }
}

/// Jump to an exact playback position using MPRIS2 `SetPosition(TrackId, Position)`.
///
/// Chromium/Brave maps relative `Seek(offset)` to fixed +/-10 s steps on some
/// media sessions, while `SetPosition` seeks directly to the requested timestamp.
/// Falls back to relative `Seek` if `track_id` is missing/NoTrack or rejected.
async fn set_player_position(
    conn: &Connection,
    dest: &str,
    track_id: &str,
    pos_us: i64,
    duration_s: f64,
    fallback_pos_s: f64,
) {
    let target_us = clamp_position_us(pos_us, duration_s);
    if is_usable_track_id(track_id) {
        if let Ok(obj_path) = zbus::zvariant::ObjectPath::try_from(track_id) {
            match conn
                .call_method(
                    Some(dest),
                    MPRIS_PATH,
                    Some(MPRIS_PLAYER_IFACE),
                    "SetPosition",
                    &(obj_path, target_us),
                )
                .await
            {
                Ok(_) => return,
                Err(e) => {
                    log::debug!("MPRIS SetPosition failed for {dest}, falling back to Seek: {e}");
                }
            }
        }
    }

    let cur_us = get_i64_prop(conn, dest, "Position")
        .await
        .unwrap_or_else(|| (fallback_pos_s.max(0.0) * 1_000_000.0).round() as i64);
    let delta_us = target_us.saturating_sub(cur_us);
    if delta_us != 0 {
        send_player_command(conn, dest, MediaCommand::Seek(delta_us)).await;
    }
}

async fn fetch_active_snapshot(
    conn: &Connection,
    players: &[String],
    preferred: &str,
    art_cache: &mut ArtCache,
    art_tx: &mpsc::Sender<(u64, String, String)>,
) -> MediaSnapshot {
    let mut snap = MediaSnapshot {
        players: players.to_vec(),
        ..Default::default()
    };

    if players.is_empty() {
        art_cache.last_url.clear();
        art_cache.cached_path.clear();
        art_cache.gen.fetch_add(1, Ordering::Relaxed);
        return snap;
    }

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
        snap.track_id = meta_track_id(&meta);
        snap.duration_s = meta_duration_s(&meta);

        let raw_art = meta_str(&meta, "mpris:artUrl");
        if raw_art.is_empty() {
            art_cache.last_url.clear();
            art_cache.cached_path.clear();
            art_cache.gen.fetch_add(1, Ordering::Relaxed);
        } else if raw_art == art_cache.last_url {
            if art_cache.cached_path.is_empty() && raw_art.starts_with("file://") {
                // Chromium/Brave can emit PropertiesChanged before finishing temp-file writes.
                let cached = cache_local_art(&raw_art, &paths::cache_dir());
                art_cache.cached_path = cached.clone();
                snap.art_path = cached;
            } else {
                snap.art_path = art_cache.cached_path.clone();
            }
        } else {
            let gen = art_cache.gen.fetch_add(1, Ordering::Relaxed) + 1;
            art_cache.last_url = raw_art.clone();
            art_cache.cached_path.clear();
            if raw_art.starts_with("file://") {
                let cached = cache_local_art(&raw_art, &paths::cache_dir());
                art_cache.cached_path = cached.clone();
                snap.art_path = cached;
            } else if raw_art.starts_with("https://") {
                let tx = art_tx.clone();
                let gen_ref = art_cache.gen.clone();
                let cache_dir = paths::cache_dir();
                let _ = std::thread::Builder::new()
                    .name("cutie-art".into())
                    .spawn(move || {
                        let path = fetch_remote_art(&raw_art, &cache_dir);
                        if gen_ref.load(Ordering::Relaxed) == gen && !path.is_empty() {
                            let _ = tx.blocking_send((gen, raw_art, path));
                        }
                    });
            }
        }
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
    fn detect_image_ext_matches_magic_bytes() {
        assert_eq!(detect_image_ext(b"\x89PNG\r\n\x1a\n1234"), Some("png"));
        assert_eq!(detect_image_ext(b"\xff\xd8\xff\xe01234"), Some("jpg"));
        assert_eq!(detect_image_ext(b"RIFF\x00\x00\x00\x00WEBP"), Some("webp"));
        assert_eq!(detect_image_ext(b"GIF89a123456"), Some("gif"));
        assert_eq!(detect_image_ext(b"not an image"), None);
    }

    #[test]
    fn caches_extensionless_chromium_png_and_rejects_invalid_files() {
        let dir = std::env::temp_dir().join(format!("cutie-art-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join(".org.chromium.Chromium.test");
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0u8; 32]);
        fs::write(&src, &png).unwrap();

        let cache_dir = dir.join("cache");
        let cached = cache_local_art(&format!("file://{}", src.display()), &cache_dir);
        assert!(
            cached.ends_with(".png"),
            "expected .png cache path: {cached}"
        );
        assert!(Path::new(&cached).is_file());

        assert_eq!(
            cache_local_art("https://example.com/art.png", &cache_dir),
            ""
        );
        assert_eq!(cache_local_art("file:///etc/passwd", &cache_dir), "");
        assert_eq!(cache_local_art("", &cache_dir), "");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn track_id_validation_and_position_clamping() {
        assert!(is_usable_track_id(
            "/com/brave/MediaPlayer2/TrackList/TrackAD9FB601"
        ));
        assert!(!is_usable_track_id(""));
        assert!(!is_usable_track_id(MPRIS_NO_TRACK));
        assert!(!is_usable_track_id("relative/path"));
        assert!(!is_usable_track_id("/invalid path with spaces"));

        assert_eq!(clamp_position_us(-5_000_000, 120.0), 0);
        assert_eq!(clamp_position_us(42_500_000, 120.0), 42_500_000);
        assert_eq!(clamp_position_us(200_000_000, 120.0), 120_000_000);
        assert_eq!(clamp_position_us(5_000_000, 0.0), 5_000_000);
        assert_eq!(clamp_position_us(999_999_999_999, 0.0), MAX_SEEK_POS_US);

        let mut meta = HashMap::new();
        let path =
            zbus::zvariant::ObjectPath::try_from("/org/mpris/MediaPlayer2/TrackList/1").unwrap();
        meta.insert("mpris:trackid".to_string(), OwnedValue::from(path));
        assert_eq!(meta_track_id(&meta), "/org/mpris/MediaPlayer2/TrackList/1");

        let mut str_meta = HashMap::new();
        str_meta.insert(
            "mpris:trackid".to_string(),
            OwnedValue::try_from(Value::from("/com/spotify/track/abc")).unwrap(),
        );
        assert_eq!(meta_track_id(&str_meta), "/com/spotify/track/abc");
    }
}
