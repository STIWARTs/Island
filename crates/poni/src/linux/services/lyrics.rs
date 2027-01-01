//! Lyrics and YouTube caption loader reusing `poni_core::lrc`,
//! `poni_core::lrclib`, and `poni_core::yt_transcript`.
//!
//! Lookup order for a track (only runs when `settings.lyrics` is enabled and a
//! track is playing; never runs at rest):
//! 1. Disk cache `$XDG_CACHE_HOME/cutie/lyrics/<cache_key>.json` (hits, plus
//!    versioned 3-day negative miss entries so missing items are not re-queried).
//! 2. Sidecar `.lrc` file beside local `file://` audio tracks.
//! 3. Online lookup via system `curl` (no extra Rust TLS/HTTP crates):
//!    - LRCLIB (`https://lrclib.net/api`) for songs.
//!    - YouTube captions (`https://www.youtube.com/youtubei/v1/player`) for
//!      browser YouTube videos or `file`/URL tracks with a YouTube video ID.
//!    Videos longer than 15 minutes try YouTube captions first.

use crate::linux::{clock, paths};
use poni_core::lrc::{parse_lrc, Lyrics};
use poni_core::lrclib::{
    self, cache_key, fold, normalize_query, parse_get, parse_search, LrclibRecord, TrackQuery,
};
use poni_core::urlenc::with_query;
use poni_core::yt_transcript;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_LYRICS_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MISS_TTL_SECS: i64 = 3 * 24 * 60 * 60;
const CACHE_LOOKUP_V: u32 = 3;
const LONG_VIDEO_THRESHOLD_S: u32 = 900;
const USER_AGENT: &str = concat!(
    "Cutie/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/STIWARTs/Island)"
);
const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

#[derive(Serialize, Deserialize)]
struct MissMarker {
    miss_at: i64,
    #[serde(default)]
    v: u32,
}

/// Result of checking local cache / sidecar before deciding whether to fetch.
pub enum LocalLookup {
    Hit(Lyrics),
    CachedMiss,
    NotCached,
}

/// Result of a background LRCLIB / YouTube caption lookup.
pub enum FetchOutcome {
    Hit(Lyrics),
    Miss,
    TransientError,
}

