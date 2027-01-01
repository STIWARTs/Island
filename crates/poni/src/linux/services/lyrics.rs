//! Lyrics loader and LRCLIB client reusing `poni_core::lrc` and `poni_core::lrclib`.
//!
//! Lookup order for a track (only runs when `settings.lyrics` is enabled and a
//! track is playing; never runs at rest):
//! 1. Disk cache `$XDG_CACHE_HOME/cutie/lyrics/<cache_key>.json` (hits, plus
//!    3-day negative miss entries so missing songs are not re-queried).
//! 2. Sidecar `.lrc` file beside local `file://` audio tracks.
//! 3. HTTPS fetch from `https://lrclib.net/api` via system `curl` (no extra
//!    Rust TLS/HTTP crates bundled into `poni`).

use crate::linux::{clock, paths};
use poni_core::lrc::{parse_lrc, Lyrics};
use poni_core::lrclib::{
    self, cache_key, normalize_query, parse_get, parse_search, LrclibRecord, TrackQuery,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_LYRICS_FILE_BYTES: u64 = 512 * 1024;
const MISS_TTL_SECS: i64 = 3 * 24 * 60 * 60;
const USER_AGENT: &str = concat!(
    "Cutie/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/STIWARTs/Island)"
);

#[derive(Serialize, Deserialize)]
struct MissMarker {
    miss_at: i64,
}

/// Result of checking local cache / sidecar before deciding whether to fetch.
pub enum LocalLookup {
    Hit(Lyrics),
    CachedMiss,
    NotCached,
}

/// Result of a background LRCLIB lookup.
pub enum FetchOutcome {
    Hit(Lyrics),
    Miss,
    TransientError,
}

/// Check local disk cache and sidecar `.lrc` without touching the network.
pub fn lookup_local(
    title: &str,
    artist: &str,
    album: &str,
    duration_s: u32,
    track_url: &str,
) -> LocalLookup {
    if title.trim().is_empty() {
        return LocalLookup::CachedMiss;
    }

    let query = normalize_query(&TrackQuery {
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        duration_s,
    });

    match load_from_cache(&query, duration_s, clock::unix_now()) {
        LocalLookup::Hit(lyr) => return LocalLookup::Hit(lyr),
        LocalLookup::CachedMiss => return LocalLookup::CachedMiss,
        LocalLookup::NotCached => {}
    }

    if let Some(path) = sidecar_lrc_path(track_url) {
        if let Some(lyrics) = load_lrc_file(&path) {
            return LocalLookup::Hit(lyrics);
        }
    }

    LocalLookup::NotCached
}

/// Try to load synced or plain lyrics for a track from local cache or sidecar.
#[allow(dead_code)]
pub fn load_local(
    title: &str,
    artist: &str,
    album: &str,
    duration_s: u32,
    track_url: &str,
) -> Option<Lyrics> {
    match lookup_local(title, artist, album, duration_s, track_url) {
        LocalLookup::Hit(lyr) => Some(lyr),
        LocalLookup::CachedMiss | LocalLookup::NotCached => None,
    }
}

/// Fetch lyrics from LRCLIB via `curl` and persist hit or confirmed miss to cache.
pub fn fetch_lrclib(title: &str, artist: &str, album: &str, duration_s: u32) -> FetchOutcome {
    if title.trim().is_empty() {
        return FetchOutcome::Miss;
    }

    let query = normalize_query(&TrackQuery {
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        duration_s,
    });

    let mut plain_fallback: Option<LrclibRecord> = None;
    let mut saw_network_error = false;

    // 1. Exact /api/get with title, artist, album, duration.
    match curl_get_json(&lrclib::get_url(&query)) {
        HttpResult::Body(text) => {
            if let Ok(rec) = parse_get(&text) {
                if rec.has_full_synced() && lrclib::timing_fits(rec.duration, duration_s) {
                    save_cache_record(&query, &rec);
                    if let Some(lyr) = lyrics_from_record(&rec, duration_s) {
                        return FetchOutcome::Hit(lyr);
                    }
                }
                if plain_fallback.is_none() && rec.has_full_plain() {
                    plain_fallback = Some(rec);
                }
            }
        }
        HttpResult::NotFound => {}
        HttpResult::Error => saw_network_error = true,
    }

    // 2. Exact /api/get without album name (common mismatch for browser/YouTube Music).
    if !query.album.is_empty() {
        let no_album = TrackQuery {
            album: String::new(),
            ..query.clone()
        };
        match curl_get_json(&lrclib::get_url(&no_album)) {
            HttpResult::Body(text) => {
                if let Ok(rec) = parse_get(&text) {
                    if rec.has_full_synced() && lrclib::timing_fits(rec.duration, duration_s) {
                        save_cache_record(&query, &rec);
                        if let Some(lyr) = lyrics_from_record(&rec, duration_s) {
                            return FetchOutcome::Hit(lyr);
                        }
                    }
                    if plain_fallback.is_none() && rec.has_full_plain() {
                        plain_fallback = Some(rec);
                    }
                }
            }
            HttpResult::NotFound => {}
            HttpResult::Error => saw_network_error = true,
        }
    }

    // 3. Fuzzy /api/search by title + artist, scored with poni_core::lrclib::best_match.
    match curl_get_json(&lrclib::search_url(&query)) {
        HttpResult::Body(text) => {
            if let Ok(records) = parse_search(&text) {
                if let Some(best) = lrclib::best_match(&records, &query) {
                    save_cache_record(&query, best);
                    if let Some(lyr) = lyrics_from_record(best, duration_s) {
                        return FetchOutcome::Hit(lyr);
                    }
                }
            }
        }
        HttpResult::NotFound => {}
        HttpResult::Error => saw_network_error = true,
    }

    if let Some(rec) = plain_fallback {
        save_cache_record(&query, &rec);
        if let Some(lyr) = lyrics_from_record(&rec, duration_s) {
            return FetchOutcome::Hit(lyr);
        }
    }

    if saw_network_error {
        return FetchOutcome::TransientError;
    }

    save_cache_miss(&query, clock::unix_now());
    FetchOutcome::Miss
}

/// Convert an LRCLIB record into `Lyrics`, falling back to plain if timing drifts.
pub fn lyrics_from_record(rec: &LrclibRecord, playing_duration_s: u32) -> Option<Lyrics> {
    if rec.has_full_synced() && lrclib::timing_fits(rec.duration, playing_duration_s) {
        if let Some(synced) = rec.synced_lyrics.as_deref() {
            let parsed = parse_lrc(synced);
            if !parsed.is_empty() {
                return Some(parsed);
            }
        }
    }
    if let Some(plain) = rec.plain_lyrics.as_deref().filter(|s| !s.trim().is_empty()) {
        let parsed = Lyrics::plain(plain);
        if !parsed.is_empty() {
            return Some(parsed);
        }
    }
    if rec.has_full_synced() {
        if let Some(synced) = rec.synced_lyrics.as_deref() {
            let parsed = parse_lrc(synced);
            if !parsed.is_empty() {
                return Some(Lyrics::plain(
                    &parsed
                        .lines
                        .iter()
                        .map(|l| l.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ));
            }
        }
    }
    None
}

/// Extract the 5-line display window centered on `position_s + offset_ms / 1000`.
pub fn lyrics_window(
    lyr: &Lyrics,
    position_s: f64,
    offset_ms: i32,
) -> (String, String, String, String, String) {
    if lyr.is_empty() {
        return (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        );
    }
    let shifted = (position_s + (offset_ms as f64) / 1000.0).max(0.0);
    let idx = if lyr.synced {
        lyr.line_index_at(shifted).unwrap_or(0)
    } else {
        0
    };
    let get = |i: Option<usize>| -> String {
        i.and_then(|k| lyr.lines.get(k))
            .map(|l| l.text.clone())
            .unwrap_or_default()
    };
    (
        get(idx.checked_sub(2)),
        get(idx.checked_sub(1)),
        get(Some(idx)),
        get(idx.checked_add(1)),
        get(idx.checked_add(2)),
    )
}

enum HttpResult {
    Body(String),
    NotFound,
    Error,
}

fn curl_get_json(url: &str) -> HttpResult {
    if !url.starts_with("https://lrclib.net/api/") {
        return HttpResult::Error;
    }
    let output = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--max-time",
            "8",
            "--max-filesize",
            "524288",
            "--user-agent",
            USER_AGENT,
            "--write-out",
            "\n%{http_code}",
            "--",
            url,
        ])
        .output();
    let Ok(out) = output else {
        log::debug!("curl unavailable for LRCLIB lookup");
        return HttpResult::Error;
    };
    if !out.status.success() {
        return HttpResult::Error;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let Some((body, code_str)) = text.rsplit_once('\n') else {
        return HttpResult::Error;
    };
    match code_str.trim().parse::<u16>().unwrap_or(0) {
        200..=299 => HttpResult::Body(body.to_string()),
        404 => HttpResult::NotFound,
        _ => HttpResult::Error,
    }
}

fn cache_file_path(query: &TrackQuery) -> PathBuf {
    paths::lyrics_cache_dir().join(format!("{}.json", cache_key(query)))
}

fn load_from_cache(query: &TrackQuery, duration_s: u32, now_unix: i64) -> LocalLookup {
    let path = cache_file_path(query);
    let Ok(meta) = fs::metadata(&path) else {
        return LocalLookup::NotCached;
    };
    if meta.len() > MAX_LYRICS_FILE_BYTES {
        return LocalLookup::NotCached;
    }
    let Ok(text) = fs::read_to_string(&path) else {
        return LocalLookup::NotCached;
    };
    if let Ok(miss) = serde_json::from_str::<MissMarker>(&text) {
        if miss.miss_at > 0 && now_unix.saturating_sub(miss.miss_at) < MISS_TTL_SECS {
            return LocalLookup::CachedMiss;
        }
        return LocalLookup::NotCached;
    }
    let Ok(rec) = parse_get(&text) else {
        return LocalLookup::NotCached;
    };
    match lyrics_from_record(&rec, duration_s) {
        Some(lyr) => LocalLookup::Hit(lyr),
        None => LocalLookup::NotCached,
    }
}

fn save_cache_record(query: &TrackQuery, rec: &LrclibRecord) {
    let dir = paths::lyrics_cache_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let Ok(json) = serde_json::to_string(rec) else {
        return;
    };
    let path = cache_file_path(query);
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, json).is_ok() {
        let _ = fs::rename(&tmp, &path);
    }
}

