//! Minimal RFC 5545 iCalendar (`.ics`) parser for the Today tab's local
//! Google Calendar integration (no OAuth or Oyenza account required).
//!
//! Handles line unfolding, `VEVENT` blocks, `VALUE=DATE` all-day events,
//! `YYYYMMDDTHHMMSS[Z]` timestamps, and basic text unescaping.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IcsEvent {
    pub title: String,
    /// Local or UTC calendar day as `YYYY-MM-DD`.
    pub day: String,
    /// Minutes since midnight (None for all-day events).
    pub start_min: Option<u32>,
    /// Minutes since midnight (None when unknown or all-day).
    pub end_min: Option<u32>,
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
            if let Some(ev) = cur.take() {
                if !ev.day.is_empty() && !ev.title.is_empty() {
                    events.push(ev);
                }
            }
            continue;
        }
        let Some(ev) = cur.as_mut() else { continue };
        let Some((key_full, val)) = line.split_once(':') else { continue };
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
                let (day, min) = parse_dt(val.trim());
                if let Some(d) = day {
                    ev.day = d;
                    ev.start_min = min;
                }
            }
            "DTEND" => {
                let (_, min) = parse_dt(val.trim());
                ev.end_min = min;
            }
            _ => {}
        }
    }
    events.sort_by(|a, b| a.day.cmp(&b.day).then_with(|| a.start_min.cmp(&b.start_min)).then_with(|| a.title.cmp(&b.title)));
    events
}

/// Filter events for a given `YYYY-MM-DD` day key.
pub fn events_on<'a>(events: &'a [IcsEvent], day: &str) -> Vec<&'a IcsEvent> {
    events.iter().filter(|e| e.day == day).collect()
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

fn parse_dt(v: &str) -> (Option<String>, Option<u32>) {
    if v.len() < 8 || !v.as_bytes()[..8].iter().all(|b| b.is_ascii_digit()) {
        return (None, None);
    }
    let day = format!("{}-{}-{}", &v[0..4], &v[4..6], &v[6..8]);
    if v.len() >= 13 && v.as_bytes()[8] == b'T' && v.as_bytes()[9..13].iter().all(|b| b.is_ascii_digit()) {
        let hh: u32 = v[9..11].parse().unwrap_or(0);
        let mm: u32 = v[11..13].parse().unwrap_or(0);
        (Some(day), Some(hh.min(23) * 60 + mm.min(59)))
    } else {
        (Some(day), None)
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
        assert_eq!(evs[1].location.as_deref(), Some("Room A"));
        assert_eq!(events_on(&evs, "2026-12-21").len(), 2);
        assert_eq!(events_on(&evs, "2026-12-22").len(), 0);
    }
}
