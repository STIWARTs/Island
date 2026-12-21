//! Local and OpenAI-compatible transcription backends for Meeting notes.
//!
//! Defaults to local `whisper.cpp` (`whisper-cli.exe -m <model> -f <wav> -nt`)
//! so recordings stay on this PC and require no account or API key. When
//! `settings.notes_backend == "api"`, uploads the WAV file to any
//! OpenAI-compatible `/v1/audio/transcriptions` endpoint (e.g. Groq or OpenAI).

use crate::services::http::Client;
use poni_core::settings::Settings;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Transcribe `wav_path` using the configured backend (`"local"` by default).
pub fn transcribe(wav_path: &Path, settings: &Settings) -> Result<String, String> {
    if settings.notes_backend == "api" {
        transcribe_api(wav_path, &settings.notes_api_url, &settings.notes_api_key)
    } else {
        transcribe_local(wav_path, &settings.notes_whisper_path, &settings.notes_whisper_model)
    }
}

/// Transcribe `wav_path` locally with `whisper.cpp` (`whisper-cli`).
pub fn transcribe_local(wav_path: &Path, whisper_path: &str, model_path: &str) -> Result<String, String> {
    let bin = if whisper_path.trim().is_empty() { "whisper-cli" } else { whisper_path.trim() };
    if model_path.trim().is_empty() {
        return Err("Set notes_whisper_model in settings.json to a Whisper .bin model path.".into());
    }
    let mut cmd = Command::new(bin);
    cmd.args(["-m", model_path.trim(), "-f"])
        .arg(wav_path)
        .arg("-nt");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .map_err(|e| format!("Could not run {bin} ({e}). Install whisper.cpp or switch notes_backend to \"api\"."))?;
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
        return Err("Set notes_api_url in settings.json.".into());
    }
    if api_key.trim().is_empty() {
        return Err("Set notes_api_key in settings.json.".into());
    }
    let audio = std::fs::read(wav_path).map_err(|e| format!("Could not read recording: {e}"))?;
    let boundary = "----OyenzaLocalNotesBoundary7f3a";
    let model = if url.contains("groq.com") { "whisper-large-v3-turbo" } else { "whisper-1" };
    let mut body = Vec::with_capacity(audio.len() + 512);
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{model}\r\n").as_bytes());
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
    body.extend_from_slice(&audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let client = Client::uncached("OyenzaStudioLocal/1.0").map_err(|e| e.to_string())?;
    let auth = format!("Bearer {}", api_key.trim());
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let resp = client
        .post_bytes(url, &[("Authorization", &auth)], &body, &content_type, Duration::from_secs(120))
        .map_err(|e| e.to_string())?;
    if resp.status != 200 {
        return Err(format!("Transcription API returned HTTP {}: {}", resp.status, resp.body.trim()));
    }
    let parsed: serde_json::Value = serde_json::from_str(&resp.body).map_err(|e| format!("Invalid API response: {e}"))?;
    parsed
        .get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "API response did not contain a transcript.".into())
}
