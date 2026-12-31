//! Minimal RFC 5545 iCalendar (`.ics`) parser for the Today tab's local
//! Google Calendar integration (no OAuth or Oyenza account required).
//!
//! Handles line unfolding, `VEVENT` blocks, `VALUE=DATE` all-day events,
//! `YYYYMMDDTHHMMSS[Z]` timestamps (with UTC-to-local conversion), and basic
//! text unescaping.

use crate::agenda::{self, Answer, Event, Source, Sources};
use crate::datetime::{civil_from_days, days_from_civil};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IcsEvent {
    pub title: String,
    /// Calendar day as `YYYY-MM-DD` (UTC when `utc` is true, else local).
    pub day: String,
    /// Minutes since midnight (None for all-day events).
    pub start_min: Option<u32>,
    /// End calendar day as `YYYY-MM-DD` (defaults to `day`).
    pub end_day: String,
    /// Minutes since midnight (None when unknown or all-day).
    pub end_min: Option<u32>,
    /// Whether the parsed timestamp ended with `Z` (UTC).
    pub utc: bool,
    pub location: Option<String>,
}

/// Parse an `.ics` document into sorted [`IcsEvent`]s.
pub fn parse(raw: &str) -> Vec<IcsEvent> {
    let unfolded = unfold(raw);
    let mut events = Vec::new();
    let mut cur: Option<IcsEvent> = None;

    for line in unfolded.lines() {
        let line = line.trim_end_matches('\r');
        if line == "BEGIN:VEVENT" {
            cur = Some(IcsEvent::default());
            continue;
        }
        if line == "END:VEVENT" {
            if let Some(mut ev) = cur.take() {
                if !ev.day.is_empty() && !ev.title.is_empty() {
                    if ev.end_day.is_empty() {
                        ev.end_day = ev.day.clone();
                    }
                    events.push(ev);
                }
            }
            continue;
        }
        let Some(ev) = cur.as_mut() else { continue };
        let Some((key_full, val)) = line.split_once(':') else {
            continue;
        };
        let key = key_full.split(';').next().unwrap_or(key_full);
        match key {
            "SUMMARY" => ev.title = unescape(val.trim()),
            "LOCATION" => {
                let loc = unescape(val.trim());
                if !loc.is_empty() {
                    ev.location = Some(loc);
                }
            }
            "DTSTART" => {
                let (day, min, utc) = parse_dt(val.trim());
                if let Some(d) = day {
                    ev.day = d;
                    ev.start_min = min;
                    ev.utc = utc;
                }
            }
            "DTEND" => {
                let (day, min, _) = parse_dt(val.trim());
                if let Some(d) = day {
                    ev.end_day = d;
                }
                ev.end_min = min;
            }
            _ => {}
        }
    }
    events.sort_by(|a, b| {
        a.day
            .cmp(&b.day)
            .then_with(|| a.start_min.cmp(&b.start_min))
            .then_with(|| a.title.cmp(&b.title))
    });
    events
}

/// Filter events for a given `YYYY-MM-DD` day key.
pub fn events_on<'a>(events: &'a [IcsEvent], day: &str) -> Vec<&'a IcsEvent> {
    events.iter().filter(|e| e.day == day).collect()
}

/// Convert parsed [`IcsEvent`]s into a [`poni_core::agenda::Answer`] covering
/// `today` through the next `agenda::ASK_DAYS` days, shifting UTC timestamps
/// by `tz_offset_min` (e.g. `+330` for IST).
pub fn to_agenda(events: &[IcsEvent], today: &str, tz_offset_min: i32) -> Answer {
    let start_days = parse_day_key(today).unwrap_or(0);
    let end_days = start_days + agenda::ASK_DAYS as i64;
    let mut out = Vec::new();
    for ev in events {
        let Some(ev_start_day) = parse_day_key(&ev.day) else {
            continue;
        };
        let ev_end_day = parse_day_key(&ev.end_day).unwrap_or(ev_start_day);
        let is_all_day = ev.start_min.is_none()
            || (ev.start_min == Some(0) && ev.end_min == Some(0) && ev_end_day > ev_start_day);
        if is_all_day {
            // All-day event: keep if it overlaps [start_days, end_days].
            if ev_end_day < start_days || ev_start_day > end_days {
                continue;
            }
            let end_excl = if ev_end_day <= ev_start_day {
                ev_start_day + 1
            } else {
                ev_end_day
            };
            out.push(Event {
                title: ev.title.clone(),
                start: fmt_day(ev_start_day),
                end: fmt_day(end_excl),
                all_day: true,
                place: ev.location.clone(),
                join: ev
                    .location
                    .as_deref()
                    .filter(|l| l.starts_with("https://"))
                    .map(str::to_string),
                link: None,
            });
        } else {
            let sm = ev.start_min.unwrap_or(0) as i32;
            let em = ev.end_min.unwrap_or(ev.start_min.unwrap_or(0) + 60) as i32;
            let off = if ev.utc { tz_offset_min } else { 0 };
            let (sd, smin) = shift_day_min(ev_start_day, sm, off);
            let (ed, emin) = shift_day_min(ev_end_day, em, off);
            if ed < start_days || sd > end_days {
                continue;
            }
            out.push(Event {
                title: ev.title.clone(),
                start: format!("{} {:02}:{:02}", fmt_day(sd), smin / 60, smin % 60),
                end: format!("{} {:02}:{:02}", fmt_day(ed), emin / 60, emin % 60),
                all_day: false,
                place: ev.location.clone(),
                join: ev
                    .location
                    .as_deref()
                    .filter(|l| l.starts_with("https://"))
                    .map(str::to_string),
                link: None,
            });
        }
    }
    out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.title.cmp(&b.title)));
    Answer {
        day: today.to_string(),
        days: agenda::ASK_DAYS,
        through: None,
        weeks: Some(true),
        apps: Sources {
            googlecalendar: Source::On,
            gmail: Source::Off,
        },
        events: out,
        flights: Vec::new(),
    }
}

