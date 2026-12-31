//! Notes page, the Meeting notes add-on's (off until switched on; Windows):
//! one click and Oyen listens to a meeting, then the Oyenza account writes
//! its notes (`poni_core::notes`).
//!
//! - Signed out: the Oyenza sign-in card, saying what the notes do.
//! - Signed in without Studio Pro (the server's word, `GET /island/pro`):
//!   what the notes do and that they're part of Pro; nothing records.
//!   "Have a voucher?" opens the account's page in the browser, where one
//!   is used (`Command::OpenAccount`); Pro shows here as they come back.
//! - Before a meeting: Oyen beside the record button, what he hears (the
//!   microphone and the PC's own sound: a call in Meet, Zoom or Teams, with
//!   no bot joining it), and the notes saved last with Open.
//! - Listening: his head lifts with the voices, the time under him, a bar
//!   for each source, and Stop. With Live words on (the person's switch on
//!   the page before a meeting, off until they turn it on), the words show
//!   under the bars as people talk (`poni_core::notes_live`): final ones
//!   in white, ones that may still change in grey, the newest at the
//!   bottom. Only here: the closed island never shows words.
//! - After Stop: the meeting going up, then Oyen writing.
//! - The notes: the title, the summary's first lines, how many action
//!   items, and Open, Copy, the folder and a new meeting.
//! - What went wrong, in plain words, with Try again while the recording
//!   is kept.
//!
//! The page only draws and asks (`Command::Notes`); the app runs the
//! recording and the handing over (`services::notes`). It moves while Oyen
//! listens or writes, and rests otherwise.

