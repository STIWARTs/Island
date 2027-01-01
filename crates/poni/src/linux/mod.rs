//! Cutie Linux backend modules.
//!
//! Reuses `poni_core` for settings, storage, timers, tasks, shelf, media
//! normalization, lyrics, and system calculations. Platform integration and
//! session D-Bus IPC live here; GNOME Shell presentation lives separately in
//! `gnome-extension/`.

pub mod app;
pub mod autostart;
pub mod clock;
pub mod dbus;
pub mod paths;
pub mod plog;
pub mod protocol;
pub mod services;
