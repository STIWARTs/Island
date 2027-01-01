//! Cutie Linux backend application entry point and lifecycle.

use crate::linux::{dbus, paths, plog};
use poni_core::settings::Settings;
use poni_core::store::{load_json, Store};
use std::env;
use std::sync::Arc;
use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::{watch, RwLock};

/// Process entry point for the Linux backend binary.
pub fn main_entry() -> i32 {
    let args: Vec<String> = env::args().skip(1).collect();
    for arg in &args {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("poni {} (Cutie Linux backend)", env!("CARGO_PKG_VERSION"));
                return 0;
            }
            "--help" | "-h" => {
                print_help();
                return 0;
            }
            other => {
                eprintln!("Unknown argument: {other}");
                print_help();
                return 2;
            }
        }
    }

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    if let Err(e) = paths::ensure_dirs() {
        log::error!("Failed to create XDG directories: {e}");
        return 1;
    }

    plog::init(paths::log_path());
    log::info!(
        "Cutie Linux backend v{} starting",
        env!("CARGO_PKG_VERSION")
    );
    plog::write("INFO", &format!("starting v{}", env!("CARGO_PKG_VERSION")));

    let settings_path = paths::settings_path();
    let (settings, settings_outcome): (Settings, _) = load_json(&settings_path);
    log::info!(
        "Settings path: {} ({settings_outcome:?})",
        settings_path.display()
    );

    let store_path = paths::store_path();
    let (_store, store_outcome): (Store, _) = load_json(&store_path);
    log::info!("Store path: {} ({store_outcome:?})", store_path.display());

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            log::error!("Failed to initialize async runtime: {e}");
            return 1;
        }
    };

    rt.block_on(async_main(settings))
}

async fn async_main(settings: Settings) -> i32 {
    let mut sigint = match signal(SignalKind::interrupt()) {
        Ok(s) => s,
        Err(e) => {
            log::error!("Failed to register SIGINT handler: {e}");
            return 1;
        }
    };
    let mut sigterm = match signal(SignalKind::terminate()) {
        Ok(s) => s,
        Err(e) => {
            log::error!("Failed to register SIGTERM handler: {e}");
            return 1;
        }
    };

    let (quit_tx, mut quit_rx) = watch::channel(false);
    let state = Arc::new(RwLock::new(dbus::BackendState::from_settings(&settings)));

    let conn = match dbus::start_service(state, quit_tx).await {
        Ok(c) => c,
        Err(e) => {
            log::error!("Failed to start session D-Bus service: {e}");
            plog::write("ERROR", &format!("dbus start failed: {e}"));
            return 1;
        }
    };

    tokio::select! {
        _ = sigint.recv() => {
            log::info!("Received SIGINT, shutting down cleanly");
        }
        _ = sigterm.recv() => {
            log::info!("Received SIGTERM, shutting down cleanly");
        }
        _ = quit_rx.changed() => {
            log::info!("Quit requested over D-Bus, shutting down cleanly");
        }
    }

    dbus::announce_stopping(&conn).await;
    drop(conn);
    plog::write("INFO", "shutdown complete");
    0
}

fn print_help() {
    println!("Cutie Linux backend (poni {})", env!("CARGO_PKG_VERSION"));
    println!();
    println!("Usage: poni [OPTIONS]");
    println!();
    println!("Options:");
    println!("  -h, --help     Show this help text and exit");
    println!("  -V, --version  Show version information and exit");
}