use crate::commands::{Command, NotesCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::oyen::{self, Coach as Oyen};
use crate::state::AppState;
use crate::ui::{wid, PillStyle, Ui, PILL_GAP, PILL_SMALL};
use poni_core::geom::{palette, Color, Point, Rect};
use poni_core::notes::{fmt_length, CaptureIssue, Phase, Problem};
use poni_core::notes_live::{Off as LiveOff, State as LiveState};

/// Every state is this tall, so the island never jumps between them.
const HEIGHT: f32 = 180.0;
/// Signed out: the Oyenza sign-in card's height.
const SIGNED_OUT_H: f32 = 156.0;
/// Oyen's column, and the gap to the right one.
const LEFT_W: f32 = 150.0;
const COL_GAP: f32 = 18.0;
const HEAD_W: f32 = 84.0;
const HEAD_Y: f32 = 46.0;
const BUTTON_R: f32 = 24.0;
const BUTTON_Y: f32 = 124.0;
/// The level bars' rows (closer together above live words).
const BAR_H: f32 = 6.0;
const METER_ROW: f32 = 26.0;
const METER_ROW_LIVE: f32 = 20.0;
/// Oyen's orange: the page's accent in every theme.
const ACCENT: Color = oyen::ORANGE;
const REC: Color = palette::RED;
const MIC_SETTINGS: &str = if cfg!(target_os = "macos") {
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
} else {
    "ms-settings:privacy-microphone"
};
/// What the computer's own sound is called on this one.
const OWN_SOUND: &str = if cfg!(target_os = "macos") {
    "the Mac's sound"
} else {
    "the PC's sound"
};
const SIGN_IN_TITLE: &str = "Meeting notes by Oyen";
const SIGN_IN_BODY: &str = "One click and Oyen listens to your meeting, Meet, Zoom, Teams or in the room, then writes the notes and the transcript. Sign in to Oyenza to start.";

pub fn height(_st: &AppState) -> f32 {
    HEIGHT
}

/// The time under Oyen moves on each second while he listens.
pub fn next_wake(st: &AppState) -> Option<f64> {
    st.notes.next_second(st.now).map(|b| st.now + b)
}

pub fn draw(ui: &mut Ui, st: &mut AppState, area: Rect) {
    // Fixed layout height: the island's spring may still be opening.
    let area = Rect::new(area.x, area.y, area.w, HEIGHT);
    let left = Rect::new(area.x, area.y, LEFT_W, area.h);
    let right = Rect::new(
        area.x + LEFT_W + COL_GAP,
        area.y,
        (area.w - LEFT_W - COL_GAP).max(0.0),
        area.h,
    );
    let phase = st.notes.phase.clone();
    let at = Point::new(left.center().x, left.y + HEAD_Y);
    let what = match &phase {
        Phase::Listening { .. } => Oyen::Listen {
            level: st.notes.mic.max(st.notes.pc),
        },
        Phase::Sending { .. } | Phase::Writing { .. } => Oyen::Write,
        Phase::Ready => Oyen::Logged {
            since: st.ui.notes_saved_at,
        },
        Phase::Failed(_) => Oyen::Sorry {
            since: f64::NEG_INFINITY,
        },
        Phase::Idle => Oyen::Rest {
            look: look(ui, at, area),
        },
    };
    if oyen::coach(ui.c, at, HEAD_W, ui.now, what) {
        ui.request_live();
    }
    draw_button(
        ui,
        st,
        &phase,
        Point::new(left.center().x, left.y + BUTTON_Y),
    );
    if st.ui.notes_settings_open {
        draw_settings(ui, st, right);
        return;
    }
    match phase {
        Phase::Idle => draw_idle(ui, st, right),
        Phase::Listening { .. } => draw_listening(ui, st, right),
        Phase::Sending { sent, parts } => draw_sending(ui, right, sent, parts),
        Phase::Writing { since } => draw_writing(ui, st, right, since),
        Phase::Ready => draw_ready(ui, st, right),
        Phase::Failed(p) => draw_failed(ui, st, right, p),
    }
}

/// Where the pointer is beside Oyen (-1 .. 1) while it's over the page.
fn look(ui: &Ui, at: Point, page: Rect) -> Option<f32> {
    ui.input
        .mouse
        .filter(|m| page.contains(*m))
        .map(|m| ((m.x - at.x) / 220.0).clamp(-1.0, 1.0))
}

/// The round button under Oyen: record (Take notes), Stop while listening,
/// faint while the notes are on their way. Its line under it.
fn draw_button(ui: &mut Ui, st: &mut AppState, phase: &Phase, c: Point) {
    let listening = matches!(phase, Phase::Listening { .. });
    // A kept recording waits for Try again or Throw away before a new one.
    let busy = matches!(phase, Phase::Sending { .. } | Phase::Writing { .. })
        || (matches!(phase, Phase::Failed(_)) && st.ui.notes_kept);
    let r = Rect::from_center(c, 2.0 * BUTTON_R, 2.0 * BUTTON_R);
    let resp = if busy {
        Default::default()
    } else {
        ui.button(wid("notes.button"), r)
    };
    let lift = |col: Color| {
        if resp.pressed {
            Color::lerp(col, Color::white(1.0), 0.2)
        } else if resp.hovered {
            Color::lerp(col, Color::white(1.0), 0.1)
        } else {
            col
        }
    };
    let under = Rect::new(c.x - 70.0, c.y + BUTTON_R + 8.0, 140.0, 18.0);
    if listening {
        let level = st.notes.mic.max(st.notes.pc).clamp(0.0, 1.0);
        ui.c.fill_circle(c, BUTTON_R + 4.0 + 10.0 * level, REC.with_alpha(0.22));
        ui.c.fill_circle(c, BUTTON_R, lift(REC));
        ui.c.icon(
            Icon::Stop,
            Rect::from_center(c, 20.0, 20.0),
            palette::ON_ACCENT,
        );
        let t = fmt_length(st.notes.elapsed(st.now));
        ui.c.text(
            &t,
            under,
            &TextStyle::body()
                .weight(Weight::Semibold)
                .tabular()
                .center()
                .color(REC),
        );
        if resp.clicked {
            st.cmd(Command::Notes(NotesCmd::Stop));
        }
        return;
    }
    let fill = if busy { palette::SURFACE } else { REC };
    ui.c.fill_circle(c, BUTTON_R, lift(fill));
    ui.c.fill_circle(
        c,
        8.0,
        if busy {
            palette::TEXT_FAINT
        } else {
            palette::ON_ACCENT
        },
    );
    let line = match phase {
        Phase::Sending { .. } | Phase::Writing { .. } => "Taking notes\u{2026}",
        _ if busy => "Recording kept",
        _ => "Take notes",
    };
    ui.c.text(
        line,
        under,
        &TextStyle::footnote()
            .weight(Weight::Semibold)
            .center()
            .color(if busy {
                palette::TEXT_FAINT
            } else {
                palette::TEXT
            }),
    );
    if resp.clicked {
        st.cmd(Command::Notes(NotesCmd::Start));
    }
}

fn headline(ui: &mut Ui, r: Rect, text: &str) -> f32 {
    let st = TextStyle::headline().wrap().top();
    let (_, h) = ui.c.measure(text, &st, r.w);
    ui.c.text(text, Rect::new(r.x, r.y, r.w, h + 1.0), &st);
    r.y + h
}

fn para(ui: &mut Ui, r: Rect, text: &str, color: Color) -> f32 {
    let st = TextStyle::footnote().color(color).wrap().top();
    let (_, h) = ui.c.measure(text, &st, r.w);
    ui.c.text(text, Rect::new(r.x, r.y, r.w, h + 1.0), &st);
    r.y + h
}

/// Capsules left to right from (`x`, `y`): each one's click, in order.
fn buttons(
    ui: &mut Ui,
    x: f32,
    y: f32,
    list: &[(&str, &str, Option<Icon>, PillStyle)],
) -> Vec<bool> {
    let mut x = x;
    list.iter()
        .map(|(id, label, icon, style)| {
            let w = ui.pill_width(label, icon.is_some(), true);
            let clicked = ui
                .pill(
                    wid(id),
                    Rect::new(x, y, w, PILL_SMALL),
                    label,
                    *icon,
                    *style,
                )
                .clicked;
            x += w + PILL_GAP;
            clicked
        })
        .collect()
}

fn open_notes_settings(st: &mut AppState) {
    st.ui.notes_whisper_input = st.settings.notes_whisper_path.clone();
    st.ui.notes_model_input = st.settings.notes_whisper_model.clone();
    st.ui.notes_api_url_input = st.settings.notes_api_url.clone();
    st.ui.notes_api_key_input = st.settings.notes_api_key.clone();
    st.ui.notes_settings_open = true;
}

fn draw_settings(ui: &mut Ui, st: &mut AppState, r: Rect) {
    let r = Rect::new(r.x, r.y + 4.0, r.w.min(430.0), r.h);
    let is_api = st.settings.notes_backend == "api";
    let title = if is_api {
        "Transcription API settings"
    } else {
        "Local Whisper settings"
    };
    let y = headline(ui, r, title) + 8.0;
    let (l1, p1, l2, p2) = if is_api {
        (
            "Endpoint URL",
            "https://api.groq.com/openai/v1/audio/transcriptions",
            "API key",
            "gsk_... or sk-...",
        )
    } else {
        (
            "whisper-cli path (blank = PATH)",
            "C:\\path\\to\\whisper-cli.exe",
            "Model .bin path",
            "C:\\path\\to\\ggml-base.bin",
        )
    };
    ui.c.text(
        l1,
        Rect::new(r.x, y, r.w, 15.0),
        &TextStyle::caption().color(palette::TEXT_DIM),
    );
    let f1 = Rect::new(r.x, y + 16.0, r.w, 30.0);
    let b1 = if is_api {
        &mut st.ui.notes_api_url_input
    } else {
        &mut st.ui.notes_whisper_input
    };
    ui.text_input(wid("notes.cfg.1"), f1, b1, p1, 512);

    let y2 = f1.bottom() + 8.0;
    ui.c.text(
        l2,
        Rect::new(r.x, y2, r.w, 15.0),
        &TextStyle::caption().color(palette::TEXT_DIM),
    );
    let f2 = Rect::new(r.x, y2 + 16.0, r.w, 30.0);
    let b2 = if is_api {
        &mut st.ui.notes_api_key_input
    } else {
        &mut st.ui.notes_model_input
    };
    ui.text_input(wid("notes.cfg.2"), f2, b2, p2, 512);

    let by = r.bottom() - PILL_SMALL - 6.0;
    let sw = ui.pill_width("Save", false, true);
    if ui
        .pill(
            wid("notes.cfg.save"),
            Rect::new(r.x, by, sw, PILL_SMALL),
            "Save",
            None,
            PillStyle::Primary(ACCENT),
        )
        .clicked
    {
        if is_api {
            st.settings.notes_api_url = st.ui.notes_api_url_input.trim().to_string();
            st.settings.notes_api_key = st.ui.notes_api_key_input.trim().to_string();
        } else {
            st.settings.notes_whisper_path = st.ui.notes_whisper_input.trim().to_string();
            st.settings.notes_whisper_model = st.ui.notes_model_input.trim().to_string();
        }
        st.ui.notes_settings_open = false;
        st.cmd(Command::SaveSettings);
    }
    let bw = ui.pill_width("Back", false, true);
    if ui
        .pill(
            wid("notes.cfg.back"),
            Rect::new(r.x + sw + 8.0, by, bw, PILL_SMALL),
            "Back",
            None,
            PillStyle::Neutral,
        )
        .clicked
    {
        st.ui.notes_settings_open = false;
    }
}

fn draw_idle(ui: &mut Ui, st: &mut AppState, r: Rect) {
    let r = Rect::new(r.x, r.y + 4.0, r.w.min(420.0), r.h);
    let y = headline(ui, r, "Oyen takes your meeting notes");
    let body = "Listens to your microphone and PC sound with no bot joining. Stop when it's over to save the transcript as Markdown in Documents › Oyenza Studio › Notes.";
    let y = para(
        ui,
        Rect::new(r.x, y + 6.0, r.w, 60.0),
        body,
        palette::TEXT_DIM,
    );
    // Backend toggle: Local (Whisper, default) or OpenAI-compatible API.
    let is_api = st.settings.notes_backend == "api";
    let mode_label = if is_api {
        "Mode: API"
    } else {
        "Mode: Local (Whisper)"
    };
    let mw = ui.pill_width(mode_label, false, true);
    if ui
        .pill(
            wid("notes.backend"),
            Rect::new(r.x, y + 10.0, mw, PILL_SMALL),
            mode_label,
            None,
            PillStyle::Utility,
        )
        .clicked
    {
        st.settings.notes_backend = if is_api { "local".into() } else { "api".into() };
        st.cmd(Command::SaveSettings);
    }
    let cw = ui.pill_width("Configure", false, true);
    if ui
        .pill(
            wid("notes.configure"),
            Rect::new(r.x + mw + 8.0, y + 10.0, cw, PILL_SMALL),
            "Configure",
            None,
            PillStyle::Neutral,
        )
        .clicked
    {
        open_notes_settings(st);
    }
    let y = y + 10.0 + PILL_SMALL;
    let foot = Rect::new(r.x, r.bottom() - PILL_SMALL - 6.0, r.w, PILL_SMALL);
    // Only what the line shows: a meeting's transcript can run to thousands of lines.
    let last = st
        .notes
        .last
        .as_ref()
        .map(|l| (l.notes.title.clone(), l.notes.secs));
    match last {
        Some((title, secs)) => {
            let line = format!(
                "Last: {title} \u{b7} {} min",
                (secs as f32 / 60.0).round().max(1.0)
            );
            let w = ui.pill_width("Open", true, true);
            ui.c.text(
                &line,
                Rect::new(foot.x, foot.y, foot.w - w - 10.0, foot.h),
                &TextStyle::footnote().color(palette::TEXT_DIM),
            );
            if ui
                .pill(
                    wid("notes.open-last"),
                    Rect::new(foot.right() - w, foot.y, w, PILL_SMALL),
                    "Open",
                    Some(Icon::Open),
                    PillStyle::Utility,
                )
                .clicked
            {
                st.cmd(Command::Notes(NotesCmd::Open));
            }
        }
        None => {
            para(
                ui,
                Rect::new(r.x, (y + 10.0).max(foot.y + 6.0), r.w, 30.0),
                "Let people know you're taking notes.",
                palette::TEXT_FAINT,
            );
        }
    }
}

fn draw_listening(ui: &mut Ui, st: &mut AppState, r: Rect) {
    let r = Rect::new(r.x, r.y + 4.0, r.w.min(420.0), r.h);
    let y = headline(ui, r, "Oyen is listening");
    let live = st.notes.live;
    // With live words the bars sit right under the headline: the words get the room.
    let (y, row) = match live {
        Some(_) => (y + 8.0, METER_ROW_LIVE),
        None => (
            para(
                ui,
                Rect::new(r.x, y + 4.0, r.w, 40.0),
                "Stop when the meeting ends, and he'll write it up.",
                palette::TEXT_DIM,
            ) + 14.0,
            METER_ROW,
        ),
    };
    let rows = [
        ("You", "microphone", st.notes.mic_on, st.notes.mic),
        ("The call", OWN_SOUND, st.notes.pc_on, st.notes.pc),
    ];
    for (i, (name, source, on, level)) in rows.into_iter().enumerate() {
        let ry = y + i as f32 * row;
        let label = TextStyle::footnote().weight(Weight::Semibold);
        ui.c.text(name, Rect::new(r.x, ry, 70.0, 16.0), &label);
        let bar = Rect::new(r.x + 74.0, ry + 5.0, (r.w - 74.0).max(0.0), BAR_H);
        if on {
            ui.c.fill_rrect(bar, BAR_H / 2.0, palette::SURFACE);
            // A square-root scale, so quiet speech still moves the bar.
            let w = (bar.w * level.clamp(0.0, 1.0).sqrt()).max(BAR_H);
            ui.c.fill_rrect(Rect::new(bar.x, bar.y, w, bar.h), BAR_H / 2.0, ACCENT);
        } else {
            let off = format!("No {source}");
            ui.c.text(
                &off,
                Rect::new(bar.x, ry, bar.w, 16.0),
                &TextStyle::footnote().color(palette::TEXT_FAINT),
            );
        }
    }
    let foot = y + 2.0 * row + 6.0;
    match live {
        Some(state) => draw_words(
            ui,
            st,
            Rect::new(
                r.x,
                foot - 2.0,
                r.w,
                (r.y - 4.0 + HEIGHT - 6.0 - (foot - 2.0)).max(0.0),
            ),
            state,
        ),
        None => {
            para(
                ui,
                Rect::new(r.x, foot, r.w, 30.0),
                "Let people know you're taking notes.",
                palette::TEXT_FAINT,
            );
        }
    }
    // The bars follow the voices.
    ui.request_live();
}

/// The live words in `r`: the last turns, the newest line at the bottom
/// once they fill it, the words that may still change in grey. Until the
/// first word, and when the line is down or live words are off for this
/// meeting, a line saying so.
fn draw_words(ui: &mut Ui, st: &AppState, r: Rect, state: LiveState) {
    let w = &st.notes.words;
    let said = w.turns.join("\n");
    let note = match state {
        LiveState::Connecting | LiveState::On if said.is_empty() && w.grey.is_empty() => {
            Some("Words will show here as people talk\u{2026}")
        }
        LiveState::Connecting | LiveState::On => None,
        LiveState::Again => Some("Reconnecting\u{2026} The recording goes on."),
        LiveState::Off(LiveOff::NotOffered) => Some(
            "Live words aren't available right now. Oyen writes the notes after Stop, as before.",
        ),
        LiveState::Off(LiveOff::Cap) => Some(
            "This month's live minutes are used up. Oyen writes the notes after Stop, as before.",
        ),
        LiveState::Off(LiveOff::NotAllowed) => {
            Some("Live words aren't on this account. Oyen writes the notes after Stop, as before.")
        }
        LiveState::Off(LiveOff::GaveUp) => {
            Some("Live words stopped. The recording goes on, and Oyen writes the notes after Stop.")
        }
    };
    let mut r = r;
    if let Some(note) = note {
        let style = TextStyle::caption().color(palette::TEXT_FAINT).wrap().top();
        let (_, h) = ui.c.measure(note, &style, r.w);
        // Under the words when there are some; where they would start when not.
        let y = if said.is_empty() {
            r.y + 2.0
        } else {
            r.bottom() - h
        };
        ui.c.text(note, Rect::new(r.x, y, r.w, h + 1.0), &style);
        r.h = (r.h - h - 4.0).max(0.0);
        if said.is_empty() {
            return;
        }
    }
    let all = match (said.is_empty(), w.grey.is_empty()) {
        (_, true) => said.clone(),
        (true, false) => w.grey.clone(),
        (false, false) => format!("{said} {}", w.grey),
    };
    let style = TextStyle::footnote().wrap().top();
    let (_, h) = ui.c.measure(&all, &style, r.w);
    // From the top while they fit; then the newest stay in sight.
    let y = if h <= r.h { r.y } else { r.bottom() - h };
    ui.c.clip(r);
    // Everything in grey, then the final words over it in white: the same
    // lines, since the final words are the start of the same text.
    ui.c.text(
        &all,
        Rect::new(r.x, y, r.w, h + 1.0),
        &style.color(palette::TEXT_FAINT),
    );
    if !said.is_empty() {
        ui.c.text(
            &said,
            Rect::new(r.x, y, r.w, h + 1.0),
            &style.color(palette::TEXT),
        );
    }
    ui.c.unclip();
}

fn draw_sending(ui: &mut Ui, r: Rect, sent: u32, parts: u32) {
    let r = Rect::new(r.x, r.y + 4.0, r.w.min(420.0), r.h);
    let y = headline(ui, r, "Sending the meeting to Oyen");
    let line = if parts > 1 {
        format!("Part {} of {parts}", (sent + 1).min(parts))
    } else {
        "One part".to_string()
    };
    let y = para(
        ui,
        Rect::new(r.x, y + 4.0, r.w, 20.0),
        &line,
        palette::TEXT_DIM,
    ) + 12.0;
    let bar = Rect::new(r.x, y, r.w, BAR_H);
    ui.c.fill_rrect(bar, BAR_H / 2.0, palette::SURFACE);
    let done = if parts == 0 {
        0.0
    } else {
        sent as f32 / parts as f32
    };
    ui.c.fill_rrect(
        Rect::new(bar.x, bar.y, (bar.w * done).max(BAR_H), bar.h),
        BAR_H / 2.0,
        ACCENT,
    );
    para(
        ui,
        Rect::new(r.x, y + 20.0, r.w, 40.0),
        "You can close the island: the notes come by themselves.",
        palette::TEXT_FAINT,
    );
}

fn draw_writing(ui: &mut Ui, st: &AppState, r: Rect, since: f64) {
    let r = Rect::new(r.x, r.y + 4.0, r.w.min(420.0), r.h);
    let y = headline(ui, r, "Oyen is writing your notes\u{2026}");
    // About a minute for each 20 minutes of meeting, as the server takes it.
    let mins = (st.notes.secs / 1200.0).ceil().max(1.0) as u32;
    let line = format!(
        "{} so far \u{b7} usually about {mins} min for a meeting this long",
        fmt_length(st.now - since)
    );
    let y = para(
        ui,
        Rect::new(r.x, y + 4.0, r.w, 36.0),
        &line,
        palette::TEXT_DIM,
    );
    para(
        ui,
        Rect::new(r.x, y + 12.0, r.w, 40.0),
        "You can close the island: the notes come by themselves.",
        palette::TEXT_FAINT,
    );
}

fn draw_ready(ui: &mut Ui, st: &mut AppState, r: Rect) {
    // Only what the page shows: a meeting's transcript can run to thousands of lines.
    let Some((title, secs, s, actions, summary)) = st.notes.last.as_ref().map(|l| {
        (
            l.notes.title.clone(),
            l.notes.secs,
            l.started,
            l.notes.actions.len(),
            l.notes.summary.iter().take(6).cloned().collect::<Vec<_>>(),
        )
    }) else {
        return;
    };
    let r = Rect::new(r.x, r.y + 2.0, r.w.min(440.0), r.h);
    let title_st = TextStyle::headline();
    ui.c.text(&title, Rect::new(r.x, r.y, r.w, 20.0), &title_st);
    let when = format!(
        "{:02}:{:02} \u{b7} {} min \u{b7} {actions} action item{}",
        s.hour,
        s.minute,
        (secs as f32 / 60.0).round().max(1.0),
        if actions == 1 { "" } else { "s" }
    );
    ui.c.text(
        &when,
        Rect::new(r.x, r.y + 22.0, r.w, 15.0),
        &TextStyle::caption().color(palette::TEXT_DIM),
    );
    // The summary's first lines, as many as fit above the buttons.
    let buttons_y = r.bottom() - PILL_SMALL - 6.0;
    let mut y = r.y + 44.0;
    let body = TextStyle::footnote().wrap().top();
    ui.c.clip(Rect::new(r.x, y, r.w, buttons_y - 8.0 - y));
    for line in &summary {
        let text = format!("\u{2022}  {line}");
        let (_, h) = ui.c.measure(&text, &body, r.w);
        if y + h > buttons_y - 8.0 {
            break;
        }
        ui.c.text(&text, Rect::new(r.x, y, r.w, h + 1.0), &body);
        y += h + 3.0;
    }
    ui.c.unclip();
    let clicks = buttons(
        ui,
        r.x,
        buttons_y,
        &[
            (
                "notes.open",
                "Open notes",
                Some(Icon::Open),
                PillStyle::Primary(ACCENT),
            ),
            ("notes.copy", "Copy", Some(Icon::Copy), PillStyle::Neutral),
            ("notes.folder", "", Some(Icon::Folder), PillStyle::Utility),
            ("notes.done", "Done", None, PillStyle::Utility),
        ],
    );
    for (clicked, cmd) in clicks.into_iter().zip([
        NotesCmd::Open,
        NotesCmd::Copy,
        NotesCmd::Folder,
        NotesCmd::Done,
    ]) {
        if clicked {
            st.cmd(Command::Notes(cmd));
        }
    }
    if let Some((text, until)) = st.ui.notes_note.clone() {
        if ui.now < until {
            let w = ui.c.measure(&text, &TextStyle::caption(), 200.0).0 + 2.0;
            ui.c.text(
                &text,
                Rect::new(r.right() - w, r.y + 22.0, w, 15.0),
                &TextStyle::caption().color(ACCENT),
            );
        }
    }
}

fn draw_failed(ui: &mut Ui, st: &mut AppState, r: Rect, p: Problem) {
    let r = Rect::new(r.x, r.y + 18.0, r.w.min(420.0), r.h);
    let y = headline(ui, r, p.title());
    let y = para(
        ui,
        Rect::new(r.x, y + 4.0, r.w, 60.0),
        &p.line(),
        palette::TEXT_DIM,
    ) + 14.0;
    let mut list: Vec<(&str, &str, Option<Icon>, PillStyle)> = Vec::new();
    let mut cmds = Vec::new();
    if p == Problem::Capture(CaptureIssue::MicDenied) {
        list.push((
            "notes.mic-settings",
            "Open microphone settings",
            Some(Icon::Open),
            PillStyle::Primary(ACCENT),
        ));
        cmds.push(Some(Command::OpenUrl(MIC_SETTINGS.into())));
    }
    let kept = st.ui.notes_kept;
    let show_cfg = matches!(
        p,
        Problem::Local(_) | Problem::SignedOut | Problem::Unfinished | Problem::ProRequired
    );
    if kept && (matches!(p, Problem::Local(_)) || p.clone().retryable()) {
        let label = if p == Problem::Unfinished {
            "Write it up"
        } else {
            "Try again"
        };
        list.push(("notes.retry", label, None, PillStyle::Primary(ACCENT)));
        cmds.push(Some(Command::Notes(NotesCmd::Retry)));
    }
    if show_cfg {
        list.push(("notes.fail.cfg", "Configure", None, PillStyle::Neutral));
        cmds.push(None);
    }
    if kept {
        list.push((
            "notes.discard",
            "Throw away",
            Some(Icon::Trash),
            PillStyle::Utility,
        ));
        cmds.push(Some(Command::Notes(NotesCmd::Discard)));
    } else {
        list.push(("notes.done", "OK", None, PillStyle::Utility));
        cmds.push(Some(Command::Notes(NotesCmd::Done)));
    }
    for (clicked, cmd) in buttons(ui, r.x, y, &list).into_iter().zip(cmds) {
        if clicked {
            match cmd {
                Some(c) => st.cmd(c),
                None => open_notes_settings(st),
            }
        }
    }
}
