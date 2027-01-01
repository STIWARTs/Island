//! On-demand audio volume control using WirePlumber (`wpctl`).
//!
//! Zero background polling: invokes `wpctl` only when requested by an explicit
//! user command, with strictly validated numeric arguments.

use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioSnapshot {
    pub available: bool,
    pub volume_pct: u8,
    pub muted: bool,
}

/// Check if `wpctl` is installed on PATH.
pub fn audio_control_available() -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| Path::new(&dir.join("wpctl")).is_file())
}

/// Read default sink volume and mute state via `wpctl get-volume @DEFAULT_AUDIO_SINK@`.
pub fn read_volume() -> AudioSnapshot {
    if !audio_control_available() {
        return AudioSnapshot::default();
    }
    let Ok(out) = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
    else {
        return AudioSnapshot::default();
    };
    if !out.status.success() {
        return AudioSnapshot::default();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_wpctl_volume(&text)
}

/// Set default sink volume (clamped to 0..=100%).
pub fn set_volume(pct: u8) -> bool {
    if !audio_control_available() {
        return false;
    }
    let clamped = pct.min(100);
    let arg = format!("{:.2}", (clamped as f32) / 100.0);
    Command::new("wpctl")
        .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &arg])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Toggle default sink mute state.
pub fn toggle_mute() -> bool {
    if !audio_control_available() {
        return false;
    }
    Command::new("wpctl")
        .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Parse `wpctl get-volume` output such as `Volume: 0.65` or `Volume: 0.40 [MUTED]`.
pub fn parse_wpctl_volume(text: &str) -> AudioSnapshot {
    let trimmed = text.trim();
    let muted = trimmed.contains("[MUTED]");
    let Some(rest) = trimmed.strip_prefix("Volume:") else {
        return AudioSnapshot::default();
    };
    let Some(num_str) = rest.split_whitespace().next() else {
        return AudioSnapshot::default();
    };
    let Ok(val) = num_str.parse::<f32>() else {
        return AudioSnapshot::default();
    };
    let pct = (val * 100.0).round().clamp(0.0, 150.0) as u8;
    AudioSnapshot {
        available: true,
        volume_pct: pct,
        muted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_output() {
        let a = parse_wpctl_volume("Volume: 0.65\n");
        assert_eq!(
            a,
            AudioSnapshot {
                available: true,
                volume_pct: 65,
                muted: false
            }
        );

        let b = parse_wpctl_volume("Volume: 0.40 [MUTED]\n");
        assert_eq!(
            b,
            AudioSnapshot {
                available: true,
                volume_pct: 40,
                muted: true
            }
        );

        assert!(!parse_wpctl_volume("unexpected").available);
    }
}
