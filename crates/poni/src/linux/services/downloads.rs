//! On-demand Linux media downloader using `yt-dlp`.
//!
//! Saves directly into the user's Downloads directory and never runs at rest.

use crate::linux::paths;
use std::path::PathBuf;
use std::process::Command;

/// Check whether `yt-dlp` is available on PATH.
pub fn available() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|d| d.join("yt-dlp").is_file())
}

/// Build `yt-dlp` arguments for the selected quality (`best`, `1080`, `720`, `480`, `360`, `audio`).
pub fn ytdlp_args(url: &str, quality: &str, out_dir: &std::path::Path) -> Vec<String> {
    let mut args = vec!["--no-playlist".to_string(), "--newline".to_string()];
    match quality {
        "audio" => {
            args.extend([
                "-f".to_string(),
                "bestaudio/best".to_string(),
                "-x".to_string(),
                "--audio-format".to_string(),
                "mp3".to_string(),
            ]);
        }
        "1080" | "720" | "480" | "360" => {
            args.extend([
                "-f".to_string(),
                format!("bv*[height<={quality}]+ba/b[height<={quality}]/b"),
            ]);
        }
        _ => {
            args.extend(["-f".to_string(), "bv*+ba/b".to_string()]);
        }
    }
    args.extend([
        "-o".to_string(),
        out_dir
            .join("%(title)s.%(ext)s")
            .to_string_lossy()
            .into_owned(),
        "--".to_string(),
        url.to_string(),
    ]);
    args
}

/// Download `url` into `~/Downloads` using `yt-dlp`.
pub fn download(url: &str, quality: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Enter an http:// or https:// media URL.".to_string());
    }
    if !available() {
        return Err("yt-dlp is not installed. Run: sudo apt install yt-dlp".to_string());
    }
    let out_dir: PathBuf = paths::phone_inbox_dir();
    let _ = std::fs::create_dir_all(&out_dir);
    let args = ytdlp_args(trimmed, quality, &out_dir);
    let out = Command::new("yt-dlp")
        .args(&args)
        .output()
        .map_err(|e| format!("Failed running yt-dlp: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail = err.lines().last().unwrap_or("download failed").trim();
        return Err(format!("yt-dlp error: {tail}"));
    }
    Ok(format!("Saved to {}", out_dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_quality_arguments() {
        let args = ytdlp_args("https://example.com/v", "720", std::path::Path::new("/tmp"));
        assert!(args.iter().any(|a| a.contains("height<=720")));
        let audio = ytdlp_args(
            "https://example.com/v",
            "audio",
            std::path::Path::new("/tmp"),
        );
        assert!(audio.contains(&"-x".to_string()));
    }
}
