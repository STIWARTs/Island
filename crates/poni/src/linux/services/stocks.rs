//! Stocks service (Linux stub for Phase 1).

#[derive(Clone, Debug)]
pub enum StocksEvent {
    Loaded,
    Error(String),
}

#[derive(Clone, Debug)]
pub enum Trouble {
    Offline,
    ServerError,
    ParseError,
}

pub struct Watch;
