//! Local and OpenAI-compatible transcription backends for Meeting notes.
//!
//! Defaults to local `whisper.cpp` (`whisper-cli.exe -m <model> -f <wav> -nt`)
//! so recordings stay on this PC and require no account or API key. When
//! `settings.notes_backend == "api"`, uploads each WAV part to any
//! OpenAI-compatible `/v1/audio/transcriptions` endpoint (e.g. Groq or OpenAI).

use crate::events::{AppEvent, EventSink};
use crate::services::http::Client;
use poni_core::datetime::LocalDateTime;
use poni_core::notes::{self, Line, Notes, Problem, Reply, Saved};
use poni_core::settings::Settings;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Transcribe all recorded WAV parts on a background thread, save Markdown to
/// `out_dir`, remove temporary audio only on success, and report via `AppEvent::Notes`.
pub fn send_local(
    parts: Vec<PathBuf>,
    audio_dir: PathBuf,
    secs: f64,
    started: LocalDateTime,
    out_dir: PathBuf,
    settings: Settings,
    sink: &EventSink,
) {
    let sink = sink.clone();
    let _ = std::thread::Builder::new()
        .name("poni-notes-local".into())
        .spawn(move || {
            let total = parts.len() as u32;
            let mut combined = Vec::new();
            for (idx, part) in parts.iter().enumerate() {
                sink.send(AppEvent::Notes(Box::new(Reply::Sent {
                    sent: idx as u32,
                    parts: total,
                })));
                match transcribe(part, &settings) {
                    Ok(text) => combined.push((idx as f64 * notes::PART_SECS as f64, text)),
                    Err(msg) => {
                        crate::pwarn!("notes local: {msg}");
                        sink.send(AppEvent::Notes(Box::new(Reply::Failed(Problem::Local(
                            msg,
                        )))));
                        return;
                    }
                }
            }
            sink.send(AppEvent::Notes(Box::new(Reply::Writing)));
            let transcript: Vec<Line> = combined
                .into_iter()
                .map(|(t, text)| Line {
                    t,
                    who: "Speaker".into(),
                    text,
                })
                .collect();
            let full_text = transcript
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let summary_line = if full_text.chars().count() > 200 {
                format!(
                    "{}…",
                    full_text.chars().take(200).collect::<String>().trim_end()
                )
            } else {
                full_text
            };
            let title = format!(
                "Meeting {:04}-{:02}-{:02} {:02}:{:02}",
                started.year, started.month, started.day, started.hour, started.minute
            );
            let parsed = Notes {
                title,
                lang: "auto".into(),
                summary: vec![summary_line],
                decisions: Vec::new(),
                actions: Vec::new(),
                topics: Vec::new(),
                transcript,
                secs: secs.max(1.0).round() as u32,
            };
            if let Err(e) = std::fs::create_dir_all(&out_dir) {
                sink.send(AppEvent::Notes(Box::new(Reply::Failed(Problem::Local(
                    format!("Could not create Notes folder: {e}"),
                )))));
                return;
            }
            let file_path = out_dir.join(format!(
                "Meeting-{:04}-{:02}-{:02}-{:02}{:02}.md",
                started.year, started.month, started.day, started.hour, started.minute
            ));
            let md = notes::markdown(&parsed, &started, true);
            if let Err(e) = std::fs::write(&file_path, md) {
                sink.send(AppEvent::Notes(Box::new(Reply::Failed(Problem::Local(
                    format!("Could not save notes file: {e}"),
                )))));
                return;
            }
            let _ = std::fs::remove_dir_all(&audio_dir);
            let saved = Saved {
                notes: parsed,
                file: file_path.to_string_lossy().into_owned(),
                started,
            };
            sink.send(AppEvent::Notes(Box::new(Reply::Saved(Box::new(saved)))));
        });
}

/// Transcribe `wav_path` using the configured backend (`"local"` by default).
pub fn transcribe(wav_path: &Path, settings: &Settings) -> Result<String, String> {
    if settings.notes_backend == "api" {
        transcribe_api(wav_path, &settings.notes_api_url, &settings.notes_api_key)
    } else {
        transcribe_local(
            wav_path,
            &settings.notes_whisper_path,
            &settings.notes_whisper_model,
        )
    }
}

/// Transcribe `wav_path` locally with `whisper.cpp` (`whisper-cli`).
pub fn transcribe_local(
    wav_path: &Path,
    whisper_path: &str,
    model_path: &str,
) -> Result<String, String> {
    let bin = if whisper_path.trim().is_empty() {
        "whisper-cli"
    } else {
        whisper_path.trim()
    };
    if model_path.trim().is_empty() {
        return Err("Set the Whisper .bin model path in Notes Settings, or switch to API.".into());
    }
    let mut cmd = Command::new(bin);
    cmd.args(["-m", model_path.trim(), "-f"])
        .arg(wav_path)
        .arg("-nt");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| {
        format!(
            "Could not run {bin} ({e}). Set whisper-cli path in Notes Settings, or switch to API."
        )
    })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("whisper-cli failed: {}", stderr.trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        Err("whisper-cli returned an empty transcript.".into())
    } else {
        Ok(text)
    }
}

/// Transcribe `wav_path` via an OpenAI-compatible `/v1/audio/transcriptions` API.
pub fn transcribe_api(wav_path: &Path, api_url: &str, api_key: &str) -> Result<String, String> {
    let url = api_url.trim();
    if url.is_empty() {
        return Err("Set the API endpoint URL in Notes Settings.".into());
    }
    if api_key.trim().is_empty() {
        return Err("Set your API key in Notes Settings.".into());
    }
    let audio = std::fs::read(wav_path).map_err(|e| format!("Could not read recording: {e}"))?;
    let boundary = "----OyenzaLocalNotesBoundary7f3a";
    let model = if url.contains("groq.com") {
        "whisper-large-v3-turbo"
    } else {
        "whisper-1"
    };
    let mut body = Vec::with_capacity(audio.len() + 512);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{model}\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
    body.extend_from_slice(&audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let _com = crate::services::http::MtaGuard::new();
    let client = Client::uncached("Cutie/1.0").map_err(|e| e.to_string())?;
    let auth = format!("Bearer {}", api_key.trim());
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let resp = client
        .post_bytes(
            url,
            &[("Authorization", &auth)],
            &body,
            &content_type,
            Duration::from_secs(120),
        )
        .map_err(|e| e.to_string())?;
    if resp.status != 200 {
        return Err(format!("API HTTP {}: {}", resp.status, resp.body.trim()));
    }
    let parsed: serde_json::Value =
        serde_json::from_str(&resp.body).map_err(|e| format!("Invalid API response: {e}"))?;
    parsed
        .get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "API response did not contain a transcript.".into())
}
