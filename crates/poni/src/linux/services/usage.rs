//! On-demand AI usage reader reusing `studio_usage` directly.
//!
//! Reads local sign-in files and executes provider HTTP requests via system
//! `curl` (no extra HTTP/TLS crates). Never polls at rest — runs only when
//! the AI tab is opened or the user clicks Refresh.

use crate::linux::{clock, paths};
use poni_core::datetime::{days_from_civil, fmt_clock, fmt_date_short, WEEKDAY_SHORT};
use poni_core::settings::UsageSettings;
use serde::Serialize;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use studio_usage::{
    all, pace, Ctx, Dirs, Got, Method, Money, NetFail, Os, Provider, ProviderId, Reach, Reply,
    Request, Snapshot, Source, Step, Trouble, Want,
};

const OLD_S: i64 = 10 * 60;

/// Cached outcome from the latest refresh for one provider (kept in memory only).
#[derive(Debug, Clone)]
pub struct ProviderReading {
    pub snapshot: Option<Snapshot>,
    pub trouble: Option<Trouble>,
    pub checked_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UsageWindowView {
    pub label: String,
    pub pct: u32,
    pub used: f32,
    pub right: String,
    pub resets_at: Option<i64>,
    pub resets_text: String,
    pub resets_hover: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UsageSpendView {
    pub label: String,
    pub value: String,
}

/// Compact JSON-serializable card sent over D-Bus to the GNOME AI tab.
#[derive(Debug, Clone, Serialize)]
pub struct UsageCard {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub plan: String,
    pub account: String,
    pub status: String, // "ok" | "trouble" | "quiet"
    pub source: String, // "local" | "online" | ""
    pub as_of: i64,
    pub balance: String,
    pub balance_word: String,
    pub spend: Vec<UsageSpendView>,
    pub tokens_today: String,
    pub days: Vec<f64>,
    pub note: String,
    pub warn_short: String,
    pub trouble_title: String,
    pub trouble_line: String,
    pub error: String,
    pub action_label: String,
    pub action_does: String, // "refresh" | "key" | "url" | ""
    pub action_url: String,
    pub windows: Vec<UsageWindowView>,
}

/// Row for the Windows-style Services list (11 providers; Oyenza Inference omitted).
#[derive(Debug, Clone, Serialize)]
pub struct UsageServiceRow {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub shown: bool,
    pub status_text: String,
    pub status_warn: bool,
    pub takes_key: bool,
    pub has_key: bool,
    pub key_secret: String,
    pub key_hint: String,
    pub key_url: String,
    pub key_host: String,
    pub action_kind: String, // "add_key" | "change_key" | ""
}

pub struct BuiltViews {
    pub cards: Vec<UsageCard>,
    pub services: Vec<UsageServiceRow>,
    pub updated_at: i64,
    pub updated_text: String,
}

/// Matching icon file basename exported from `crates/poni/src/icons.rs`.
pub fn icon_name(id: ProviderId) -> &'static str {
    match id {
        ProviderId::Codex => "openai",
        ProviderId::Claude => "claude",
        ProviderId::OpenCode => "opencode",
        ProviderId::Gemini => "gemini",
        ProviderId::Antigravity => "antigravity",
        ProviderId::Cursor => "cursor",
        ProviderId::Copilot => "copilot",
        ProviderId::Kimi => "kimi",
        ProviderId::Zai => "zai",
        ProviderId::MiniMax => "minimax",
        ProviderId::OpenRouter => "openrouter",
        ProviderId::Oyenza => "oyenza",
    }
}

/// Build Linux `Dirs` mapping XDG directories for `studio_usage` readers.
pub fn build_dirs(provider: &dyn Provider) -> Dirs {
    let home = env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let config = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let local = env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let mut env_pairs = Vec::new();
    for &key in provider.env() {
        if let Ok(val) = env::var(key) {
            if !val.trim().is_empty() {
                env_pairs.push((key.to_string(), val));
            }
        }
    }
    Dirs {
        os: Os::Mac, // Unix path separator `/` for Linux paths
        home,
        config,
        local,
        env: env_pairs,
    }
}

/// Refresh all local-first AI providers on demand and return raw readings.
pub fn refresh_readings() -> BTreeMap<ProviderId, ProviderReading> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let mut out = BTreeMap::new();
    for provider in all() {
        let id = provider.id();
        // Skip Oyenza Inference (account sign-in is intentionally disabled locally).
        if id == ProviderId::Oyenza {
            continue;
        }
        let dirs = build_dirs(provider);
        let mut got: Vec<Got> = provider.wants(&dirs).iter().map(read_want).collect();
        let mut replies: Vec<Result<Reply, NetFail>> = Vec::new();
        let outcome = loop {
            let cx = Ctx {
                dirs: &dirs,
                got: &got,
                now,
                reach: Reach::Online,
            };
            match provider.next(&cx, &replies) {
                Step::Fetch(req) => {
                    if replies.len() >= 4 {
                        break Err(Trouble::Unreadable("too many steps".into()));
                    }
                    replies.push(exec_curl(&req));
                }
                Step::Read(wants) => {
                    if got.len() >= 64 {
                        break Err(Trouble::Unreadable("too many reads".into()));
                    }
                    got.extend(wants.iter().map(read_want));
                }
                Step::Run(_cli) => {
                    replies.push(Err(NetFail::Other("CLI runner unavailable".into())));
                }
                Step::Done(res) => break res,
            }
        };

        let reading = match outcome {
            Ok(snap) => ProviderReading {
                snapshot: Some(snap),
                trouble: None,
                checked_at: now,
            },
            Err(t) => ProviderReading {
                snapshot: None,
                trouble: Some(t),
                checked_at: now,
            },
        };
        out.insert(id, reading);
    }
    out
}

