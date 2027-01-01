//! XDG autostart desktop entry management for Cutie on Linux.
//!
//! Writes `$XDG_CONFIG_HOME/autostart/cutie.desktop` (or `$PONI_HOME/autostart/`
//! when running under an isolated test home). Requires no root privileges.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const DESKTOP_FILENAME: &str = "cutie.desktop";
const DEFAULT_EXEC: &str = "/usr/bin/poni";

/// Path to the user's XDG autostart directory.
pub fn autostart_dir() -> PathBuf {
    if let Some(home) = env::var_os("PONI_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join("autostart");
    }
    if let Some(val) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(val);
        if p.is_absolute() {
            return p.join("autostart");
        }
    }
    if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join(".config").join("autostart");
    }
    env::temp_dir().join("cutie-autostart")
}

/// Path to the Cutie autostart `.desktop` entry.
pub fn desktop_path() -> PathBuf {
    autostart_dir().join(DESKTOP_FILENAME)
}

/// Determine the executable path written into the autostart entry.
fn resolve_exec_path() -> String {
    if Path::new(DEFAULT_EXEC).is_file() {
        return DEFAULT_EXEC.to_string();
    }
    env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(str::to_string))
        .filter(|s| !s.is_empty() && !s.contains('\n') && !s.contains('\r'))
        .unwrap_or_else(|| DEFAULT_EXEC.to_string())
}

/// Read whether autostart is currently enabled at `path`.
pub fn is_enabled_at(path: &Path) -> bool {
    let Ok(content) = fs::read_to_string(path) else {
        return false;
    };
    for raw in content.lines() {
        let line = raw.trim();
        if line.eq_ignore_ascii_case("Hidden=true")
            || line.eq_ignore_ascii_case("X-GNOME-Autostart-enabled=false")
        {
            return false;
        }
    }
    true
}

/// Read whether user autostart is currently enabled.
pub fn is_enabled() -> bool {
    is_enabled_at(&desktop_path())
}

/// Enable or disable autostart at `path` using `exec_path`.
pub fn set_enabled_at(path: &Path, enabled: bool, exec_path: &str) -> io::Result<()> {
    if !enabled {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
    }

    if exec_path.is_empty() || exec_path.contains('\n') || exec_path.contains('\r') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid executable path",
        ));
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let exec_field = if exec_path.contains(' ') {
        format!("\"{exec_path}\"")
    } else {
        exec_path.to_string()
    };

    let body = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Cutie\n\
         Comment=Cutie Dynamic Island background service\n\
         Exec={exec_field}\n\
         Terminal=false\n\
         Categories=Utility;\n\
         X-GNOME-Autostart-enabled=true\n"
    );

    let tmp_path = path.with_extension("desktop.tmp");
    fs::write(&tmp_path, body)?;
    fs::rename(&tmp_path, path)
}

/// Enable or disable user autostart.
pub fn set_enabled(enabled: bool) -> io::Result<()> {
    let path = desktop_path();
    let exec = resolve_exec_path();
    set_enabled_at(&path, enabled, &exec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_desktop_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        env::temp_dir()
            .join(format!("cutie-autostart-test-{name}-{nanos}"))
            .join("cutie.desktop")
    }

    #[test]
    fn enable_read_and_disable_desktop_entry() {
        let path = temp_desktop_path("roundtrip");
        assert!(!is_enabled_at(&path));

        set_enabled_at(&path, true, "/usr/bin/poni").unwrap();
        assert!(is_enabled_at(&path));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("Exec=/usr/bin/poni"));
        assert!(text.contains("X-GNOME-Autostart-enabled=true"));

        // Overwriting with Hidden=true disables detection.
        fs::write(&path, "[Desktop Entry]\nHidden=true\n").unwrap();
        assert!(!is_enabled_at(&path));

        set_enabled_at(&path, false, "/usr/bin/poni").unwrap();
        assert!(!is_enabled_at(&path));
        assert!(!path.exists());

        // Disabling when already absent is a no-op.
        set_enabled_at(&path, false, "/usr/bin/poni").unwrap();

        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn rejects_newline_in_exec_path() {
        let path = temp_desktop_path("bad-exec");
        assert!(set_enabled_at(&path, true, "/usr/bin/poni\nHidden=false").is_err());
        assert!(!path.exists());
    }
}
