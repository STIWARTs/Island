//! XDG-compliant file paths for Linux.

use std::env;
use std::path::PathBuf;

/// Get the config directory: $XDG_CONFIG_HOME/cutie or ~/.config/cutie
pub fn config_dir() -> PathBuf {
    env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            env::var("HOME")
                .map(|h| PathBuf::from(h).join(".config"))
                .unwrap_or_else(|_| PathBuf::from("/tmp"))
        })
        .join("cutie")
}

/// Get the data directory: $XDG_DATA_HOME/cutie or ~/.local/share/cutie
pub fn data_dir() -> PathBuf {
    env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            env::var("HOME")
                .map(|h| PathBuf::from(h).join(".local/share"))
                .unwrap_or_else(|_| PathBuf::from("/tmp"))
        })
        .join("cutie")
}

/// Get the cache directory: $XDG_CACHE_HOME/cutie or ~/.cache/cutie
pub fn cache_dir() -> PathBuf {
    env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            env::var("HOME")
                .map(|h| PathBuf::from(h).join(".cache"))
                .unwrap_or_else(|_| PathBuf::from("/tmp"))
        })
        .join("cutie")
}

/// Get the state directory: $XDG_STATE_HOME/cutie or ~/.local/state/cutie
pub fn state_dir() -> PathBuf {
    env::var("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            env::var("HOME")
                .map(|h| PathBuf::from(h).join(".local/state"))
                .unwrap_or_else(|_| PathBuf::from("/tmp"))
        })
        .join("cutie")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

pub fn store_path() -> PathBuf {
    config_dir().join("store.json")
}

pub fn log_path() -> PathBuf {
    state_dir().join("logs").join("cutie.log")
}

pub fn lyrics_cache_dir() -> PathBuf {
    cache_dir().join("lyrics")
}

pub fn apple_music_token_path() -> PathBuf {
    config_dir().join("apple_music_token.txt")
}

pub fn apple_music_web_token_path() -> PathBuf {
    config_dir().join("apple_music_web_token.txt")
}

pub fn phone_inbox_dir() -> PathBuf {
    data_dir().join("phone_inbox")
}

pub fn media_downloads_dir() -> PathBuf {
    env::var("XDG_DOWNLOAD_DIR")
        .or_else(|_| env::var("HOME").map(|h| format!("{}/Downloads", h)))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp"))
}

pub fn oyenza_link_path() -> PathBuf {
    config_dir().join("oyenza_link.json")
}

pub fn addons_dir() -> PathBuf {
    data_dir().join("addons")
}

pub fn ielts_dir() -> PathBuf {
    data_dir().join("ielts")
}

pub fn notes_audio_dir() -> PathBuf {
    data_dir().join("notes_audio")
}

pub fn notes_dir() -> PathBuf {
    env::var("XDG_DOCUMENTS_DIR")
        .or_else(|_| env::var("HOME").map(|h| format!("{}/Documents", h)))
        .map(PathBuf::from)
        .unwrap_or_else(|_| data_dir())
        .join("Cutie")
        .join("Notes")
}

pub fn paired_phones_path() -> PathBuf {
    config_dir().join("paired_phones.json")
}

pub fn oyenza_revoke_path() -> PathBuf {
    config_dir().join("oyenza_revoke.txt")
}

pub fn usage_key_path(name: &str) -> PathBuf {
    config_dir().join(format!("usage_key_{}.txt", name))
}

/// Ensure all required directories exist
pub fn ensure_dirs() -> std::io::Result<()> {
    std::fs::create_dir_all(config_dir())?;
    std::fs::create_dir_all(data_dir())?;
    std::fs::create_dir_all(cache_dir())?;
    std::fs::create_dir_all(state_dir())?;
    std::fs::create_dir_all(lyrics_cache_dir())?;
    std::fs::create_dir_all(phone_inbox_dir())?;
    std::fs::create_dir_all(addons_dir())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_under_home_or_tmp() {
        let home = env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        let config = config_dir();
        let data = data_dir();

        assert!(config.starts_with(&home) || config.starts_with("/tmp"));
        assert!(data.starts_with(&home) || data.starts_with("/tmp"));
        assert!(config.ends_with("cutie"));
        assert!(data.ends_with("cutie"));
    }
}
