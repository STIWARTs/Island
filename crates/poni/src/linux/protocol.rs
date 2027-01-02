//! D-Bus protocol constants, validation rules, and state models.
//!
//! Kept independent of `zbus` I/O so validation and XML contract checks run
//! as fast pure unit tests.

use std::collections::BTreeMap;

pub const BUS_NAME: &str = "com.oyenza.Cutie";
pub const OBJECT_PATH: &str = "/com/oyenza/Cutie";
pub const INTERFACE_NAME: &str = "com.oyenza.Cutie1";

pub const PROTOCOL_MAJOR: u32 = 1;
pub const PROTOCOL_MINOR: u32 = 0;

pub const MAX_COMMAND_LEN: usize = 64;
pub const MAX_ARGS: usize = 16;
pub const MAX_ARG_KEY_LEN: usize = 64;
pub const MAX_ARG_STRING_LEN: usize = 4096;

/// Allowlisted UI pages reported and accepted by the backend.
pub const ALLOWED_PAGES: &[&str] = &[
    "clock",
    "today",
    "focus",
    "tasks",
    "music",
    "shelf",
    "clipboard",
    "ai",
    "oyen",
    "health",
    "notes",
    "script",
    "downloads",
    "system",
    "caffeine",
    "addons",
    "settings",
];

/// Error codes returned by `ExecuteCommand` and `SetUiState`.
pub mod err {
    pub const OK: &str = "";
    pub const INVALID_COMMAND: &str = "invalid_command";
    pub const UNKNOWN_COMMAND: &str = "unknown_command";
    pub const INVALID_ARGS: &str = "invalid_args";
    pub const TOO_LARGE: &str = "too_large";
    pub const UNAVAILABLE: &str = "unavailable";
    #[allow(dead_code)]
    pub const INTERNAL: &str = "internal";
}

/// Command validation result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandResult {
    pub accepted: bool,
    pub error_code: String,
    pub message: String,
}

impl CommandResult {
    pub fn ok(message: impl Into<String>) -> Self {
        Self {
            accepted: true,
            error_code: err::OK.to_string(),
            message: message.into(),
        }
    }

    pub fn err(code: &str, message: impl Into<String>) -> Self {
        Self {
            accepted: false,
            error_code: code.to_string(),
            message: message.into(),
        }
    }

    pub fn into_tuple(self) -> (bool, String, String) {
        (self.accepted, self.error_code, self.message)
    }
}

/// Validate a D-Bus command identifier (`[a-z0-9_.-]`, non-empty, bounded length).
pub fn validate_command_name(cmd: &str) -> Result<(), CommandResult> {
    if cmd.is_empty() {
        return Err(CommandResult::err(
            err::INVALID_COMMAND,
            "Command name must not be empty",
        ));
    }
    if cmd.len() > MAX_COMMAND_LEN {
        return Err(CommandResult::err(
            err::TOO_LARGE,
            "Command name exceeds maximum length",
        ));
    }
    if !cmd
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
    {
        return Err(CommandResult::err(
            err::INVALID_COMMAND,
            "Command name contains disallowed characters",
        ));
    }
    Ok(())
}

/// Validate argument map size and key format before command dispatch.
pub fn validate_arg_keys<'a>(
    count: usize,
    keys: impl IntoIterator<Item = &'a str>,
) -> Result<(), CommandResult> {
    if count > MAX_ARGS {
        return Err(CommandResult::err(
            err::TOO_LARGE,
            "Too many command arguments",
        ));
    }
    for key in keys {
        if key.is_empty() || key.len() > MAX_ARG_KEY_LEN {
            return Err(CommandResult::err(
                err::INVALID_ARGS,
                "Invalid argument key length",
            ));
        }
        if !key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(CommandResult::err(
                err::INVALID_ARGS,
                "Argument key contains disallowed characters",
            ));
        }
    }
    Ok(())
}

/// Validate a string argument value length.
pub fn validate_string_len(val: &str) -> Result<(), CommandResult> {
    if val.len() > MAX_ARG_STRING_LEN {
        return Err(CommandResult::err(
            err::TOO_LARGE,
            "String argument exceeds maximum length",
        ));
    }
    Ok(())
}

/// Return true if `page` is an allowlisted page identifier.
pub fn is_valid_page(page: &str) -> bool {
    ALLOWED_PAGES.contains(&page)
}

