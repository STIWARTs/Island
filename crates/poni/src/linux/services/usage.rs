//! AI usage tracking service (Linux stub for Phase 1).

#[derive(Clone, Debug)]
pub enum UsageEvent {
    Updated,
    Error(String),
}
