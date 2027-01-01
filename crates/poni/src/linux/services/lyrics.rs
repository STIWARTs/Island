//! Local and cached lyrics loader reusing `poni_core::lrc` and `poni_core::lrclib`.
//!
//! Loads:
//! 1. Cached LRCLIB JSON from `$XDG_CACHE_HOME/cutie/lyrics/<cache_key>.json`
//! 2. Sidecar `.lrc` files beside local `file://` audio tracks (if any)
//!
//! Online HTTPS fetching is not performed automatically here to keep the
//! backend binary lean and avoid unexpected network calls at rest.

use crate::linux::paths;
use poni_core::lrc::{parse_lrc, Lyrics};
use poni_core::lrclib::{cache_key, normalize_query, parse_get, TrackQuery};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_LYRICS_FILE_BYTES: u64 = 512 * 1024;

/// Try to load synced or plain lyrics for a track from local cache or sidecar.
pub fn load_local(
    title: &str,
    artist: &str,
    album: &str,
    duration_s: u32,
    track_url: &str,
) -> Option<Lyrics> {
    if title.trim().is_empty() {
        return None;
    }

    let query = normalize_query(&TrackQuery {
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        duration_s,
    });

    if let Some(lyrics) = load_from_cache(&query) {
        return Some(lyrics);
    }

    if let Some(path) = sidecar_lrc_path(track_url) {
        if let Some(lyrics) = load_lrc_file(&path) {
            return Some(lyrics);
        }
    }

    None
}

fn load_from_cache(query: &TrackQuery) -> Option<Lyrics> {
    let key = cache_key(query);
    let path = paths::lyrics_cache_dir().join(format!("{key}.json"));
    let meta = fs::metadata(&path).ok()?;
    if meta.len() > MAX_LYRICS_FILE_BYTES {
        return None;
    }
    let text = fs::read_to_string(&path).ok()?;
    let rec = parse_get(&text).ok()?;
    if let Some(synced) = rec
        .synced_lyrics
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let parsed = parse_lrc(synced);
        if !parsed.is_empty() {
            return Some(parsed);
        }
    }
    if let Some(plain) = rec.plain_lyrics.as_deref().filter(|s| !s.trim().is_empty()) {
        let parsed = Lyrics::plain(plain);
        if !parsed.is_empty() {
            return Some(parsed);
        }
    }
    None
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
}