/// Build the initial feature capability map for the current build.
pub fn initial_capabilities() -> BTreeMap<String, bool> {
    let mut caps = BTreeMap::new();
    caps.insert("clock".to_string(), true);
    caps.insert("focus".to_string(), true);
    caps.insert("tasks".to_string(), true);
    caps.insert("media".to_string(), true);
    caps.insert("lyrics".to_string(), true);
    caps.insert(
        "audio".to_string(),
        crate::linux::services::audio::audio_control_available(),
    );
    caps.insert("bluetooth".to_string(), false); // Updated lazily on BlueZ check.
    caps.insert(
        "battery".to_string(),
        crate::linux::services::power::read_power().has_battery,
    );
    caps.insert("system".to_string(), true);
    caps.insert("gpu".to_string(), false); // Updated when sysfs reports gpu_busy_percent.
    caps.insert("clipboard".to_string(), false); // Explicit opt-in only.
    caps.insert("shelf".to_string(), true);
    caps.insert("caffeine".to_string(), true);
    caps.insert("phonedrop".to_string(), true);
    caps.insert("ai".to_string(), true);
    caps.insert("oyen".to_string(), true);
    caps.insert("calendar".to_string(), true);
    caps.insert("health".to_string(), true);
    caps.insert(
        "notes".to_string(),
        crate::linux::services::notes::recorder_available(),
    );
    caps.insert(
        "script".to_string(),
        crate::linux::services::script::available(),
    );
    caps.insert(
        "downloads".to_string(),
        crate::linux::services::downloads::available(),
    );
    caps.insert("diorama".to_string(), true);
    caps.insert("addons".to_string(), true);
    caps
}

/// Check protocol compatibility (same major version required, additive minor allowed).
#[allow(dead_code)]
pub fn is_protocol_compatible(client_major: u32, _client_minor: u32) -> bool {
    client_major == PROTOCOL_MAJOR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_command_names_pass() {
        for cmd in [
            "ping",
            "quit",
            "focus.start",
            "media.play_pause",
            "ui-reset",
            "task.add",
        ] {
            assert!(validate_command_name(cmd).is_ok(), "should allow {cmd}");
        }
    }

    #[test]
    fn invalid_command_names_rejected() {
        assert_eq!(
            validate_command_name("").unwrap_err().error_code,
            err::INVALID_COMMAND
        );
        assert_eq!(
            validate_command_name("rm -rf /").unwrap_err().error_code,
            err::INVALID_COMMAND
        );
        assert_eq!(
            validate_command_name("UPPER").unwrap_err().error_code,
            err::INVALID_COMMAND
        );
        assert_eq!(
            validate_command_name("cmd;id").unwrap_err().error_code,
            err::INVALID_COMMAND
        );
        let too_long = "a".repeat(MAX_COMMAND_LEN + 1);
        assert_eq!(
            validate_command_name(&too_long).unwrap_err().error_code,
            err::TOO_LARGE
        );
    }

    #[test]
    fn arg_validation_bounds_count_and_keys() {
        assert!(validate_arg_keys(2, ["page", "item_id"]).is_ok());
        assert_eq!(
            validate_arg_keys(MAX_ARGS + 1, []).unwrap_err().error_code,
            err::TOO_LARGE
        );
        assert_eq!(
            validate_arg_keys(1, ["Bad-Key"]).unwrap_err().error_code,
            err::INVALID_ARGS
        );
        assert_eq!(
            validate_arg_keys(1, [""]).unwrap_err().error_code,
            err::INVALID_ARGS
        );
        let big = "x".repeat(MAX_ARG_STRING_LEN + 1);
        assert_eq!(
            validate_string_len(&big).unwrap_err().error_code,
            err::TOO_LARGE
        );
    }

    #[test]
    fn protocol_compatibility_requires_matching_major() {
        assert!(is_protocol_compatible(PROTOCOL_MAJOR, 0));
        assert!(is_protocol_compatible(PROTOCOL_MAJOR, 5));
        assert!(!is_protocol_compatible(PROTOCOL_MAJOR + 1, 0));
        assert!(!is_protocol_compatible(0, 1));
    }

    #[test]
    fn introspection_xml_matches_interface_contract() {
        let xml = include_str!("../../dbus/com.oyenza.Cutie1.xml");
        assert!(xml.contains(&format!("interface name=\"{INTERFACE_NAME}\"")));

        for method in [
            "GetProtocolVersion",
            "GetSnapshot",
            "GetCapabilities",
            "ExecuteCommand",
            "SetUiState",
        ] {
            assert!(
                xml.contains(&format!("method name=\"{method}\"")),
                "XML missing method {method}"
            );
        }
        for signal in [
            "StateChanged",
            "BackendStatus",
            "FeatureAvailabilityChanged",
        ] {
            assert!(
                xml.contains(&format!("signal name=\"{signal}\"")),
                "XML missing signal {signal}"
            );
        }
        for prop in [
            "ProtocolMajor",
            "ProtocolMinor",
            "AppVersion",
            "Status",
            "CurrentActivity",
            "IsExpanded",
            "ActivePage",
        ] {
            assert!(
                xml.contains(&format!("property name=\"{prop}\"")),
                "XML missing property {prop}"
            );
        }
    }
}
