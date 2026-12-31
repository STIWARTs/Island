//! Update checking service (Linux stub for Phase 1).

#[derive(Clone, Debug)]
pub enum UpdateEvent {
    Checking,
    Available { version: String },
    UpToDate,
    Error(String),
}

pub fn can_install() -> bool {
    false
}
