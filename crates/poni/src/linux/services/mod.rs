//! Linux platform service adapters.
//!
//! Services are event-driven where D-Bus signals exist, run lazily on demand
//! otherwise, and degrade gracefully when hardware or services are unavailable.

pub mod audio;
pub mod bluetooth;
pub mod clipboard;
pub mod hud;
pub mod lyrics;
pub mod mpris;
pub mod phonedrop;
pub mod power;
pub mod session;
pub mod system;
pub mod update;