/// Return true if the MPRIS bus name belongs to a web browser.
pub fn is_browser_player(bus_name: &str) -> bool {
    let low = bus_name.to_ascii_lowercase();
    let tail = low.strip_prefix("org.mpris.mediaplayer2.").unwrap_or(&low);
    let base = tail.split('.').next().unwrap_or(tail);
    matches!(
        base,
        "brave"
            | "chrome"
            | "chromium"
            | "firefox"
            | "librewolf"
            | "zen"
            | "vivaldi"
            | "opera"
            | "edge"
            | "msedge"
            | "waterfox"
            | "floorp"
    )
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

/// Fetch synced lyrics from LRCLIB or captions from YouTube (for browsers/YT URLs).
pub fn fetch_lyrics(
    title: &str,
    artist: &str,
    album: &str,
    duration_s: u32,
    track_url: &str,
    is_browser: bool,
) -> FetchOutcome {
    if title.trim().is_empty() {
        return FetchOutcome::Miss;
    }

    let query = normalize_query(&TrackQuery {
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        duration_s,
    });
    let raw_query = TrackQuery {
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        duration_s,
    };

    let yt_url_id = yt_transcript::extract_video_id(track_url);
    let can_try_yt = yt_url_id.is_some() || is_browser;
    let prefer_yt = can_try_yt && (yt_url_id.is_some() || duration_s > LONG_VIDEO_THRESHOLD_S);

    let mut saw_error = false;

    if prefer_yt {
        match fetch_youtube_record(&raw_query, yt_url_id.as_deref()) {
            YtResult::Hit(rec) => {
                save_cache_record(&query, &rec);
                if let Some(lyr) = lyrics_from_record(&rec, duration_s) {
                    return FetchOutcome::Hit(lyr);
                }
            }
            YtResult::Miss => {}
            YtResult::Error => saw_error = true,
        }
    }

    match fetch_lrclib_record(&query, &raw_query, duration_s, is_browser) {
        LrclibResult::Hit(rec) => {
            save_cache_record(&query, &rec);
            if let Some(lyr) = lyrics_from_record(&rec, duration_s) {
                return FetchOutcome::Hit(lyr);
            }
        }
        LrclibResult::PlainFallback(plain_rec) => {
            if can_try_yt && !prefer_yt {
                if let YtResult::Hit(yt_rec) =
                    fetch_youtube_record(&raw_query, yt_url_id.as_deref())
                {
                    save_cache_record(&query, &yt_rec);
                    if let Some(lyr) = lyrics_from_record(&yt_rec, duration_s) {
                        return FetchOutcome::Hit(lyr);
                    }
                }
            }
            save_cache_record(&query, &plain_rec);
            if let Some(lyr) = lyrics_from_record(&plain_rec, duration_s) {
                return FetchOutcome::Hit(lyr);
            }
        }
        LrclibResult::Miss => {}
        LrclibResult::Error => saw_error = true,
    }

    if can_try_yt && !prefer_yt {
        match fetch_youtube_record(&raw_query, yt_url_id.as_deref()) {
            YtResult::Hit(rec) => {
                save_cache_record(&query, &rec);
                if let Some(lyr) = lyrics_from_record(&rec, duration_s) {
                    return FetchOutcome::Hit(lyr);
                }
            }
            YtResult::Miss => {}
            YtResult::Error => saw_error = true,
        }
    }

    if saw_error {
        return FetchOutcome::TransientError;
    }

    save_cache_miss(&query, clock::unix_now());
    FetchOutcome::Miss
}

enum LrclibResult {
    Hit(LrclibRecord),
    PlainFallback(LrclibRecord),
    Miss,
    Error,
}

/// Strip balanced parenthetical and bracketed tags (e.g. `[From GTAVI: Original Score]`,
/// `(Bonus Track)`) when an exact LRCLIB lookup misses. Returns the original title if
/// stripping would leave it empty.
pub fn strip_bracket_tags(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut paren_depth: usize = 0;
    let mut bracket_depth: usize = 0;
    for ch in title.chars() {
        match ch {
            '(' => paren_depth += 1,
            ')' if paren_depth > 0 => paren_depth -= 1,
            '[' => bracket_depth += 1,
            ']' if bracket_depth > 0 => bracket_depth -= 1,
            _ if paren_depth == 0 && bracket_depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        title.trim().to_string()
    } else {
        collapsed
    }
}

/// Extract the primary artist name, also trimming trailing `" and ..."` / `" feat. ..."`
/// credits reported by browser MediaSession metadata (e.g. `"Justice and SZA"` -> `"Justice"`).
pub fn primary_artist_loose(artist: &str) -> String {
    let mut base = lrclib::primary_artist(artist);
    for sep in [" and ", " feat. ", " ft. ", " feat ", " ft ", " with "] {
        if let Some(idx) = base.to_ascii_lowercase().find(sep) {
            let head = base[..idx].trim();
            if !head.is_empty() {
                base = head.to_string();
                break;
            }
        }
    }
    base
}

/// Build deduplicated, bounded LRCLIB `/api/search` queries from normalized metadata.
pub fn build_lrclib_search_queries(
    query: &TrackQuery,
    raw_query: &TrackQuery,
    is_browser: bool,
) -> Vec<TrackQuery> {
    const MAX_QUERIES: usize = 4;
    let mut out: Vec<TrackQuery> = Vec::with_capacity(MAX_QUERIES);
    let mut push_unique = |cand: TrackQuery| {
        if out.len() >= MAX_QUERIES || cand.title.trim().is_empty() {
            return;
        }
        let key_t = fold(&cand.title);
        let key_a = fold(&cand.artist);
        if key_t.is_empty() {
            return;
        }
        let dup = out
            .iter()
            .any(|e| fold(&e.title) == key_t && fold(&e.artist) == key_a);
        if !dup {
            out.push(cand);
        }
    };

    let primary = primary_artist_loose(&query.artist);
    let clean_t = strip_bracket_tags(&query.title);
    let clean_primary = TrackQuery {
        title: clean_t.clone(),
        artist: primary.clone(),
        album: String::new(),
        duration_s: query.duration_s,
    };

    // Prefer the full title + primary artist first, then bracket-stripped title + primary artist.
    push_unique(TrackQuery {
        title: query.title.clone(),
        artist: primary.clone(),
        album: String::new(),
        duration_s: query.duration_s,
    });
    if clean_t != query.title {
        push_unique(clean_primary);
    }

    // For browser tabs, also try "Artist - Song" / "Song - Artist" splits.
    if is_browser {
        for guess in lrclib::title_guesses(raw_query) {
            push_unique(TrackQuery {
                title: strip_bracket_tags(&guess.title),
                artist: primary_artist_loose(&guess.artist),
                album: String::new(),
                duration_s: query.duration_s,
            });
        }
    }

    // Last resort when artist credits are messy (e.g. channel name != artist): title only.
    if !primary.is_empty() {
        push_unique(TrackQuery {
            title: clean_t,
            artist: String::new(),
            album: String::new(),
            duration_s: query.duration_s,
        });
    }

    out
}

fn fetch_lrclib_record(
    query: &TrackQuery,
    raw_query: &TrackQuery,
    duration_s: u32,
    is_browser: bool,
) -> LrclibResult {
    let mut synced_fallback: Option<LrclibRecord> = None;
    let mut plain_fallback: Option<LrclibRecord> = None;
    let mut saw_network_error = false;

    // 1. Exact /api/get with title, artist, album, duration.
    match curl_get_text(
        &lrclib::get_url(query),
        "https://lrclib.net/api/",
        USER_AGENT,
        524_288,
    ) {
        HttpResult::Body(text) => {
            if let Ok(rec) = parse_get(&text) {
                if rec.has_full_synced() && lrclib::timing_fits(rec.duration, duration_s) {
                    return LrclibResult::Hit(rec);
                }
                if rec.has_full_synced() && synced_fallback.is_none() {
                    synced_fallback = Some(rec);
                } else if plain_fallback.is_none() && rec.has_full_plain() {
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
        match curl_get_text(
            &lrclib::get_url(&no_album),
            "https://lrclib.net/api/",
            USER_AGENT,
            524_288,
        ) {
            HttpResult::Body(text) => {
                if let Ok(rec) = parse_get(&text) {
                    if rec.has_full_synced() && lrclib::timing_fits(rec.duration, duration_s) {
                        return LrclibResult::Hit(rec);
                    }
                    if rec.has_full_synced() && synced_fallback.is_none() {
                        synced_fallback = Some(rec);
                    } else if plain_fallback.is_none() && rec.has_full_plain() {
                        plain_fallback = Some(rec);
                    }
                }
            }
            HttpResult::NotFound => {}
            HttpResult::Error => saw_network_error = true,
        }
    }

    // 3. Fuzzy /api/search with primary artist, bracket-stripped title, and browser title guesses.
    for sq in build_lrclib_search_queries(query, raw_query, is_browser) {
        match curl_get_text(
            &lrclib::search_url(&sq),
            "https://lrclib.net/api/",
            USER_AGENT,
            524_288,
        ) {
            HttpResult::Body(text) => {
                if let Ok(records) = parse_search(&text) {
                    if let Some(best) = lrclib::best_match(&records, &sq) {
                        if best.has_full_synced() && lrclib::timing_fits(best.duration, duration_s)
                        {
                            return LrclibResult::Hit(best.clone());
                        }
                        if best.has_full_synced() && synced_fallback.is_none() {
                            synced_fallback = Some(best.clone());
                        } else if plain_fallback.is_none() && best.has_full_plain() {
                            plain_fallback = Some(best.clone());
                        }
                    }
                }
            }
            HttpResult::NotFound => {}
            HttpResult::Error => saw_network_error = true,
        }
    }

    if let Some(rec) = synced_fallback {
        LrclibResult::Hit(rec)
    } else if let Some(rec) = plain_fallback {
        LrclibResult::PlainFallback(rec)
    } else if saw_network_error {
        LrclibResult::Error
    } else {
        LrclibResult::Miss
    }
}

enum YtResult {
    Hit(LrclibRecord),
    Miss,
    Error,
}

fn fetch_youtube_record(q: &TrackQuery, known_video_id: Option<&str>) -> YtResult {
    let video_id = match known_video_id {
        Some(id) => id.to_string(),
        None => {
            let search_q = if q.artist.trim().is_empty() {
                q.title.clone()
            } else {
                format!("{} {}", q.artist.trim(), q.title.trim())
            };
            let search_url = with_query(
                "https://www.youtube.com/results",
                &[("search_query", &search_q)],
            );
            let html = match curl_get_text(
                &search_url,
                "https://www.youtube.com/results",
                BROWSER_USER_AGENT,
                3 * 1024 * 1024,
            ) {
                HttpResult::Body(b) => b,
                HttpResult::NotFound => return YtResult::Miss,
                HttpResult::Error => return YtResult::Error,
            };
            match pick_youtube_search_video_id(&html, &q.title, &q.artist, q.duration_s) {
                Some(id) => id,
                None => return YtResult::Miss,
            }
        }
    };

    if !is_valid_video_id(&video_id) {
        return YtResult::Miss;
    }

    let body = yt_transcript::innertube_player_body(&video_id);
    let player_json = match curl_post_json(
        yt_transcript::PLAYER_URL,
        yt_transcript::ANDROID_USER_AGENT,
        &body,
        3 * 1024 * 1024,
    ) {
        HttpResult::Body(b) => b,
        HttpResult::NotFound => return YtResult::Miss,
        HttpResult::Error => return YtResult::Error,
    };

    let Some(track_url) = yt_transcript::parse_player_caption_url(&player_json) else {
        return YtResult::Miss;
    };
    if !track_url.starts_with("https://www.youtube.com/api/timedtext")
        && !track_url.starts_with("https://youtube.com/api/timedtext")
    {
        return YtResult::Miss;
    }

    let timed = match curl_get_text(
        &track_url,
        "https://",
        yt_transcript::ANDROID_USER_AGENT,
        2 * 1024 * 1024,
    ) {
        HttpResult::Body(b) => b,
        HttpResult::NotFound => return YtResult::Miss,
        HttpResult::Error => return YtResult::Error,
    };

    match yt_transcript::parse_transcript_to_record(&timed, q) {
        Some(rec) => YtResult::Hit(rec),
        None => YtResult::Miss,
    }
}

fn is_valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Extract and score `videoRenderer` candidates from YouTube's search page HTML.
pub fn pick_youtube_search_video_id(
    html: &str,
    want_title: &str,
    want_artist: &str,
    want_duration_s: u32,
) -> Option<String> {
    let marker = "var ytInitialData = ";
    let start = html.find(marker)? + marker.len();
    let end_rel = html[start..].find(";</script>")?;
    let json_slice = &html[start..start + end_rel];
    let root: Value = serde_json::from_str(json_slice).ok()?;

    let wt = fold(want_title);
    let wa = fold(want_artist);
    if wt.is_empty() {
        return None;
    }

    let mut best: Option<(i32, String)> = None;
    let mut stack: Vec<(&Value, u8)> = vec![(&root, 0)];
    while let Some((node, depth)) = stack.pop() {
        if depth > 24 {
            continue;
        }
        match node {
            Value::Object(map) => {
                if let Some(vr) = map.get("videoRenderer") {
                    if let Some((score, id)) = score_video_renderer(vr, &wt, &wa, want_duration_s) {
                        if score >= 60 && best.as_ref().is_none_or(|(s, _)| score > *s) {
                            best = Some((score, id));
                        }
                    }
                    continue;
                }
                for v in map.values() {
                    if matches!(v, Value::Object(_) | Value::Array(_)) {
                        stack.push((v, depth + 1));
                    }
                }
            }
            Value::Array(arr) => {
                for v in arr {
                    if matches!(v, Value::Object(_) | Value::Array(_)) {
                        stack.push((v, depth + 1));
                    }
                }
            }
            _ => {}
        }
    }
    best.map(|(_, id)| id)
}

fn score_video_renderer(
    vr: &Value,
    want_title: &str,
    want_artist: &str,
    want_duration_s: u32,
) -> Option<(i32, String)> {
    let id = vr.get("videoId")?.as_str()?;
    if !is_valid_video_id(id) {
        return None;
    }
    let title = join_runs(vr.get("title")?);
    let owner = vr
        .get("ownerText")
        .or_else(|| vr.get("longBylineText"))
        .map(join_runs)
        .unwrap_or_default();
    let cand_title = fold(&title);
    let cand_owner = fold(&owner);
    if cand_title.is_empty() {
        return None;
    }

    let mut score = 0i32;
    if cand_title == want_title {
        score += 50;
    } else if cand_title.contains(want_title) || want_title.contains(&cand_title) {
        score += 25;
    } else {
        return None;
    }

    if !want_artist.is_empty() && !cand_owner.is_empty() {
        if cand_owner == want_artist {
            score += 30;
        } else if cand_owner.contains(want_artist) || want_artist.contains(&cand_owner) {
            score += 15;
        }
    }

    if want_duration_s > 0 {
        if let Some(len_text) = vr
            .get("lengthText")
            .and_then(|v| v.get("simpleText"))
            .and_then(|v| v.as_str())
        {
            if let Some(cand_s) = parse_hms_duration(len_text) {
                let diff = cand_s.abs_diff(want_duration_s);
                if diff <= 3 {
                    score += 30;
                } else if diff <= 10 {
                    score += 10;
                } else if diff > 60 {
                    score -= 40;
                }
            }
        }
    }

    Some((score, id.to_string()))
}

fn join_runs(node: &Value) -> String {
    if let Some(s) = node.get("simpleText").and_then(|v| v.as_str()) {
        return s.to_string();
    }
    node.get("runs")
        .and_then(|v| v.as_array())
        .map(|runs| {
            runs.iter()
                .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

fn parse_hms_duration(raw: &str) -> Option<u32> {
    let mut total: u32 = 0;
    let mut parts = 0;
    for seg in raw.trim().split(':') {
        let n: u32 = seg.trim().parse().ok()?;
        total = total.checked_mul(60)?.checked_add(n)?;
        parts += 1;
    }
    (parts >= 2 && parts <= 3).then_some(total)
}

/// Convert an LRCLIB or YouTube transcript record into `Lyrics`.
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

fn curl_get_text(
    url: &str,
    allowed_prefix: &str,
    user_agent: &str,
    max_bytes: usize,
) -> HttpResult {
    if !url.starts_with(allowed_prefix) || url.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return HttpResult::Error;
    }
    let max_str = max_bytes.to_string();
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
            &max_str,
            "--user-agent",
            user_agent,
            "--write-out",
            "\n%{http_code}",
            "--",
            url,
        ])
        .output();
    parse_curl_output(output)
}

fn curl_post_json(url: &str, user_agent: &str, json_body: &str, max_bytes: usize) -> HttpResult {
    if !url.starts_with("https://www.youtube.com/youtubei/") {
        return HttpResult::Error;
    }
    let max_str = max_bytes.to_string();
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
            &max_str,
            "--user-agent",
            user_agent,
            "--header",
            "Content-Type: application/json",
            "--data-raw",
            json_body,
            "--write-out",
            "\n%{http_code}",
            "--",
            url,
        ])
        .output();
    parse_curl_output(output)
}

fn parse_curl_output(output: std::io::Result<std::process::Output>) -> HttpResult {
    let Ok(out) = output else {
        log::debug!("curl unavailable for lyrics/transcript lookup");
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
        if miss.v >= CACHE_LOOKUP_V
            && miss.miss_at > 0
            && now_unix.saturating_sub(miss.miss_at) < MISS_TTL_SECS
        {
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
    let Ok(json) = serde_json::to_string(&MissMarker {
        miss_at: now_unix,
        v: CACHE_LOOKUP_V,
    }) else {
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

    #[test]
    fn recognizes_browser_mpris_names() {
        assert!(is_browser_player(
            "org.mpris.MediaPlayer2.brave.instance75492"
        ));
        assert!(is_browser_player(
            "org.mpris.MediaPlayer2.chromium.instance1"
        ));
        assert!(is_browser_player(
            "org.mpris.MediaPlayer2.firefox.instance2"
        ));
        assert!(!is_browser_player("org.mpris.MediaPlayer2.spotify"));
        assert!(!is_browser_player("org.mpris.MediaPlayer2.vlc"));
    }

    #[test]
    fn picks_matching_youtube_video_from_search_html() {
        let html = r#"<script>var ytInitialData = {"contents":{"list":[{"videoRenderer":{"videoId":"wrong123456","title":{"runs":[{"text":"Unrelated Video"}]},"ownerText":{"runs":[{"text":"Other"}]},"lengthText":{"simpleText":"10:00"}}},{"videoRenderer":{"videoId":"zkECq8Cnlwo","title":{"runs":[{"text":"Give Me 100 min, I'll Make Networking Click Forever (3D Animated)"}]},"ownerText":{"runs":[{"text":"Zachary Huang"}]},"lengthText":{"simpleText":"1:51:58"}}}]}};</script>"#;
        let picked = pick_youtube_search_video_id(
            html,
            "Give Me 100 min, I'll Make Networking Click Forever (3D Animated)",
            "Zachary Huang",
            6717,
        );
        assert_eq!(picked.as_deref(), Some("zkECq8Cnlwo"));
        assert_eq!(
            pick_youtube_search_video_id(html, "Something Completely Different", "Nobody", 120),
            None
        );
    }

    #[test]
    fn parses_mm_ss_and_hh_mm_ss_durations() {
        assert_eq!(parse_hms_duration("3:27"), Some(207));
        assert_eq!(parse_hms_duration("1:51:58"), Some(6718));
        assert_eq!(parse_hms_duration("bad"), None);
    }

    #[test]
    fn strips_bracket_tags_and_builds_primary_artist_search_queries() {
        assert_eq!(
            strip_bracket_tags("Flower In A Hurricane [From GTAVI: Original Score]"),
            "Flower In A Hurricane"
        );
        assert_eq!(strip_bracket_tags("[Only Brackets]"), "[Only Brackets]");
        assert_eq!(
            primary_artist_loose("Justice, Tame Impala, SZA and Grand Theft Auto VI"),
            "Justice"
        );
        assert_eq!(primary_artist_loose("Justice and SZA"), "Justice");

        let raw = TrackQuery {
            title: "Flower In A Hurricane [From GTAVI: Original Score]".to_string(),
            artist: "Justice, Tame Impala, SZA and Grand Theft Auto VI".to_string(),
            album: "Album".to_string(),
            duration_s: 225,
        };
        let norm = normalize_query(&raw);
        let queries = build_lrclib_search_queries(&norm, &raw, true);
        assert!(queries.len() <= 4);
        assert!(queries
            .iter()
            .any(|q| q.title == "Flower In A Hurricane" && q.artist == "Justice"));
    }
}
