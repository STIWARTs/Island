//! Battery and AC power reader using Linux sysfs (`/sys/class/power_supply`).
//!
//! Desktops without a battery are a normal state (`has_battery = false`).

use std::fs;
use std::path::Path;

/// Snapshot of system battery and AC adapter state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PowerSnapshot {
    pub has_battery: bool,
    pub capacity_pct: u8,
    pub status: String, // "Charging" | "Discharging" | "Full" | "Not charging" | ""
    pub on_ac: bool,
}

/// Read power supply information from `/sys/class/power_supply`.
pub fn read_power() -> PowerSnapshot {
    read_power_from(Path::new("/sys/class/power_supply"))
}

pub fn read_power_from(root: &Path) -> PowerSnapshot {
    let mut snap = PowerSnapshot::default();
    let Ok(entries) = fs::read_dir(root) else {
        return snap;
    };

    for entry in entries.flatten() {
        let dir = entry.path();
        let kind = read_trimmed(&dir.join("type"));
        match kind.as_str() {
            "Battery" => {
                // Skip peripheral HID/USB batteries if a system battery already exists.
                let scope = read_trimmed(&dir.join("scope"));
                if scope == "Device" {
                    continue;
                }
                if let Ok(cap) = read_trimmed(&dir.join("capacity")).parse::<u8>() {
                    snap.has_battery = true;
                    snap.capacity_pct = cap.min(100);
                    snap.status = read_trimmed(&dir.join("status"));
                }
            }
            "Mains" => {
                if read_trimmed(&dir.join("online")) == "1" {
                    snap.on_ac = true;
                }
            }
            _ => {}
        }
    }

    snap
}

fn read_trimmed(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_missing_directory_as_desktop_without_battery() {
        let snap = read_power_from(Path::new("/nonexistent/cutie-power-test"));
        assert!(!snap.has_battery);
        assert_eq!(snap.capacity_pct, 0);
        assert!(!snap.on_ac);
    }

    #[test]
    fn reads_battery_and_mains_from_sysfs_layout() {
        let dir = std::env::temp_dir().join(format!("cutie-power-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bat = dir.join("BAT0");
        let ac = dir.join("AC");
        fs::create_dir_all(&bat).unwrap();
        fs::create_dir_all(&ac).unwrap();
        fs::write(bat.join("type"), "Battery\n").unwrap();
        fs::write(bat.join("capacity"), "84\n").unwrap();
        fs::write(bat.join("status"), "Discharging\n").unwrap();
        fs::write(ac.join("type"), "Mains\n").unwrap();
        fs::write(ac.join("online"), "0\n").unwrap();

        let snap = read_power_from(&dir);
        assert!(snap.has_battery);
        assert_eq!(snap.capacity_pct, 84);
        assert_eq!(snap.status, "Discharging");
        assert!(!snap.on_ac);

        let _ = fs::remove_dir_all(&dir);
    }
}
