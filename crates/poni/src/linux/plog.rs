//! Rotating file logger for the Cutie Linux backend.
//!
//! Writes timestamped diagnostic lines to `$XDG_STATE_HOME/cutie/cutie.log`.
//! Callers must not pass personal content (song lyrics, clipboard text, secrets).

use crate::linux::clock;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_LOG_BYTES: u64 = 1_000_000;

static LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Initialize the rotating log file path.
pub fn init(path: PathBuf) {
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let _ = fs::rename(&path, path.with_extension("old.log"));
        }
    }
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(mut guard) = LOG_PATH.lock() {
        *guard = Some(path);
    }
}

/// Append a single formatted line to the log file.
pub fn write(level: &str, msg: &str) {
    let dt = clock::local_now();
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} [{level}] {msg}\n",
        dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
    );

    let path = LOG_PATH.lock().ok().and_then(|g| g.clone());
    if let Some(p) = path {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(p) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}
