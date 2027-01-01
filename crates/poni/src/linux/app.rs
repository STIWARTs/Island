//! Cutie Linux backend application entry point and lifecycle.

use crate::linux::{paths, plog};
use poni_core::settings::Settings;
use poni_core::store::{load_json, Store};
use std::env;
use std::mem::MaybeUninit;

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

    let term_signals = block_termination_signals();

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
    let (_settings, settings_outcome): (Settings, _) = load_json(&settings_path);
    log::info!(
        "Settings path: {} ({settings_outcome:?})",
        settings_path.display()
    );

    let store_path = paths::store_path();
    let (_store, store_outcome): (Store, _) = load_json(&store_path);
    log::info!("Store path: {} ({store_outcome:?})", store_path.display());

    let sig = wait_for_signal(&term_signals);
    log::info!("Received signal {sig}, shutting down cleanly");
    plog::write("INFO", &format!("shutdown on signal {sig}"));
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

/// Block SIGINT and SIGTERM early so shutdown signals are never lost in a startup race.
fn block_termination_signals() -> libc::sigset_t {
    unsafe {
        let mut set = MaybeUninit::<libc::sigset_t>::uninit();
        libc::sigemptyset(set.as_mut_ptr());
        libc::sigaddset(set.as_mut_ptr(), libc::SIGINT);
        libc::sigaddset(set.as_mut_ptr(), libc::SIGTERM);
        let set = set.assume_init();
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    }
}

/// Wait for a blocked termination signal with zero CPU usage.
fn wait_for_signal(set: &libc::sigset_t) -> i32 {
    unsafe {
        let mut sig: libc::c_int = 0;
        let rc = libc::sigwait(set, &mut sig);
        if rc == 0 {
            sig
        } else {
            libc::SIGTERM
        }
    }
}
