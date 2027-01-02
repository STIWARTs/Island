//! Linux Meeting notes recorder and transcription adapter.
//!
//! - Captures microphone audio on demand using `parecord` (PulseAudio/PipeWire).
//! - Transcribes locally with `whisper-cli` / `whisper-cpp` / `whisper` if
//!   installed, OR via an optional OpenAI-compatible `/v1/audio/transcriptions`
//!   endpoint using `curl`.
//! - Never runs at rest and degrades cleanly with clear install instructions.

use crate::linux::paths;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Active `parecord` recording handle.
pub struct ActiveRecording {
    pub path: PathBuf,
    pub started_unix: u64,
    child: Option<Child>,
}

impl ActiveRecording {
    pub fn stop(mut self) -> Result<PathBuf, String> {
        if let Some(mut child) = self.child.take() {
            unsafe {
                libc::kill(child.id() as libc::pid_t, libc::SIGINT);
            }
            let _ = child.wait();
        }
        if self.path.exists() {
            Ok(self.path.clone())
        } else {
            Err("Recording did not produce an audio file.".to_string())
        }
    }
}

impl Drop for ActiveRecording {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Directory storing recorded meeting audio and transcripts.
pub fn notes_dir() -> PathBuf {
    paths::data_dir().join("notes")
}

/// Detect whether `parecord` is available for mic capture.
pub fn recorder_available() -> bool {
    which("parecord").is_some()
}

/// Detect the local Whisper binary if configured or on `PATH`.
pub fn find_whisper_bin(configured: &str) -> Option<String> {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return Path::new(trimmed).exists().then(|| trimmed.to_string());
    }
    for name in ["whisper-cli", "whisper-cpp", "whisper"] {
        if which(name).is_some() {
            return Some(name.to_string());
        }
    }
    None
}

/// Start recording 16 kHz mono WAV audio via `parecord`.
pub fn start_recording() -> Result<ActiveRecording, String> {
    if !recorder_available() {
        return Err("parecord not found (install pulseaudio-utils or pipewire-pulse).".to_string());
    }
    let dir = notes_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create notes dir: {e}"))?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("meeting-{ts}.wav"));
    let child = Command::new("parecord")
        .args([
            "--file-format=wav",
            "--rate=16000",
            "--channels=1",
            "--format=s16le",
        ])
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to start parecord: {e}"))?;
    Ok(ActiveRecording {
        path,
        started_unix: ts,
        child: Some(child),
    })
}

/// Transcribe `audio_path` using local Whisper (default) or OpenAI-compatible API.
pub fn transcribe(
    audio_path: &Path,
    backend: &str,
    whisper_path: &str,
    whisper_model: &str,
    api_url: &str,
    api_key: &str,
) -> Result<String, String> {
    if !audio_path.exists() {
        return Err("Audio recording file not found.".to_string());
    }
    if backend == "api" {
        return transcribe_api(audio_path, api_url, api_key);
    }
    transcribe_local(audio_path, whisper_path, whisper_model)
}

fn transcribe_local(
    audio_path: &Path,
    whisper_path: &str,
    whisper_model: &str,
) -> Result<String, String> {
    let bin = find_whisper_bin(whisper_path).ok_or_else(|| {
        "Local whisper-cli not installed. Install whisper.cpp or switch backend to API in Notes settings.".to_string()
    })?;
    let model = whisper_model.trim();
    if model.is_empty() || !Path::new(model).exists() {
        return Err(
            "Set a valid Whisper model (.bin) path in Notes settings (e.g. ggml-base.en.bin)."
                .to_string(),
        );
    }
    let out_prefix = audio_path.with_extension("transcript");
    let out = Command::new(&bin)
        .args(["-m", model, "-f"])
        .arg(audio_path)
        .args(["-otxt", "-of"])
        .arg(&out_prefix)
        .arg("-np")
        .output()
        .map_err(|e| format!("Failed running {bin}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Whisper failed: {}", err.trim()));
    }
    let txt_path = out_prefix.with_extension("txt");
    let text = if txt_path.exists() {
        fs::read_to_string(&txt_path).unwrap_or_default()
    } else {
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let clean = text.trim().to_string();
    if clean.is_empty() {
        Err("Whisper returned an empty transcript.".to_string())
    } else {
        Ok(clean)
    }
}

fn transcribe_api(audio_path: &Path, api_url: &str, api_key: &str) -> Result<String, String> {
    let url = api_url.trim();
    let key = api_key.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Enter a valid transcription API URL in Notes settings.".to_string());
    }
    if key.is_empty() {
        return Err("Enter an API key in Notes settings.".to_string());
    }
    let model = if url.contains("groq.com") {
        "whisper-large-v3-turbo"
    } else {
        "whisper-1"
    };
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "120", "-X", "POST"])
        .arg("-H")
        .arg(format!("Authorization: Bearer {key}"))
        .arg("-F")
        .arg(format!("file=@{}", audio_path.display()))
        .arg("-F")
        .arg(format!("model={model}"))
        .arg(url)
        .output()
        .map_err(|e| format!("curl unavailable: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("API transcription failed: {}", err.trim()));
    }
    let body = String::from_utf8_lossy(&out.stdout);
    let parsed: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("Invalid API response: {e}"))?;
    let text = parsed
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if text.is_empty() {
        Err("API returned an empty transcript.".to_string())
    } else {
        Ok(text)
    }
}

fn which(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let full = dir.join(bin);
        if full.is_file() {
            return Some(full);
        }
    }
    None
}
