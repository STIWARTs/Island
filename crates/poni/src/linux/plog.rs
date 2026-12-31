//! Tiny file logger for Linux: ~/.local/state/cutie/logs/cutie.log

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

static LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn init(path: PathBuf) {
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 1_000_000 {
            let _ = fs::rename(&path, path.with_extension("old.log"));
        }
    }
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(mut g) = LOG_PATH.lock() {
        *g = Some(path);
    }
}

pub fn write(level: &str, msg: &str) {
    use std::time::SystemTime;

    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap();
    let secs = now.as_secs();

    // Simple timestamp calculation
    let days_since_epoch = secs / 86400;
    let time_of_day = secs % 86400;
    let hour = (time_of_day / 3600) as u8;
    let minute = ((time_of_day % 3600) / 60) as u8;
    let second = (time_of_day % 60) as u8;

    // Approximate date (good enough for logging)
    let year = 1970 + (days_since_epoch / 365) as u16;
    let month = ((days_since_epoch % 365) / 30) as u8 + 1;
    let day = ((days_since_epoch % 365) % 30) as u8 + 1;

    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} [{level}] {msg}\n",
        year, month, day, hour, minute, second
    );

    if cfg!(debug_assertions) {
        eprint!("{line}");
    }

    let path = LOG_PATH.lock().ok().and_then(|g| g.clone());
    if let Some(p) = path {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(p) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

#[macro_export]
macro_rules! pinfo {
    ($($t:tt)*) => { $crate::plog::write("INFO", &format!($($t)*)) };
}

#[macro_export]
macro_rules! pwarn {
    ($($t:tt)*) => { $crate::plog::write("WARN", &format!($($t)*)) };
}

#[macro_export]
macro_rules! perror {
    ($($t:tt)*) => { $crate::plog::write("ERROR", &format!($($t)*)) };
}
