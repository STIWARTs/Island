//! XDG Base Directory paths for the Cutie Linux backend.
//!
//! Follows the XDG specification and respects `PONI_HOME` for isolated tests,
//! preserving `settings.json` and `data.json` filenames used across platforms.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const APP_DIR: &str = "cutie";

fn poni_home() -> Option<PathBuf> {
    env::var_os("PONI_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn xdg_dir(var: &str, fallback_suffix: &str) -> PathBuf {
    if let Some(home) = poni_home() {
        return home;
    }
    if let Some(val) = env::var_os(var).filter(|v| !v.is_empty()) {
        let p = PathBuf::from(val);
        if p.is_absolute() {
            return p.join(APP_DIR);
        }
    }
    if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join(fallback_suffix).join(APP_DIR);
    }
    env::temp_dir().join(APP_DIR)
}

/// Configuration directory: `$XDG_CONFIG_HOME/cutie` or `~/.config/cutie`.
pub fn config_dir() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
}

/// Data directory: `$XDG_DATA_HOME/cutie` or `~/.local/share/cutie`.
pub fn data_dir() -> PathBuf {
    xdg_dir("XDG_DATA_HOME", ".local/share")
}

/// Cache directory: `$XDG_CACHE_HOME/cutie` or `~/.cache/cutie`.
pub fn cache_dir() -> PathBuf {
    xdg_dir("XDG_CACHE_HOME", ".cache")
}

/// State directory (logs, runtime state): `$XDG_STATE_HOME/cutie` or `~/.local/state/cutie`.
pub fn state_dir() -> PathBuf {
    xdg_dir("XDG_STATE_HOME", ".local/state")
}

/// Settings file path (`settings.json`), matching Windows and macOS naming.
pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// Persistent data store path (`data.json`), matching Windows and macOS naming.
pub fn store_path() -> PathBuf {
    data_dir().join("data.json")
}

/// Rotating backend log file path.
pub fn log_path() -> PathBuf {
    state_dir().join("cutie.log")
}

/// Lyrics cache directory.
pub fn lyrics_cache_dir() -> PathBuf {
    cache_dir().join("lyrics")
}

/// Received Phone Drop files directory.
pub fn phone_inbox_dir() -> PathBuf {
    if let Some(home) = poni_home() {
        return home.join("inbox");
    }
    if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join("Downloads").join("Cutie");
    }
    env::temp_dir().join(APP_DIR).join("inbox")
}

/// Add-on assets directory.
pub fn addons_dir() -> PathBuf {
    data_dir().join("addons")
}

/// Ensure all standard backend directories exist.
pub fn ensure_dirs() -> io::Result<()> {
    for dir in [config_dir(), data_dir(), cache_dir(), state_dir()] {
        ensure_dir(&dir)?;
    }
    Ok(())
}

fn ensure_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn poni_home_overrides_all_xdg_dirs() {
        let _guard = ENV_LOCK.lock().unwrap();
        let prev_home = env::var_os("PONI_HOME");
        env::set_var("PONI_HOME", "/tmp/cutie-test-home");

        assert_eq!(config_dir(), PathBuf::from("/tmp/cutie-test-home"));
        assert_eq!(data_dir(), PathBuf::from("/tmp/cutie-test-home"));
        assert_eq!(cache_dir(), PathBuf::from("/tmp/cutie-test-home"));
        assert_eq!(state_dir(), PathBuf::from("/tmp/cutie-test-home"));
        assert_eq!(
            settings_path(),
            PathBuf::from("/tmp/cutie-test-home/settings.json")
        );
        assert_eq!(
            store_path(),
            PathBuf::from("/tmp/cutie-test-home/data.json")
        );

        match prev_home {
            Some(v) => env::set_var("PONI_HOME", v),
            None => env::remove_var("PONI_HOME"),
        }
    }

    #[test]
    fn xdg_vars_are_honored_when_absolute() {
        let _guard = ENV_LOCK.lock().unwrap();
        let prev_poni = env::var_os("PONI_HOME");
        let prev_cfg = env::var_os("XDG_CONFIG_HOME");
        let prev_data = env::var_os("XDG_DATA_HOME");
        let prev_cache = env::var_os("XDG_CACHE_HOME");
        let prev_state = env::var_os("XDG_STATE_HOME");

        env::remove_var("PONI_HOME");
        env::set_var("XDG_CONFIG_HOME", "/tmp/xdg-cfg");
        env::set_var("XDG_DATA_HOME", "/tmp/xdg-data");
        env::set_var("XDG_CACHE_HOME", "/tmp/xdg-cache");
        env::set_var("XDG_STATE_HOME", "/tmp/xdg-state");

        assert_eq!(config_dir(), PathBuf::from("/tmp/xdg-cfg/cutie"));
        assert_eq!(data_dir(), PathBuf::from("/tmp/xdg-data/cutie"));
        assert_eq!(cache_dir(), PathBuf::from("/tmp/xdg-cache/cutie"));
        assert_eq!(state_dir(), PathBuf::from("/tmp/xdg-state/cutie"));

        // Relative XDG path must be ignored per XDG Base Directory Specification.
        env::set_var("XDG_CONFIG_HOME", "relative/path");
        assert!(config_dir().is_absolute());

        for (k, prev) in [
            ("PONI_HOME", prev_poni),
            ("XDG_CONFIG_HOME", prev_cfg),
            ("XDG_DATA_HOME", prev_data),
            ("XDG_CACHE_HOME", prev_cache),
            ("XDG_STATE_HOME", prev_state),
        ] {
            match prev {
                Some(v) => env::set_var(k, v),
                None => env::remove_var(k),
            }
        }
    }
}
