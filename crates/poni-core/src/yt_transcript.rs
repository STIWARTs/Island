//! YouTube timed-caption parser for the Music page's synced transcript view.
//!
//! Extracts the video ID from a browser address-bar URL, requests/parses the
//! best caption track from YouTube's InnerTube `player` JSON (or watch page
//! HTML), and converts YouTube's `json3` or XML (`format="3"` / `srv3`)
//! timedtext response into an [`LrclibRecord`] with LRC timestamps so it flows
//! straight through the existing synced lyrics UI.

use crate::lrclib::{LrclibRecord, TrackQuery};
use serde_json::Value;

/// Android client User-Agent used with YouTube's InnerTube `player` endpoint.
pub const ANDROID_USER_AGENT: &str = "com.google.android.youtube/20.10.38 (Linux; U; Android 14)";
/// InnerTube player endpoint.
pub const PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player";

/// JSON body for `POST https://www.youtube.com/youtubei/v1/player`.
pub fn innertube_player_body(video_id: &str) -> String {
    format!(
        r#"{{"context":{{"client":{{"clientName":"ANDROID","clientVersion":"20.10.38"}}}},"videoId":"{video_id}"}}"#
    )
}

/// Extract an 11-character YouTube video ID from a watch, short, shorts, live,
/// or embed URL.
pub fn extract_video_id(raw: &str) -> Option<String> {
    let url = raw.trim();
    let no_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (host, path) = match no_scheme.split_once('/') {
        Some((h, p)) => (h.to_ascii_lowercase(), p),
        None => return None,
    };
    let host = host.split(':').next().unwrap_or(&host);
    let candidate = if host == "youtu.be" || host == "www.youtu.be" {
        path.split(['?', '#', '/']).next()
    } else if host == "youtube.com"
        || host == "www.youtube.com"
        || host == "m.youtube.com"
        || host == "music.youtube.com"
    {
        if let Some(rest) = path.strip_prefix("watch") {
            let query = rest.split_once('?').map(|(_, q)| q).unwrap_or("");
            query
                .split('#')
                .next()
                .unwrap_or("")
                .split('&')
                .find_map(|kv| kv.strip_prefix("v="))
        } else {
            ["shorts/", "live/", "embed/"].iter().find_map(|prefix| {
                path.strip_prefix(prefix)
                    .and_then(|r| r.split(['?', '#', '/']).next())
            })
        }
    } else {
        None
    }?;
    let id = candidate.trim();
    (id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then(|| id.to_string())
}

/// Find the best caption track `baseUrl` in an InnerTube `player` JSON response.
/// Prefers manual English, then auto-generated English, then the first track.
pub fn parse_player_caption_url(json: &str) -> Option<String> {
    let val: Value = serde_json::from_str(json).ok()?;
    let tracks = val
        .get("captions")?
        .get("playerCaptionsTracklistRenderer")?
        .get("captionTracks")?
        .as_array()?;
    pick_best_track_url(tracks)
}

/// Find the best caption track `baseUrl` in a YouTube watch page HTML.
pub fn parse_caption_track_url(html: &str) -> Option<String> {
    let marker = "\"captionTracks\":";
    let start = html.find(marker)? + marker.len();
    let bytes = html.as_bytes();
    if bytes.get(start) != Some(&b'[') {
        return None;
    }
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    let mut end = None;
    for (i, &b) in bytes[start..].iter().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = Some(start + i + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let slice = &html[start..end?];
    let tracks: Value = serde_json::from_str(slice).ok()?;
    pick_best_track_url(tracks.as_array()?)
}

fn pick_best_track_url(arr: &[Value]) -> Option<String> {
    if arr.is_empty() {
        return None;
    }
    let best = arr
        .iter()
        .find(|t| is_english(t) && !is_asr(t))
        .or_else(|| arr.iter().find(|t| is_english(t)))
        .or_else(|| arr.first())?;
    let base = best.get("baseUrl")?.as_str()?.trim();
    if base.is_empty() {
        return None;
    }
    Some(base.to_string())
}

fn is_english(t: &Value) -> bool {
    t.get("languageCode")
        .and_then(|v| v.as_str())
        .is_some_and(|c| c == "en" || c.starts_with("en-"))
}

fn is_asr(t: &Value) -> bool {
    t.get("kind").and_then(|v| v.as_str()) == Some("asr")
}

/// Parse either YouTube's `json3` timedtext or XML `format="3"` (`srv3`)
/// timedtext into an [`LrclibRecord`] with LRC timestamps.
pub fn parse_transcript_to_record(body: &str, q: &TrackQuery) -> Option<LrclibRecord> {
    let trimmed = body.trim_start();
    if trimmed.starts_with('{') {
        parse_json3_to_record(trimmed, q)
    } else if trimmed.starts_with('<') {
        parse_timedtext_xml_to_record(trimmed, q)
    } else {
        None
    }
}

/// Convert a YouTube `json3` timedtext response into an [`LrclibRecord`] with
/// LRC-formatted `synced_lyrics` and `plain_lyrics`.
pub fn parse_json3_to_record(body: &str, q: &TrackQuery) -> Option<LrclibRecord> {
    let val: Value = serde_json::from_str(body).ok()?;
    let events = val.get("events")?.as_array()?;
    let mut lines: Vec<(u64, String)> = Vec::new();
    for ev in events {
        let Some(ms) = ev.get("tStartMs").and_then(|v| v.as_u64()) else {
            continue;
        };
        let Some(segs) = ev.get("segs").and_then(|v| v.as_array()) else {
            continue;
        };
        let mut text = String::new();
        for seg in segs {
            if let Some(u) = seg.get("utf8").and_then(|v| v.as_str()) {
                text.push_str(u);
            }
        }
        push_line(&mut lines, ms, &text);
    }
    build_record(lines, q)
}

/// Convert YouTube's XML timedtext (`<p t="ms" ...>...</p>` with optional
/// nested `<s>` word spans) into an [`LrclibRecord`] with LRC timestamps.
pub fn parse_timedtext_xml_to_record(xml: &str, q: &TrackQuery) -> Option<LrclibRecord> {
    let mut lines: Vec<(u64, String)> = Vec::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<p ") {
        let after_p = &rest[pos + 3..];
        let Some(gt) = after_p.find('>') else { break };
        let attrs = &after_p[..gt];
        let inner_start = &after_p[gt + 1..];
        let Some(end_p) = inner_start.find("</p>") else {
            break;
        };
        let raw_inner = &inner_start[..end_p];
        if let Some(ms) = parse_attr_u64(attrs, "t") {
            let stripped = strip_tags(raw_inner);
            let decoded = unescape_xml(&stripped);
            push_line(&mut lines, ms, &decoded);
        }
        rest = &inner_start[end_p + 4..];
    }
    build_record(lines, q)
}

fn parse_attr_u64(attrs: &str, name: &str) -> Option<u64> {
    let pat = format!("{name}=\"");
    let start = attrs.find(&pat)? + pat.len();
    let end = attrs[start..].find('"')?;
    attrs[start..start + end].parse().ok()
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn unescape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';').filter(|&i| i <= 10) else {
            out.push('&');
            rest = after;
            continue;
        };
        let ent = &after[..semi];
        match ent {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if ent.starts_with("#x") => {
                if let Some(c) = u32::from_str_radix(&ent[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
                {
                    out.push(c);
                }
            }
            _ if ent.starts_with('#') => {
                if let Some(c) = ent[1..].parse::<u32>().ok().and_then(char::from_u32) {
                    out.push(c);
                }
            }
            _ => {
                out.push('&');
                out.push_str(ent);
                out.push(';');
            }
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    out
}

fn push_line(lines: &mut Vec<(u64, String)>, ms: u64, raw: &str) {
    let cleaned = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return;
    }
    if let Some((last_ms, last_text)) = lines.last() {
        if *last_ms == ms && *last_text == cleaned {
            return;
        }
    }
    lines.push((ms, cleaned));
}

fn build_record(mut lines: Vec<(u64, String)>, q: &TrackQuery) -> Option<LrclibRecord> {
    if lines.is_empty() {
        return None;
    }
    lines.sort_by_key(|(ms, _)| *ms);
    let mut lrc = String::new();
    let mut plain = String::new();
    for (ms, text) in &lines {
        let total_cs = ms / 10;
        let cs = total_cs % 100;
        let total_s = total_cs / 100;
        let s = total_s % 60;
        let m = total_s / 60;
        lrc.push_str(&format!("[{m:02}:{s:02}.{cs:02}] {text}\n"));
        plain.push_str(text);
        plain.push('\n');
    }
    Some(LrclibRecord {
        id: 0,
        track_name: q.title.clone(),
        artist_name: q.artist.clone(),
        album_name: None,
        duration: (q.duration_s > 0).then_some(q.duration_s as f64),
        instrumental: false,
        plain_lyrics: Some(plain.trim_end().to_string()),
        synced_lyrics: Some(lrc.trim_end().to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_video_ids_from_youtube_urls() {
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_video_id("youtube.com/watch?t=12&v=9bZkp7q19f0&list=PL123").as_deref(),
            Some("9bZkp7q19f0")
        );
        assert_eq!(
            extract_video_id("https://youtu.be/aqz-KE-bpKQ?t=5").as_deref(),
            Some("aqz-KE-bpKQ")
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/shorts/abcDEF123_-").as_deref(),
            Some("abcDEF123_-")
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/live/abcDEF123_-?feature=share").as_deref(),
            Some("abcDEF123_-")
        );
        assert_eq!(
            extract_video_id("https://example.com/watch?v=dQw4w9WgXcQ"),
            None
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=short"),
            None
        );
    }

    #[test]
    fn picks_manual_english_caption_track() {
        let html = r#"{"captionTracks":[{"baseUrl":"https://www.youtube.com/api/timedtext?v=1&lang=es","languageCode":"es"},{"baseUrl":"https://www.youtube.com/api/timedtext?v=1&lang=en&kind=asr","languageCode":"en","kind":"asr"},{"baseUrl":"https://www.youtube.com/api/timedtext?v=1&lang=en","languageCode":"en"}]}"#;
        assert_eq!(
            parse_caption_track_url(html).as_deref(),
            Some("https://www.youtube.com/api/timedtext?v=1&lang=en")
        );
    }

    #[test]
    fn parses_innertube_player_caption_url() {
        let json = r#"{"captions":{"playerCaptionsTracklistRenderer":{"captionTracks":[{"baseUrl":"https://www.youtube.com/api/timedtext?v=1&lang=en&kind=asr","languageCode":"en","kind":"asr"}]}}}"#;
        assert_eq!(
            parse_player_caption_url(json).as_deref(),
            Some("https://www.youtube.com/api/timedtext?v=1&lang=en&kind=asr")
        );
    }

    #[test]
    fn converts_json3_to_synced_lrc_record() {
        let json3 = r#"{"events":[
            {"tStartMs":1250,"segs":[{"utf8":"Hello "},{"utf8":"world"}]},
            {"tStartMs":65420,"segs":[{"utf8":"Welcome\n"},{"utf8":"back"}]}
        ]}"#;
        let q = TrackQuery {
            title: "Lecture 1".into(),
            artist: "Channel".into(),
            album: String::new(),
            duration_s: 120,
        };
        let rec = parse_transcript_to_record(json3, &q).unwrap();
        assert_eq!(
            rec.synced_lyrics.as_deref(),
            Some("[00:01.25] Hello world\n[01:05.42] Welcome back")
        );
        assert_eq!(
            rec.plain_lyrics.as_deref(),
            Some("Hello world\nWelcome back")
        );
    }

    #[test]
    fn converts_srv3_xml_to_synced_lrc_record() {
        let xml = r#"<?xml version="1.0" encoding="utf-8" ?><timedtext format="3"><body>
            <p t="40" d="4239" w="1"><s ac="0">it&#39;s</s><s t="200"> BERT &amp; GPT</s></p>
            <p t="65420" d="1000">Welcome back</p>
        </body></timedtext>"#;
        let q = TrackQuery {
            title: "BERT".into(),
            artist: "Umar Jamil".into(),
            album: String::new(),
            duration_s: 120,
        };
        let rec = parse_transcript_to_record(xml, &q).unwrap();
        assert_eq!(
            rec.synced_lyrics.as_deref(),
            Some("[00:00.04] it's BERT & GPT\n[01:05.42] Welcome back")
        );
        assert_eq!(
            rec.plain_lyrics.as_deref(),
            Some("it's BERT & GPT\nWelcome back")
        );
    }
}
