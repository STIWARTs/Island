//! Linux autostart management (Phase 1 stub).
//!
//! Will use XDG autostart in Phase 5.

/// Check if autostart is enabled (stub)
pub fn is_enabled() -> bool {
    false
}

/// Enable autostart (stub)
pub fn enable() -> Result<(), String> {
    Err("Not implemented yet".to_string())
}

/// Disable autostart (stub)
pub fn disable() -> Result<(), String> {
    Err("Not implemented yet".to_string())
}

/// Whether this is a packaged build (stub - always false for now)
pub fn packaged() -> bool {
    false
}