/// Build Windows-parity visible cards and the 11-row Services list from readings.
pub fn build_views(
    readings: &BTreeMap<ProviderId, ProviderReading>,
    settings: &UsageSettings,
    use_24h: bool,
    now: i64,
) -> BuiltViews {
    let mut cards = Vec::new();
    let mut services = Vec::with_capacity(ProviderId::ALL.len());
    let mut updated_at = 0i64;

    for provider in all() {
        let id = provider.id();
        if id == ProviderId::Oyenza {
            continue;
        }
        let rd = readings.get(&id);
        if let Some(r) = rd {
            updated_at = updated_at.max(r.checked_at);
        }

        let key_ask = provider.takes_key();
        let kept = key_ask.is_some_and(|k| has_saved_key(k.secret));
        let is_shown = is_provider_shown(id, rd, settings, kept);
        let snap = rd.and_then(|r| visible_snapshot(r));
        let trouble = rd
            .and_then(|r| r.trouble.as_ref())
            .filter(|t| **t != Trouble::NeedsOnline);

        if is_shown {
            if let Some(s) = snap {
                cards.push(snapshot_to_card(id, s, trouble, now, use_24h));
            } else if let Some(t) = trouble {
                let w = trouble_words(id, t);
                cards.push(UsageCard {
                    id: id.key().to_string(),
                    name: id.name().to_string(),
                    icon: icon_name(id).to_string(),
                    plan: String::new(),
                    account: String::new(),
                    status: "trouble".to_string(),
                    source: String::new(),
                    as_of: 0,
                    balance: String::new(),
                    balance_word: String::new(),
                    spend: Vec::new(),
                    tokens_today: String::new(),
                    days: Vec::new(),
                    note: String::new(),
                    warn_short: String::new(),
                    trouble_title: w.title,
                    trouble_line: w.line.clone(),
                    error: w.line,
                    action_label: w.act_label,
                    action_does: w.act_does,
                    action_url: w.act_url,
                    windows: Vec::new(),
                });
            } else if kept {
                cards.push(quiet_card(id, "Checking…"));
            } else if settings.added.iter().any(|k| k == id.key()) && key_ask.is_some() {
                let w = trouble_words(id, &Trouble::NeedsKey);
                cards.push(UsageCard {
                    id: id.key().to_string(),
                    name: id.name().to_string(),
                    icon: icon_name(id).to_string(),
                    plan: String::new(),
                    account: String::new(),
                    status: "trouble".to_string(),
                    source: String::new(),
                    as_of: 0,
                    balance: String::new(),
                    balance_word: String::new(),
                    spend: Vec::new(),
                    tokens_today: String::new(),
                    days: Vec::new(),
                    note: String::new(),
                    warn_short: String::new(),
                    trouble_title: w.title,
                    trouble_line: w.line.clone(),
                    error: w.line,
                    action_label: w.act_label,
                    action_does: w.act_does,
                    action_url: w.act_url,
                    windows: Vec::new(),
                });
            }
        }

        let (status_text, status_warn) = service_status(id, rd, kept);
        let found = snap.is_some();
        let action_kind = if key_ask.is_some() {
            if kept {
                "change_key"
            } else if found {
                ""
            } else {
                "add_key"
            }
        } else {
            ""
        };

        services.push(UsageServiceRow {
            id: id.key().to_string(),
            name: id.name().to_string(),
            icon: icon_name(id).to_string(),
            shown: is_shown,
            status_text,
            status_warn,
            takes_key: key_ask.is_some(),
            has_key: kept,
            key_secret: key_ask.map(|k| k.secret.to_string()).unwrap_or_default(),
            key_hint: key_ask.map(|k| k.hint.to_string()).unwrap_or_default(),
            key_url: key_ask.map(|k| k.url.to_string()).unwrap_or_default(),
            key_host: key_ask.map(|k| host(k.url).to_string()).unwrap_or_default(),
            action_kind: action_kind.to_string(),
        });
    }

    let updated_text = if updated_at > 0 {
        format!(
            "Updated {}",
            fmt_clock(&clock::local_from_unix(updated_at), use_24h)
        )
    } else {
        String::new()
    };

    BuiltViews {
        cards,
        services,
        updated_at,
        updated_text,
    }
}

