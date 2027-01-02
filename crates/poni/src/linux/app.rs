//! Cutie Linux backend application entry point and event-driven scheduler.

use crate::linux::services::hud::{self, HudEvent};
use crate::linux::services::lyrics::{self, FetchOutcome, LocalLookup};
use crate::linux::services::phonedrop::{self, ActivePhoneDrop, PhoneDropSnapshot};
use crate::linux::services::update::{self, UpdateStatus};
use crate::linux::services::{mpris, session};
use crate::linux::{clock, dbus, paths, plog};
use poni_core::lrc::Lyrics;
use poni_core::phonedrop::Event as DropEvent;
use poni_core::pomodoro::Phase;
use poni_core::settings::Settings;
use poni_core::store::{load_json, Store};
use std::env;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::{mpsc, watch, Notify, RwLock};

struct LyricsTracker {
    key: String,
    active: Option<Lyrics>,
    gen: Arc<AtomicU64>,
    pos_base_s: f64,
    pos_at_mono: f64,
    last_enabled: bool,
    last_offset_ms: i32,
}

impl LyricsTracker {
    fn new(settings: &Settings) -> Self {
        Self {
            key: String::new(),
            active: None,
            gen: Arc::new(AtomicU64::new(0)),
            pos_base_s: 0.0,
            pos_at_mono: clock::mono(),
            last_enabled: settings.lyrics,
            last_offset_ms: settings.lyrics_offset_ms,
        }
    }

    fn live_position(&self, now_mono: f64, playing: bool, duration_s: f64) -> f64 {
        let mut pos = if playing {
            self.pos_base_s + (now_mono - self.pos_at_mono).max(0.0)
        } else {
            self.pos_base_s
        };
        if duration_s > 0.0 {
            pos = pos.min(duration_s);
        }
        pos.max(0.0)
    }

    fn next_line_wait(
        &self,
        now_mono: f64,
        playing: bool,
        duration_s: f64,
        offset_ms: i32,
    ) -> Option<f64> {
        if !playing {
            return None;
        }
        let lyr = self.active.as_ref()?;
        if !lyr.synced || lyr.lines.is_empty() {
            return None;
        }
        let shifted =
            (self.live_position(now_mono, true, duration_s) + (offset_ms as f64) / 1000.0).max(0.0);
        let next_idx = lyr.lines.partition_point(|l| l.time_s <= shifted);
        let next_line = lyr.lines.get(next_idx)?;
        Some((next_line.time_s - shifted).clamp(0.15, 30.0))
    }

    fn apply_window(&self, media: &mut mpris::MediaSnapshot, pos_s: f64, offset_ms: i32) -> bool {
        let Some(ref lyr) = self.active else {
            return false;
        };
        let (p2, p1, cur, n1, n2) = lyrics::lyrics_window(lyr, pos_s, offset_ms);
        let changed = media.lyric_prev2 != p2
            || media.lyric_prev != p1
            || media.lyric_line != cur
            || media.lyric_next != n1
            || media.lyric_next2 != n2;
        media.lyric_prev2 = p2;
        media.lyric_prev = p1;
        media.lyric_line = cur;
        media.lyric_next = n1;
        media.lyric_next2 = n2;
        changed
    }

    fn clear_lines(media: &mut mpris::MediaSnapshot) {
        media.lyric_prev2.clear();
        media.lyric_prev.clear();
        media.lyric_line.clear();
        media.lyric_next.clear();
        media.lyric_next2.clear();
    }

    fn track_key(media: &mpris::MediaSnapshot) -> String {
        if media.title.trim().is_empty() {
            return String::new();
        }
        format!(
            "{}|{}|{}|{}",
            media.title,
            media.artist,
            media.album,
            media.duration_s.round() as u32
        )
    }

