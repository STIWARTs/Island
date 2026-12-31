//! Linux backend application entry point.
//!
//! The Linux implementation follows the macOS pattern: platform-specific modules
//! that reuse the shared state, pages, and activities from the parent directory.
//!
//! Architecture:
//! - GLib main loop owns the application lifecycle
//! - D-Bus service exposes state and accepts commands
//! - Services run on worker threads and report through events
//! - State updates trigger D-Bus signals to the GNOME extension

use std::sync::Arc;
use std::sync::Mutex;

pub fn main_entry() -> i32 {
    println!("Cutie Linux backend starting...");

    // Initialize logging
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    log::info!("Cutie v{} - Linux backend", env!("CARGO_PKG_VERSION"));
    log::info!("Target: GNOME Shell 50+ on Wayland");

    // Ensure directories exist
    if let Err(e) = crate::paths::ensure_dirs() {
        log::error!("Failed to create directories: {}", e);
        return 1;
    }

    log::info!("Config: {:?}", crate::paths::config_dir());
    log::info!("Data: {:?}", crate::paths::data_dir());

    // TODO Phase 2: Initialize D-Bus service
    // TODO Phase 2: Initialize event loop
    // TODO Phase 4: Initialize services

    log::info!("Backend initialized. D-Bus service will be available at com.oyenza.Cutie");
    log::info!("Press Ctrl+C to stop.");

    // For now, just wait for interrupt (Phase 1 minimal lifecycle)
    let running = Arc::new(Mutex::new(true));
    let r = running.clone();

    ctrlc::set_handler(move || {
        log::info!("Received interrupt signal, shutting down...");
        *r.lock().unwrap() = false;
    })
    .expect("Error setting Ctrl-C handler");

    // Simple wait loop (will be replaced with GLib main loop in Phase 2)
    while *running.lock().unwrap() {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    log::info!("Cutie backend stopped cleanly.");
    0
}
