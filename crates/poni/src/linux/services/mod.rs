//! Linux service implementations.
//!
//! Each service runs on its own thread or uses async tasks,
//! reporting events through EventSink.

// Phase 1 stubs
pub mod imaging;
pub mod speech;
pub mod stocks;
pub mod update;
pub mod usage;

// Phase 2+ services will be added here:
// pub mod mpris;
// pub mod audio;
// pub mod bluetooth;
// pub mod power;
// pub mod sysmon;