fn save_cache_miss(query: &TrackQuery, now_unix: i64) {
    let dir = paths::lyrics_cache_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let Ok(json) = serde_json::to_string(&MissMarker { miss_at: now_unix }) else {
        return;
    };
    let path = cache_file_path(query);
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, json).is_ok() {
        let _ = fs::rename(&tmp, &path);
    }
}

fn sidecar_lrc_path(track_url: &str) -> Option<PathBuf> {
    let raw = track_url.strip_prefix("file://")?;
    let decoded = percent_decode(raw)?;
    let path = Path::new(&decoded);
    if !path.is_absolute() || !path.exists() {
        return None;
    }
    let lrc = path.with_extension("lrc");
    if lrc.is_file() {
        Some(lrc)
    } else {
        None
    }
}

fn load_lrc_file(path: &Path) -> Option<Lyrics> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > MAX_LYRICS_FILE_BYTES {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let parsed = parse_lrc(&text);
    if parsed.is_empty() {
        None
    } else {
        Some(parsed)
    }
}

/// Minimal safe UTF-8 percent decoder for `file://` URIs (rejects NUL bytes).
pub fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            let val = (hi << 4) | lo;
            if val == 0 {
                return None;
            }
            out.push(val);
            i += 3;
        } else {
            if bytes[i] == 0 {
                return None;
            }
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decode_handles_spaces_and_rejects_nul() {
        assert_eq!(
            percent_decode("/home/user/My%20Song.flac").as_deref(),
            Some("/home/user/My Song.flac")
        );
        assert_eq!(percent_decode("/bad%00path"), None);
        assert_eq!(percent_decode("/bad%2"), None);
    }

    #[test]
    fn loads_sidecar_lrc_for_local_track() {
        let dir = std::env::temp_dir().join(format!("cutie-lyrics-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("track.flac");
        let lrc = dir.join("track.lrc");
        fs::write(&audio, b"").unwrap();
        fs::write(&lrc, "[00:01.00]First line\n[00:05.00]Second line\n").unwrap();

        let url = format!("file://{}", audio.display());
        let loaded = load_local("Track", "Artist", "Album", 120, &url).unwrap();
        assert_eq!(loaded.line_index_at(2.0), Some(0));
        assert_eq!(loaded.line_index_at(6.0), Some(1));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lyrics_from_record_prefers_synced_and_handles_drift() {
        let rec = LrclibRecord {
            duration: Some(200.0),
            synced_lyrics: Some(
                "[00:01.00]One\n[00:02.00]Two\n[00:03.00]Three\n[00:04.00]Four\n".to_string(),
            ),
            plain_lyrics: Some("One\nTwo\nThree\nFour".to_string()),
            ..Default::default()
        };
        let synced = lyrics_from_record(&rec, 202).unwrap();
        assert!(synced.synced);
        let drifted = lyrics_from_record(&rec, 260).unwrap();
        assert!(!drifted.synced);
    }

    #[test]
    fn lyrics_window_applies_offset() {
        let lyr =
            parse_lrc("[00:01.00]Line 1\n[00:05.00]Line 2\n[00:10.00]Line 3\n[00:15.00]Line 4\n");
        let (p2, p1, cur, n1, n2) = lyrics_window(&lyr, 4.5, 1000);
        assert_eq!(p2, "");
        assert_eq!(p1, "Line 1");
        assert_eq!(cur, "Line 2");
        assert_eq!(n1, "Line 3");
        assert_eq!(n2, "Line 4");
    }
}
