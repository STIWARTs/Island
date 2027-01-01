//! Linux platform service adapters.
//!
//! Services are event-driven where session/system D-Bus signals exist, start
//! lazily when needed, and degrade gracefully when hardware or services are
//! unavailable.

pub mod lyrics;
pub mod mpris;
