//! Linux backend application entry point.
//!
//! The Linux implementation follows the macOS pattern: platform-specific modules
//! that reuse the shared state, pages, and activities from the parent directory.
//!
//! Architecture:
//! - Tokio async runtime for event loop
//! - D-Bus service exposes state and accepts commands
//! - Services run on worker threads and report through events
//! - State updates trigger D-Bus signals to the GNOME extension

use std::sync::Arc;
use tokio::signal::unix::{signal, SignalKind};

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

    // Initialize file logging
    crate::plog::init(crate::paths::log_path());
    pinfo!("Cutie Linux backend started");

    // Start async runtime
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async_main())
}

async fn async_main() -> i32 {
    // Start D-Bus service
    let connection = match crate::dbus::start_service().await {
        Ok(conn) => {
            log::info!("D-Bus service started successfully");
            Arc::new(conn)
        }
        Err(e) => {
            log::error!("Failed to start D-Bus service: {}", e);
            return 1;
        }
    };

    log::info!("Backend ready. Waiting for signals...");
    pinfo!("Backend initialization complete");

    // Set up signal handlers
    let mut sigint = signal(SignalKind::interrupt()).unwrap();
    let mut sigterm = signal(SignalKind::terminate()).unwrap();

    // Event loop
    tokio::select! {
        _ = sigint.recv() => {
            log::info!("Received SIGINT, shutting down...");
        }
        _ = sigterm.recv() => {
            log::info!("Received SIGTERM, shutting down...");
        }
    }

    log::info!("Cutie backend stopped cleanly.");
    pinfo!("Backend shutdown complete");
    0
}