fn shift_day_min(day: i64, min: i32, offset_min: i32) -> (i64, u32) {
    let total = min + offset_min;
    let day_shift = total.div_euclid(1440) as i64;
    let m = total.rem_euclid(1440) as u32;
    (day + day_shift, m)
}

fn parse_day_key(s: &str) -> Option<i64> {
    if s.len() < 10 || s.as_bytes()[4] != b'-' || s.as_bytes()[7] != b'-' {
        return None;
    }
    let y: i32 = s[0..4].parse().ok()?;
    let m: u8 = s[5..7].parse().ok()?;
    let d: u8 = s[8..10].parse().ok()?;
    Some(days_from_civil(y, m, d))
}

fn fmt_day(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn unfold(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for line in raw.split('\n') {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            out.push_str(rest);
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(line);
        }
    }
    out
}

fn parse_dt(v: &str) -> (Option<String>, Option<u32>, bool) {
    if v.len() < 8 || !v.as_bytes()[..8].iter().all(|b| b.is_ascii_digit()) {
        return (None, None, false);
    }
    let day = format!("{}-{}-{}", &v[0..4], &v[4..6], &v[6..8]);
    let utc = v.ends_with('Z');
    if v.len() >= 13
        && v.as_bytes()[8] == b'T'
        && v.as_bytes()[9..13].iter().all(|b| b.is_ascii_digit())
    {
        let hh: u32 = v[9..11].parse().unwrap_or(0);
        let mm: u32 = v[11..13].parse().unwrap_or(0);
        (Some(day), Some(hh.min(23) * 60 + mm.min(59)), utc)
    } else {
        (Some(day), None, false)
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push(' '),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_folded_timed_and_all_day_events() {
        let raw = "BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
DTSTART:20261221T093000Z\r\n\
DTEND:20261221T103000Z\r\n\
SUMMARY:Team Standup\\, Q4\r\n\
LOCATION:Room A\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
DTSTART;VALUE=DATE:20261221\r\n\
SUMMARY:Release\r\n Day\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
        let evs = parse(raw);
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].title, "ReleaseDay");
        assert_eq!(evs[0].start_min, None);
        assert_eq!(evs[1].title, "Team Standup, Q4");
        assert_eq!(evs[1].day, "2026-12-21");
        assert_eq!(evs[1].start_min, Some(9 * 60 + 30));
        assert_eq!(evs[1].end_min, Some(10 * 60 + 30));
        assert!(evs[1].utc);
        assert_eq!(evs[1].location.as_deref(), Some("Room A"));
        assert_eq!(events_on(&evs, "2026-12-21").len(), 2);
        assert_eq!(events_on(&evs, "2026-12-22").len(), 0);
    }

    #[test]
    fn converts_utc_events_to_local_agenda() {
        let raw = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART:20261221T190000Z\r\nDTEND:20261221T200000Z\r\nSUMMARY:Late Call\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let evs = parse(raw);
        // +05:30 = +330 minutes -> 19:00 UTC becomes 00:30 next day.
        let ag = to_agenda(&evs, "2026-12-21", 330);
        assert_eq!(ag.apps.googlecalendar, Source::On);
        assert_eq!(ag.events.len(), 1);
        assert_eq!(ag.events[0].start, "2026-12-22 00:30");
        assert_eq!(ag.events[0].end, "2026-12-22 01:30");
    }
}