fn is_provider_shown(
    id: ProviderId,
    rd: Option<&ProviderReading>,
    settings: &UsageSettings,
    has_key: bool,
) -> bool {
    if settings.hidden.iter().any(|k| k == id.key()) {
        return false;
    }
    if settings.added.iter().any(|k| k == id.key()) {
        return true;
    }
    match rd {
        Some(r) => !matches!(r.trouble, Some(Trouble::NotFound | Trouble::NeedsKey)),
        None => has_key,
    }
}

fn visible_snapshot(r: &ProviderReading) -> Option<&Snapshot> {
    match r.trouble {
        Some(Trouble::NotFound | Trouble::NeedsKey | Trouble::Disabled) => None,
        _ => r.snapshot.as_ref(),
    }
}

fn quiet_card(id: ProviderId, line: &str) -> UsageCard {
    UsageCard {
        id: id.key().to_string(),
        name: id.name().to_string(),
        icon: icon_name(id).to_string(),
        plan: String::new(),
        account: String::new(),
        status: "quiet".to_string(),
        source: String::new(),
        as_of: 0,
        balance: String::new(),
        balance_word: String::new(),
        spend: Vec::new(),
        tokens_today: String::new(),
        days: Vec::new(),
        note: String::new(),
        warn_short: String::new(),
        trouble_title: String::new(),
        trouble_line: line.to_string(),
        error: String::new(),
        action_label: String::new(),
        action_does: String::new(),
        action_url: String::new(),
        windows: Vec::new(),
    }
}

