//! Cutie Linux backend application entry point and event-driven scheduler.

use crate::linux::services::{mpris, session};
use crate::linux::{clock, dbus, paths, plog};
use poni_core::pomodoro::Phase;
use poni_core::settings::Settings;
use poni_core::store::{load_json, Store};
use std::env;
use std::sync::Arc;
use std::time::Duration;
use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::{mpsc, watch, Notify, RwLock};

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
    let (store, store_outcome): (Store, _) = load_json(&store_path);
    let store_writable = store_outcome.writable();
    log::info!(
        "Store path: {} ({store_outcome:?}, writable={store_writable})",
        store_path.display()
    );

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

    rt.block_on(async_main(settings, store, store_writable))
}

async fn async_main(settings: Settings, store: Store, store_writable: bool) -> i32 {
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

    let wake = Arc::new(Notify::new());
    let (quit_tx, mut quit_rx) = watch::channel(false);
    let (media_cmd_tx, media_cmd_rx) = mpsc::channel(16);
    let (media_upd_tx, mut media_upd_rx) = mpsc::channel(16);

    let mut initial_state = dbus::BackendState::new(settings, store, store_writable, wake.clone());
    initial_state.media_cmd_tx = Some(media_cmd_tx);
    let state = Arc::new(RwLock::new(initial_state));

    let conn = match dbus::start_service(state.clone(), quit_tx).await {
        Ok(c) => c,
        Err(e) => {
            log::error!("Failed to start session D-Bus service: {e}");
            plog::write("ERROR", &format!("dbus start failed: {e}"));
            return 1;
        }
    };

    // Event-driven MPRIS discovery and session lock/power-saver notifications (no polling).
    mpris::spawn_watcher(conn.clone(), media_cmd_rx, media_upd_tx);
    let (session_tx, mut session_rx) = mpsc::channel(8);
    session::spawn_watcher(session_tx);

    let mut last_clock_min: u32 = u32::MAX;

    loop {
        let next_wait = {
            let now_mono = clock::mono();
            let now_local = clock::local_now();
            let cur_min = now_local.minute_of_day();
            let mut st = state.write().await;

            // Update clock only once per minute boundary.
            if cur_min != last_clock_min {
                last_clock_min = cur_min;
                let patch = st.clock_patch();
                drop(st);
                dbus::emit_patch(&conn, patch).await;
                st = state.write().await;
            }

            // Advance Pomodoro only when actively running.
            if let Some(ended) = st.pomodoro.tick(now_mono) {
                if ended.ended == Phase::Focus {
                    let key = clock::today_key();
                    *st.store.focus_sessions.entry(key).or_insert(0) += 1;
                    st.save_store();
                }
                let patch = st.focus_patch();
                drop(st);
                dbus::emit_patch(&conn, patch).await;
                st = state.write().await;
            }

            // Sleep until next Focus second (while running) or next clock minute (idle).
            if let Some(sec_wait) = st.pomodoro.next_second_boundary(clock::mono()) {
                Duration::from_secs_f64(sec_wait.clamp(0.05, 1.0))
            } else {
                let secs_into_min = now_local.second as f64;
                Duration::from_secs_f64((60.0 - secs_into_min).clamp(1.0, 60.0))
            }
        };

        let sleep = tokio::time::sleep(next_wait);
        tokio::pin!(sleep);

        tokio::select! {
            _ = sigint.recv() => {
                log::info!("Received SIGINT, shutting down cleanly");
                break;
            }
            _ = sigterm.recv() => {
                log::info!("Received SIGTERM, shutting down cleanly");
                break;
            }
            _ = quit_rx.changed() => {
                log::info!("Quit requested over D-Bus, shutting down cleanly");
                break;
            }
            Some(snap) = media_upd_rx.recv() => {
                let patch = {
                    let mut st = state.write().await;
                    if st.media == snap {
                        None
                    } else {
                        st.media = snap;
                        Some(st.media_patch())
                    }
                };
                if let Some(p) = patch {
                    dbus::emit_patch(&conn, p).await;
                }
            }
            Some(ev) = session_rx.recv() => {
                let patch = {
                    let mut st = state.write().await;
                    match ev {
                        session::SessionEvent::Locked(locked) => st.session_locked = locked,
                        session::SessionEvent::BatterySaver(saver) => st.battery_saver = saver,
                    }
                    st.power_state_patch()
                };
                dbus::emit_patch(&conn, patch).await;
            }
            _ = wake.notified() => {
                // Recompute next sleep immediately after Focus state changes.
            }
            _ = &mut sleep => {
                // Push updated countdown text when Focus is running.
                let patch = {
                    let st = state.read().await;
                    if st.pomodoro.is_running() {
                        Some(st.focus_patch())
                    } else {
                        None
                    }
                };
                if let Some(p) = patch {
                    dbus::emit_patch(&conn, p).await;
                }
            }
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
