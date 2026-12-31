//! Linux events (Phase 1 minimal).

use std::sync::mpsc::Sender;

#[derive(Clone, Debug)]
pub enum AppEvent {
    Quit,
    // More events will be added in Phase 2+
}

#[derive(Clone)]
pub struct EventSink {
    tx: Sender<AppEvent>,
}

impl EventSink {
    pub fn new(tx: Sender<AppEvent>) -> Self {
        Self { tx }
    }

    pub fn send(&self, ev: AppEvent) {
        if let Err(e) = self.tx.send(ev) {
            log::error!("Failed to send event: {}", e);
        }
    }
}
