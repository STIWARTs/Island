//! Linux application state (Phase 1 minimal stub).
//!
//! Full state will be implemented in Phase 2 when D-Bus service is added.

use poni_core::settings::Settings;

#[derive(Debug, Clone)]
pub struct MediaSession {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
}

#[derive(Debug, Clone)]
pub struct PowerState {
    pub battery_percent: u8,
    pub charging: bool,
}

#[derive(Debug, Clone)]
pub struct SysStats {
    pub cpu_percent: f32,
    pub mem_used_gb: f32,
}

pub struct AppState {
    pub settings: Settings,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum FpsAccess {
    Unknown,
    Allowed,
    Denied,
}