fn snapshot_to_card(
    id: ProviderId,
    snap: &Snapshot,
    trouble: Option<&Trouble>,
    now: i64,
    use_24h: bool,
) -> UsageCard {
    let windows: Vec<UsageWindowView> = snap
        .windows
        .iter()
        .map(|w| {
            let cur = w.at(now);
            let pct = (cur.used.clamp(0.0, 10.0) * 100.0 + 0.01) as u32;
            let right = match cur.count {
                Some((used, of)) if of > 0 => format!("{} of {}", group(used), group(of)),
                _ => format!("{pct}%"),
            };
            let resets_text = cur
                .resets_at
                .map(|at| resets_words(now, use_24h, at))
                .unwrap_or_default();
            let resets_hover = cur
                .resets_at
                .map(|at| in_words(at - now))
                .unwrap_or_default();
            UsageWindowView {
                label: cur.label,
                pct,
                used: cur.used.clamp(0.0, 1.0),
                right,
                resets_at: cur.resets_at,
                resets_text,
                resets_hover,
            }
        })
        .collect();

    let (balance, balance_word) = snap.balance.as_ref().map(money_words).unwrap_or_default();

    let spend: Vec<UsageSpendView> = snap
        .spend
        .iter()
        .take(3)
        .map(|s| UsageSpendView {
            label: s.label.clone(),
            value: s.money.fmt(),
        })
        .collect();

    let tokens_today = snap.tokens_today.map(fmt_tokens).unwrap_or_default();

    let days: Vec<f64> = if snap.days.len() >= 2 {
        snap.days
            .iter()
            .map(|d| {
                d.money
                    .as_ref()
                    .map(|m| m.micros.max(0) as f64)
                    .or(d.requests.map(|n| n as f64))
                    .unwrap_or(0.0)
            })
            .collect()
    } else {
        Vec::new()
    };

    let age = (now - snap.as_of).max(0);
    let note = match snap.source {
        Source::Local => format!("From {}'s log, {}", id.name(), ago(age)),
        Source::Online if age > OLD_S || trouble.is_some() => format!("Updated {}", ago(age)),
        Source::Online => String::new(),
    };

    let (warn_short, action_label, action_does, action_url) = match trouble {
        Some(t) => {
            let w = trouble_words(id, t);
            (w.short, w.act_label, w.act_does, w.act_url)
        }
        None => (String::new(), String::new(), String::new(), String::new()),
    };

    UsageCard {
        id: id.key().to_string(),
        name: id.name().to_string(),
        icon: icon_name(id).to_string(),
        plan: snap.plan.clone().unwrap_or_default(),
        account: snap.account.clone().unwrap_or_default(),
        status: "ok".to_string(),
        source: match snap.source {
            Source::Local => "local".to_string(),
            Source::Online => "online".to_string(),
        },
        as_of: snap.as_of,
        balance,
        balance_word,
        spend,
        tokens_today,
        days,
        note,
        warn_short,
        trouble_title: String::new(),
        trouble_line: String::new(),
        error: String::new(),
        action_label,
        action_does,
        action_url,
        windows,
    }
}

struct TroubleWords {
    title: String,
    line: String,
    short: String,
    act_label: String,
    act_does: String,
    act_url: String,
}

