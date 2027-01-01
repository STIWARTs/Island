//! Opt-in clipboard privacy boundary.
//!
//! Clipboard watching is disabled by default on Linux to respect Wayland
//! security boundaries and user privacy. No clipboard history is read in the
//! background.

/// Whether background clipboard access is active (always false unless opted in).
pub fn enabled() -> bool {
    false
}