    fn sync_track(
        &mut self,
        st: &mut dbus::BackendState,
        now_mono: f64,
        lyrics_tx: &mpsc::Sender<(u64, String, FetchOutcome)>,
    ) {
        let enabled = st.settings.lyrics;
        let offset_ms = st.settings.lyrics_offset_ms;
        let settings_toggled = enabled != self.last_enabled || offset_ms != self.last_offset_ms;
        self.last_enabled = enabled;
        self.last_offset_ms = offset_ms;

        if !enabled || st.media.title.trim().is_empty() {
            self.key.clear();
            self.active = None;
            self.gen.fetch_add(1, Ordering::Relaxed);
            Self::clear_lines(&mut st.media);
            st.media.lyrics_status.clear();
            return;
        }

        let new_key = Self::track_key(&st.media);
        let needs_lookup = new_key != self.key || (settings_toggled && self.active.is_none());

        if !needs_lookup {
            let pos = self.live_position(now_mono, st.media.is_playing(), st.media.duration_s);
            st.media.position_s = pos;
            self.apply_window(&mut st.media, pos, offset_ms);
            return;
        }

        self.key = new_key.clone();
        self.active = None;
        Self::clear_lines(&mut st.media);
        let dur_s = st.media.duration_s.round().max(0.0) as u32;

        match lyrics::lookup_local(
            &st.media.title,
            &st.media.artist,
            &st.media.album,
            dur_s,
            &st.media.track_url,
        ) {
            LocalLookup::Hit(lyr) => {
                self.active = Some(lyr);
                st.media.lyrics_status = "ok".to_string();
                let pos = self.live_position(now_mono, st.media.is_playing(), st.media.duration_s);
                self.apply_window(&mut st.media, pos, offset_ms);
            }
            LocalLookup::CachedMiss => {
                st.media.lyrics_status = "missing".to_string();
            }
            LocalLookup::NotCached => {
                if st.paused_for_power() {
                    st.media.lyrics_status = "missing".to_string();
                    return;
                }
                let gen = self.gen.fetch_add(1, Ordering::Relaxed) + 1;
                st.media.lyrics_status = "loading".to_string();
                let title = st.media.title.clone();
                let artist = st.media.artist.clone();
                let album = st.media.album.clone();
                let track_url = st.media.track_url.clone();
                let is_browser = lyrics::is_browser_player(&st.media.active_player);
                let tx = lyrics_tx.clone();
                let gen_ref = self.gen.clone();
                let _ = std::thread::Builder::new()
                    .name("cutie-lyrics".into())
                    .spawn(move || {
                        let outcome = lyrics::fetch_lyrics(
                            &title, &artist, &album, dur_s, &track_url, is_browser,
                        );
                        if gen_ref.load(Ordering::Relaxed) == gen {
                            let _ = tx.blocking_send((gen, new_key, outcome));
                        }
                    });
            }
        }
    }
}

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
    let (lyrics_tx, mut lyrics_rx) = mpsc::channel(8);

    let mut lyrics_tracker = LyricsTracker::new(&settings);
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

    // Event-driven MPRIS discovery, session lock/power-saver, and HUD watchers (no polling).
    mpris::spawn_watcher(conn.clone(), media_cmd_rx, media_upd_tx);
    let (session_tx, mut session_rx) = mpsc::channel(8);
    session::spawn_watcher(session_tx);
    let (hud_tx, mut hud_rx) = mpsc::channel(16);
    let _hud_guard = hud::spawn_watchers(hud_tx);
    let (drop_tx, mut drop_rx) = mpsc::channel::<DropEvent>(16);
    let (shelf_pick_tx, mut shelf_pick_rx) = mpsc::channel::<Vec<String>>(4);
    let (pd_cmd_tx, mut pd_cmd_rx) = mpsc::channel::<dbus::PhoneDropCmd>(8);
    let mut active_drop: Option<ActivePhoneDrop> = None;
    let (update_tx, mut update_rx) = mpsc::channel::<UpdateStatus>(1);
    {
        let mut st = state.write().await;
        st.pd_cmd_tx = Some(pd_cmd_tx);
        st.shelf_pick_tx = Some(shelf_pick_tx);
    }

    // One-shot startup release check (never repeats while idle).
    let update_state = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        if update_state.read().await.session_locked {
            return;
        }
        if let Ok(Ok(status)) = tokio::task::spawn_blocking(update::check_latest_release).await {
            if status.available {
                let _ = update_tx.send(status).await;
            }
        }
    });

    let mut last_clock_min: u32 = u32::MAX;

    loop {
        let next_wait = {
            let now_mono = clock::mono();
            let now_local = clock::local_now();
            let cur_min = now_local.minute_of_day();
            let mut st = state.write().await;

            // Update clock only once per minute boundary (and Diorama pill if active).
            if cur_min != last_clock_min {
                last_clock_min = cur_min;
                let mut patch = st.clock_patch();
                if st.settings.theme == poni_core::settings::Theme::Diorama {
                    let charging = st.power.status.eq_ignore_ascii_case("charging");
                    let low = (!charging && st.power.has_battery && st.power.capacity_pct <= 20)
                        .then_some(st.power.capacity_pct as u8);
                    if let Ok(rendered) = crate::linux::services::diorama::render_pill_png(
                        &now_local,
                        st.settings.use_24h,
                        charging,
                        low,
                        st.settings.idle_style != poni_core::settings::IdleStyle::Minimal,
                    ) {
                        st.diorama_path = rendered.path.to_string_lossy().into_owned();
                        st.diorama_w = rendered.width;
                        st.diorama_is_day = rendered.is_day;
                        patch.extend(st.diorama_patch());
                    }
                }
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

            let music_live = st.media.is_playing()
                && st.expanded
                && st.active_page == "music"
                && !st.paused_for_power();
            let collapsed_lyrics_wait = if !music_live
                && st.media.is_playing()
                && st.settings.show_media_activity
                && st.settings.lyrics
                && !st.paused_for_power()
            {
                lyrics_tracker.next_line_wait(
                    now_mono,
                    true,
                    st.media.duration_s,
                    st.settings.lyrics_offset_ms,
                )
            } else {
                None
            };

            // Sleep until next Focus second (while running), next Music second
            // (while expanded on Music and playing), exact next collapsed lyric
            // timestamp (while playing with lyrics enabled), or next clock minute.
            if let Some(sec_wait) = st.pomodoro.next_second_boundary(clock::mono()) {
                Duration::from_secs_f64(sec_wait.clamp(0.05, 1.0))
            } else if music_live {
                Duration::from_secs(1)
            } else if let Some(wait_s) = collapsed_lyrics_wait {
                Duration::from_secs_f64(wait_s)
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
            Some(mut snap) = media_upd_rx.recv() => {
                let now_mono = clock::mono();
                let patch = {
                    let mut st = state.write().await;
                    let prev_media = st.media.clone();
                    // Preserve backend-managed lyrics fields while sync_track updates them.
                    snap.lyric_prev2 = prev_media.lyric_prev2.clone();
                    snap.lyric_prev = prev_media.lyric_prev.clone();
                    snap.lyric_line = prev_media.lyric_line.clone();
                    snap.lyric_next = prev_media.lyric_next.clone();
                    snap.lyric_next2 = prev_media.lyric_next2.clone();
                    snap.lyrics_status = prev_media.lyrics_status.clone();
                    lyrics_tracker.pos_base_s = snap.position_s;
                    lyrics_tracker.pos_at_mono = now_mono;
                    st.media = snap;
                    lyrics_tracker.sync_track(&mut st, now_mono, &lyrics_tx);
                    if st.media == prev_media {
                        None
                    } else {
                        Some(st.media_patch())
                    }
                };
                if let Some(p) = patch {
                    dbus::emit_patch(&conn, p).await;
                }
            }
            Some((gen, key, outcome)) = lyrics_rx.recv() => {
                let now_mono = clock::mono();
                let patch = {
                    let mut st = state.write().await;
                    if gen == lyrics_tracker.gen.load(Ordering::Relaxed)
                        && key == lyrics_tracker.key
                        && st.settings.lyrics
                    {
                        match outcome {
                            FetchOutcome::Hit(lyr) => {
                                lyrics_tracker.active = Some(lyr);
                                st.media.lyrics_status = "ok".to_string();
                                let pos = lyrics_tracker.live_position(
                                    now_mono,
                                    st.media.is_playing(),
                                    st.media.duration_s,
                                );
                                st.media.position_s = pos;
                                let offset_ms = st.settings.lyrics_offset_ms;
                                lyrics_tracker.apply_window(&mut st.media, pos, offset_ms);
                            }
                            FetchOutcome::Miss | FetchOutcome::TransientError => {
                                lyrics_tracker.active = None;
                                LyricsTracker::clear_lines(&mut st.media);
                                st.media.lyrics_status = "missing".to_string();
                            }
                        }
                        Some(st.media_patch())
                    } else {
                        None
                    }
                };
                if let Some(p) = patch {
                    dbus::emit_patch(&conn, p).await;
                }
            }
            Some(cmd) = pd_cmd_rx.recv() => {
                let patch = {
                    let mut st = state.write().await;
                    match cmd {
                        dbus::PhoneDropCmd::Start => {
                            if let Some(old) = active_drop.take() {
                                old.stop();
                            }
                            let offer: Vec<std::path::PathBuf> = st
                                .store
                                .shelf
                                .items
                                .iter()
                                .map(|it| std::path::PathBuf::from(&it.path))
                                .collect();
                            match phonedrop::start(offer, drop_tx.clone()) {
                                Ok((srv, snap)) => {
                                    active_drop = Some(srv);
                                    st.phonedrop = snap;
                                }
                                Err(err_msg) => {
                                    st.phonedrop = PhoneDropSnapshot {
                                        active: false,
                                        status: err_msg,
                                        ..Default::default()
                                    };
                                }
                            }
                        }
                        dbus::PhoneDropCmd::Stop => {
                            if let Some(old) = active_drop.take() {
                                old.stop();
                            }
                            st.phonedrop = PhoneDropSnapshot::default();
                        }
                        dbus::PhoneDropCmd::Answer { id, accept } => {
                            if let Some(srv) = active_drop.as_ref() {
                                srv.answer(id, accept);
                            }
                            st.phonedrop.ask_id = 0;
                            st.phonedrop.ask_title.clear();
                            st.phonedrop.ask_detail.clear();
                            st.phonedrop.ask_size.clear();
                            st.phonedrop.status = if accept {
                                "Receiving files...".to_string()
                            } else {
                                "Declined. Ready for another transfer.".to_string()
                            };
                        }
                        dbus::PhoneDropCmd::SyncOffer => {
                            if let Some(srv) = active_drop.as_ref() {
                                let offer: Vec<std::path::PathBuf> = st
                                    .store
                                    .shelf
                                    .items
                                    .iter()
                                    .map(|it| std::path::PathBuf::from(&it.path))
                                    .collect();
                                srv.set_offer(offer);
                            }
                        }
                    }
                    st.phonedrop_patch()
                };
                dbus::emit_patch(&conn, patch).await;
            }
            Some(dev) = drop_rx.recv() => {
                let patch = {
                    let mut st = state.write().await;
                    let mut send_shelf = false;
                    match dev {
                        DropEvent::Visit { from } => {
                            st.phonedrop.status = format!("{from} opened the link");
                        }
                        DropEvent::Ask(ask) => {
                            let (title, detail, size) = phonedrop::format_ask(&ask);
                            st.phonedrop.ask_id = ask.id;
                            st.phonedrop.ask_title = title;
                            st.phonedrop.ask_detail = detail;
                            st.phonedrop.ask_size = size;
                            st.phonedrop.status = "Waiting for your answer".to_string();
                        }
                        DropEvent::AskEnded { id } => {
                            if st.phonedrop.ask_id == id {
                                st.phonedrop.ask_id = 0;
                                st.phonedrop.ask_title.clear();
                                st.phonedrop.ask_detail.clear();
                                st.phonedrop.ask_size.clear();
                                st.phonedrop.status = "Scan with your phone on the same Wi-Fi".to_string();
                            }
                        }
                        DropEvent::Progress { file, files, done, total, .. } => {
                            let pct = if total > 0 { ((done * 100) / total).min(100) } else { 0 };
                            st.phonedrop.status = format!("Receiving {file}/{files} ({pct}%)");
                        }
                        DropEvent::Received { from, paths, .. } => {
                            let strs: Vec<String> = paths
                                .iter()
                                .filter_map(|p| p.to_str().map(str::to_string))
                                .collect();
                            let refs: Vec<&str> = strs.iter().map(String::as_str).collect();
                            if !refs.is_empty() {
                                st.store.shelf.add_paths(&refs, clock::unix_now());
                                st.save_store();
                                send_shelf = true;
                            }
                            if let Some(srv) = active_drop.as_ref() {
                                let offer: Vec<std::path::PathBuf> = st
                                    .store
                                    .shelf
                                    .items
                                    .iter()
                                    .map(|it| std::path::PathBuf::from(&it.path))
                                    .collect();
                                srv.set_offer(offer);
                            }
                            st.phonedrop.ask_id = 0;
                            st.phonedrop.ask_title.clear();
                            st.phonedrop.ask_detail.clear();
                            st.phonedrop.ask_size.clear();
                            st.phonedrop.status = format!(
                                "Saved {} file{} from {from} to Downloads",
                                paths.len(),
                                if paths.len() == 1 { "" } else { "s" }
                            );
                        }
                        DropEvent::Failed { reason, .. } => {
                            st.phonedrop.ask_id = 0;
                            st.phonedrop.status = reason;
                        }
                    }
                    let mut p = st.phonedrop_patch();
                    if send_shelf {
                        p.extend(st.shelf_patch());
                    }
                    p
                };
                dbus::emit_patch(&conn, patch).await;
            }
            Some(picked) = shelf_pick_rx.recv() => {
                let patch = {
                    let mut st = state.write().await;
                    let valid: Vec<&str> = picked
                        .iter()
                        .map(String::as_str)
                        .filter(|p| std::path::Path::new(p).is_absolute() && std::path::Path::new(p).exists())
                        .collect();
                    if !valid.is_empty() && st.store.shelf.add_paths(&valid, clock::unix_now()) > 0 {
                        st.save_store();
                        if let Some(srv) = active_drop.as_ref() {
                            let offer: Vec<std::path::PathBuf> = st
                                .store
                                .shelf
                                .items
                                .iter()
                                .map(|it| std::path::PathBuf::from(&it.path))
                                .collect();
                            srv.set_offer(offer);
                        }
                        Some(st.shelf_patch())
                    } else {
                        None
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
            Some(hev) = hud_rx.recv() => {
                let patch = {
                    let mut st = state.write().await;
                    match hev {
                        HudEvent::Volume(audio) => {
                            st.audio = audio.clone();
                            let mut p = st.system_patch();
                            if st.settings.hud_volume && !st.session_locked {
                                st.hud_seq = st.hud_seq.wrapping_add(1);
                                st.hud_kind = "volume".to_string();
                                st.hud_title = "Volume".to_string();
                                st.hud_subtitle.clear();
                                st.hud_pct = audio.volume_pct as i32;
                                st.hud_muted = audio.muted;
                                st.hud_on_ac = false;
                                p.extend(st.hud_patch());
                            }
                            p
                        }
                        HudEvent::Bluetooth { snapshot, connected } => {
                            let bt_avail = snapshot.available;
                            st.capabilities.insert("bluetooth".to_string(), bt_avail);
                            st.bluetooth = snapshot;
                            let mut p = st.system_patch();
                            if let Some(dev) = connected {
                                if st.settings.hud_bluetooth && !st.session_locked {
                                    st.hud_seq = st.hud_seq.wrapping_add(1);
                                    st.hud_kind = "bluetooth".to_string();
                                    st.hud_title = dev.name;
                                    st.hud_subtitle = "Connected".to_string();
                                    st.hud_pct = dev.battery_pct.map(|b| b as i32).unwrap_or(-1);
                                    st.hud_muted = false;
                                    st.hud_on_ac = false;
                                    p.extend(st.hud_patch());
                                }
                            }
                            p
                        }
                        HudEvent::Power { snapshot, notify } => {
                            st.power = snapshot.clone();
                            let mut p = st.system_patch();
                            if let Some(kind) = notify {
                                if st.settings.hud_power && !st.session_locked {
                                    st.hud_seq = st.hud_seq.wrapping_add(1);
                                    st.hud_kind = "power".to_string();
                                    st.hud_title = match kind {
                                        "charging" => "Charging".to_string(),
                                        "low" => "Low battery".to_string(),
                                        _ => "On battery".to_string(),
                                    };
                                    st.hud_subtitle.clear();
                                    st.hud_pct = snapshot.capacity_pct as i32;
                                    st.hud_muted = false;
                                    st.hud_on_ac = snapshot.on_ac;
                                    p.extend(st.hud_patch());
                                }
                            }
                            p
                        }
                    }
                };
                dbus::emit_patch(&conn, patch).await;
            }
            Some(status) = update_rx.recv() => {
                let patch = {
                    let mut st = state.write().await;
                    st.update_available = status.available;
                    st.update_version = status.latest_version.clone();
                    st.update_url = status.release_url;
                    st.update_status = status.message;
                    let mut p = st.update_patch();
                    if status.available && !st.session_locked {
                        st.hud_seq = st.hud_seq.wrapping_add(1);
                        st.hud_kind = "update".to_string();
                        st.hud_title = "Update available".to_string();
                        st.hud_subtitle = format!("v{} on GitHub", status.latest_version);
                        st.hud_pct = -1;
                        st.hud_muted = false;
                        st.hud_on_ac = false;
                        p.extend(st.hud_patch());
                    }
                    p
                };
                dbus::emit_patch(&conn, patch).await;
            }
            _ = wake.notified() => {
                let now_mono = clock::mono();
                let patch = {
                    let mut st = state.write().await;
                    if st.settings.lyrics != lyrics_tracker.last_enabled
                        || st.settings.lyrics_offset_ms != lyrics_tracker.last_offset_ms
                    {
                        lyrics_tracker.sync_track(&mut st, now_mono, &lyrics_tx);
                        Some(st.media_patch())
                    } else {
                        None
                    }
                };
                if let Some(p) = patch {
                    dbus::emit_patch(&conn, p).await;
                }
            }
            _ = &mut sleep => {
                let now_mono = clock::mono();
                let (focus_p, media_p) = {
                    let mut st = state.write().await;
                    let fp = if st.pomodoro.is_running() {
                        Some(st.focus_patch())
                    } else {
                        None
                    };
                    let mp = if st.media.is_playing() && !st.paused_for_power() {
                        let music_open = st.expanded && st.active_page == "music";
                        let collapsed_lyrics = !music_open
                            && st.settings.show_media_activity
                            && st.settings.lyrics;
                        if music_open || collapsed_lyrics {
                            let prev_sec = st.media.position_s.floor() as i64;
                            let pos = lyrics_tracker.live_position(
                                now_mono,
                                true,
                                st.media.duration_s,
                            );
                            st.media.position_s = pos;
                            let offset_ms = st.settings.lyrics_offset_ms;
                            let lines_changed =
                                lyrics_tracker.apply_window(&mut st.media, pos, offset_ms);
                            let sec_changed = music_open && (pos.floor() as i64) != prev_sec;
                            if sec_changed || lines_changed {
                                Some(st.media_patch())
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    (fp, mp)
                };
                if let Some(p) = focus_p {
                    dbus::emit_patch(&conn, p).await;
                }
                if let Some(p) = media_p {
                    dbus::emit_patch(&conn, p).await;
                }
            }
        }
    }

    if let Some(srv) = active_drop.take() {
        srv.stop();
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