fn trouble_words(id: ProviderId, t: &Trouble) -> TroubleWords {
    let name = id.name();
    let key = studio_usage::provider(id).takes_key().is_some();
    let make = |title: String, line: String, short: String, lbl: &str, does: &str, url: &str| {
        TroubleWords {
            title,
            line,
            short,
            act_label: lbl.to_string(),
            act_does: does.to_string(),
            act_url: url.to_string(),
        }
    };
    match t {
        Trouble::NotFound => make(
            "Not on this computer".into(),
            format!("Sign in to {name} here and its plan shows up"),
            "Not on this computer".into(),
            "",
            "",
            "",
        ),
        Trouble::SignedOut => make(
            "Not signed in".into(),
            format!("Sign in to {name} on this computer"),
            format!("Signed out of {name}"),
            "",
            "",
            "",
        ),
        Trouble::Expired => make(
            "Sign-in expired".into(),
            format!("Open {name} once to refresh"),
            format!("Open {name} once to refresh"),
            "",
            "",
            "",
        ),
        Trouble::NeedsKey => make(
            "Needs a key".into(),
            format!("Add your {name} key to see your plan"),
            "Needs a key".into(),
            "Add key",
            "key",
            "",
        ),
        Trouble::Refused if key => make(
            "Key not accepted".into(),
            format!("{name} refused the key. Check it, or make a new one"),
            "Key not accepted".into(),
            "Change key",
            "key",
            "",
        ),
        Trouble::Refused => make(
            "Sign-in not accepted".into(),
            format!("Sign in to {name} again on this computer"),
            format!("Sign in to {name} again"),
            "",
            "",
            "",
        ),
        Trouble::Disabled => {
            let page = usage_page(id);
            make(
                "Account switched off".into(),
                format!("{name} switched this account off"),
                "Account switched off".into(),
                &format!("Open {}", host(page)),
                "url",
                page,
            )
        }
        Trouble::Busy { retry_after_s } => {
            let when = soon(*retry_after_s);
            make(
                "Asked too often".into(),
                format!("Trying again {when}"),
                format!("Asked too often, trying again {when}"),
                "",
                "",
                "",
            )
        }
        Trouble::Offline => make(
            format!("Can't reach {name}"),
            "The numbers come back once you're online".into(),
            "Offline".into(),
            "Try again",
            "refresh",
            "",
        ),
        Trouble::Unreadable(_) => make(
            "Couldn't read the numbers".into(),
            format!("{name} answered in a way this version doesn't know"),
            "Couldn't read the latest numbers".into(),
            "Try again",
            "refresh",
            "",
        ),
        Trouble::Denied => make(
            "Keychain said no".into(),
            "Check desktop keyring permission".into(),
            "Keychain said no".into(),
            "Try again",
            "refresh",
            "",
        ),
        Trouble::NeedsOnline => make(
            "Checking…".into(),
            String::new(),
            "Checking…".into(),
            "",
            "",
            "",
        ),
    }
}

fn service_status(id: ProviderId, rd: Option<&ProviderReading>, kept: bool) -> (String, bool) {
    match rd {
        Some(r) => {
            let snap = visible_snapshot(r);
            let trouble = r.trouble.as_ref().filter(|t| **t != Trouble::NeedsOnline);
            match (snap, trouble) {
                (Some(s), None) => {
                    let parts: Vec<&str> = [s.plan.as_deref(), s.account.as_deref()]
                        .into_iter()
                        .flatten()
                        .filter(|p| !p.trim().is_empty())
                        .collect();
                    (
                        if parts.is_empty() {
                            "Found".into()
                        } else {
                            parts.join(" · ")
                        },
                        false,
                    )
                }
                (_, Some(Trouble::NeedsKey)) if !kept => ("No key yet".into(), false),
                (_, Some(Trouble::NotFound)) => ("Not on this computer".into(), false),
                (_, Some(t)) => (trouble_words(id, t).short, true),
                (None, None) => ("Checking…".into(), false),
            }
        }
        None if kept => ("Key added".into(), false),
        None if studio_usage::provider(id).takes_key().is_some() => ("No key yet".into(), false),
        None => ("Not checked yet".into(), false),
    }
}

