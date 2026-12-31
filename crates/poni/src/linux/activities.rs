//! Activities (collapsed island states) - Linux stub for Phase 1.
//!
//! The GNOME extension will handle rendering. This provides type compatibility.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Idle,
    Media,
    Focus,
    Notice,
}

pub fn current_mode() -> Mode {
    Mode::Idle
}