fn usage_page(id: ProviderId) -> &'static str {
    match id {
        ProviderId::Codex => "https://chatgpt.com/codex/cloud/settings/analytics#usage",
        ProviderId::Claude => "https://claude.ai/settings/usage",
        ProviderId::OpenCode => "https://opencode.ai/auth",
        ProviderId::Gemini => "https://gemini.google.com",
        ProviderId::Antigravity => "https://antigravity.google",
        ProviderId::Cursor => "https://cursor.com/dashboard?tab=usage",
        ProviderId::Copilot => "https://github.com/settings/copilot",
        ProviderId::Kimi => "https://www.kimi.com/code/console",
        ProviderId::Zai => "https://z.ai/manage-apikey/coding-plan/personal/my-plan",
        ProviderId::MiniMax => {
            "https://platform.minimax.io/user-center/payment/coding-plan?cycle_type=3"
        }
        ProviderId::OpenRouter => "https://openrouter.ai/activity",
        ProviderId::Oyenza => "https://inference.oyenza.com",
    }
}

fn host(url: &str) -> &str {
    let h = url.split_once("://").map_or(url, |(_, h)| h);
    let h = h.split(['/', '?', '#']).next().unwrap_or(h);
    h.strip_prefix("www.").unwrap_or(h)
}

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn fmt_tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{}K", (n + 500) / 1000),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

fn money_words(m: &Money) -> (String, String) {
    let iso = m.currency.len() == 3 && m.currency.bytes().all(|b| b.is_ascii_uppercase());
    let word = if m.micros < 0 { "balance" } else { "left" };
    if iso {
        return (m.fmt(), word.into());
    }
    let v = m.micros as f64 / 1e6;
    let n = if v.abs() >= 100.0 {
        group(v.abs().round() as u64)
    } else {
        format!("{:.2}", v.abs())
    };
    (
        format!("{}{n}", if v < 0.0 { "-" } else { "" }),
        format!("{} {word}", m.currency.trim().to_lowercase()),
    )
}

fn resets_words(now: i64, use_24h: bool, at: i64) -> String {
    let now_local = clock::local_from_unix(now);
    let local = clock::local_from_unix((at + 30).div_euclid(60) * 60);
    let days = days_from_civil(local.year, local.month, local.day)
        - days_from_civil(now_local.year, now_local.month, now_local.day);
    let clock_str = fmt_clock(&local, use_24h);
    match days {
        d if d <= 0 => format!("resets {clock_str}"),
        1..=6 => {
            let wd = WEEKDAY_SHORT[local.weekday() as usize % 7];
            format!("resets {wd} {clock_str}")
        }
        _ => format!("resets {}", fmt_date_short(&local)),
    }
}

fn in_words(secs: i64) -> String {
    let m = (secs.max(0) + 59) / 60;
    match m {
        0 | 1 => "in a minute".into(),
        2..=59 => format!("in {m} min"),
        60..=1439 => match (m / 60, m % 60) {
            (h, 0) => format!("in {h} h"),
            (h, mm) => format!("in {h} h {mm} min"),
        },
        _ => match (m + 720) / 1440 {
            1 => "in 1 day".into(),
            d => format!("in {d} days"),
        },
    }
}

fn ago(secs: i64) -> String {
    let m = secs.max(0) / 60;
    match m {
        0 => "just now".into(),
        1..=59 => format!("{m} min ago"),
        60..=1439 => format!("{} h ago", m / 60),
        1440..=2879 => "yesterday".into(),
        _ => format!("{} days ago", m / 1440),
    }
}

fn soon(retry_after_s: Option<u64>) -> String {
    match retry_after_s {
        Some(s) if s <= 90 => "in a minute".into(),
        Some(s) if s < 3600 => format!("in {} min", s.div_ceil(60)),
        Some(_) => "later".into(),
        None => "in a few minutes".into(),
    }
}

fn read_want(want: &Want) -> Got {
    match want {
        Want::File { path, max } => pace::read_file(path, *max),
        Want::Newest {
            dir,
            suffix,
            depth,
            count,
            tail,
        } => pace::read_newest(dir, suffix, *depth, *count, *tail),
        Want::Range { path, offset, len } => pace::read_range(path, *offset, *len),
        Want::Secret(name) => {
            let p = paths::config_dir().join("usage-keys").join(name);
            fs::read_to_string(p)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .map(Got::Text)
                .unwrap_or(Got::Missing)
        }
        Want::Keychain { .. } | Want::Unseal { .. } => Got::Missing,
    }
}

fn key_path_for(name: &str) -> Result<PathBuf, String> {
    if !pace::safe_name(name) {
        return Err("Invalid key name.".to_string());
    }
    Ok(paths::config_dir().join("usage-keys").join(name))
}

pub fn has_saved_key(name: &str) -> bool {
    let Ok(p) = key_path_for(name) else {
        return false;
    };
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn exec_curl(req: &Request) -> Result<Reply, NetFail> {
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--max-time", "12", "-w", "\n%{http_code}"]);
    if req.method == Method::Post {
        cmd.args(["-X", "POST"]);
    }
    for (k, v) in &req.headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    if let Some(json) = &req.json {
        cmd.arg("--data-binary").arg(json);
    }
    cmd.arg(&req.url);
    let out = cmd.output().map_err(|e| NetFail::Other(e.to_string()))?;
    if !out.status.success() {
        return Err(NetFail::Network(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code_str) = text.rsplit_once('\n').unwrap_or((&text, "0"));
    let status = code_str.trim().parse::<u16>().unwrap_or(0);
    Ok(Reply {
        status,
        body: body.to_string(),
        retry_after_s: None,
    })
}

/// Save a user-supplied API key into `~/.config/cutie/usage-keys/<name>` (0600).
pub fn save_key(name: &str, key: &str) -> Result<(), String> {
    let p = key_path_for(name)?;
    let trimmed = key.trim();
    if trimmed.is_empty() {
        let _ = fs::remove_file(&p);
        return Ok(());
    }
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("create key dir: {e}"))?;
    }
    fs::write(&p, trimmed).map_err(|e| format!("save key: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_usage::{Window, WindowKind};

    #[test]
    fn added_provider_shows_needs_key_action_and_hidden_suppresses_card() {
        let mut readings = BTreeMap::new();
        readings.insert(
            ProviderId::OpenRouter,
            ProviderReading {
                snapshot: None,
                trouble: Some(Trouble::NeedsKey),
                checked_at: 1_700_000_000,
            },
        );
        let mut s = Snapshot::new(ProviderId::Codex, 1_700_000_000, Source::Online);
        s.plan = Some("Plus".into());
        s.windows
            .push(Window::new(WindowKind::Session, "5-hour", 0.62));
        readings.insert(
            ProviderId::Codex,
            ProviderReading {
                snapshot: Some(s),
                trouble: None,
                checked_at: 1_700_000_000,
            },
        );

        let mut cfg = UsageSettings::default();
        cfg.added.push("openrouter".into());
        cfg.hidden.push("codex".into());

        let v = build_views(&readings, &cfg, true, 1_700_000_010);
        assert_eq!(v.cards.len(), 1);
        assert_eq!(v.cards[0].id, "openrouter");
        assert_eq!(v.cards[0].action_does, "key");
        assert_eq!(v.cards[0].icon, "openrouter");
        assert_eq!(v.services.len(), 11);
        assert!(!v.services.iter().find(|r| r.id == "codex").unwrap().shown);
    }

    #[test]
    fn formatting_helpers_match_windows_words() {
        assert_eq!(in_words(2 * 3600 + 10 * 60), "in 2 h 10 min");
        assert_eq!(ago(2 * 3600 + 10), "2 h ago");
        assert_eq!(fmt_tokens(1_234_567), "1.2M");
        assert_eq!(
            money_words(&Money::usd(18.4)),
            ("$18.40".into(), "left".into())
        );
        assert_eq!(
            money_words(&Money {
                micros: 1_250_000_000,
                currency: "credits".into()
            }),
            ("1,250".into(), "credits left".into())
        );
    }
}
