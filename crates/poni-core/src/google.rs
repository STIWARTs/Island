//! Google OAuth 2.0 (Desktop loopback + PKCE), Calendar API v3, and Gmail API v1
//! URL builders and parsers. Pure Rust so every piece is unit-tested on any OS;
//! the Windows HTTP and loopback listener live in `services::google`.

use crate::ics::IcsEvent;
use crate::urlenc::{encode, with_query};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const CALENDAR_EVENTS_URL: &str =
    "https://www.googleapis.com/calendar/v3/calendars/primary/events";
pub const GMAIL_MESSAGES_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me/messages";
pub const GMAIL_PROFILE_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me/profile";
pub const SCOPES: &str = "https://www.googleapis.com/auth/calendar.readonly https://www.googleapis.com/auth/gmail.readonly";

/// Tokens returned by Google's OAuth token endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenReply {
    pub access_token: String,
    pub refresh_token: Option<String>,
}

/// One inbox message shown in the Today tab's Gmail view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailItem {
    pub id: String,
    pub from: String,
    pub subject: String,
    pub snippet: String,
    pub unread: bool,
}

/// Base64url encode without padding (RFC 4648 §5).
pub fn base64url_encode(input: &[u8]) -> String {
    const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | input[i + 2] as u32;
        out.push(ALPHA[((n >> 18) & 0x3f) as usize] as char);
        out.push(ALPHA[((n >> 12) & 0x3f) as usize] as char);
        out.push(ALPHA[((n >> 6) & 0x3f) as usize] as char);
        out.push(ALPHA[(n & 0x3f) as usize] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(ALPHA[((n >> 18) & 0x3f) as usize] as char);
        out.push(ALPHA[((n >> 12) & 0x3f) as usize] as char);
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(ALPHA[((n >> 18) & 0x3f) as usize] as char);
        out.push(ALPHA[((n >> 12) & 0x3f) as usize] as char);
        out.push(ALPHA[((n >> 6) & 0x3f) as usize] as char);
    }
    out
}

/// Compute the PKCE `S256` code challenge for `verifier`.
pub fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64url_encode(&digest)
}

/// Build the Google OAuth consent URL requesting Calendar and Gmail read-only access.
pub fn auth_url(client_id: &str, redirect_uri: &str, code_challenge: &str, state: &str) -> String {
    with_query(
        AUTH_URL,
        &[
            ("client_id", client_id.trim()),
            ("redirect_uri", redirect_uri),
            ("response_type", "code"),
            ("scope", SCOPES),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("code_challenge", code_challenge),
            ("code_challenge_method", "S256"),
            ("state", state),
        ],
    )
}

/// Form body to exchange an authorization code for tokens.
pub fn token_exchange_body(
    client_id: &str,
    client_secret: &str,
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
) -> String {
    let mut parts = vec![
        format!("grant_type=authorization_code"),
        format!("client_id={}", encode(client_id.trim())),
        format!("code={}", encode(code)),
        format!("redirect_uri={}", encode(redirect_uri)),
        format!("code_verifier={}", encode(code_verifier)),
    ];
    if !client_secret.trim().is_empty() {
        parts.push(format!("client_secret={}", encode(client_secret.trim())));
    }
    parts.join("&")
}

/// Form body to refresh an expired access token.
pub fn token_refresh_body(client_id: &str, client_secret: &str, refresh_token: &str) -> String {
    let mut parts = vec![
        format!("grant_type=refresh_token"),
        format!("client_id={}", encode(client_id.trim())),
        format!("refresh_token={}", encode(refresh_token.trim())),
    ];
    if !client_secret.trim().is_empty() {
        parts.push(format!("client_secret={}", encode(client_secret.trim())));
    }
    parts.join("&")
}

/// Parse the HTTP request line returned to the loopback OAuth callback server.
pub fn parse_callback_query(request_line: &str, expected_state: &str) -> Result<String, String> {
    let target = request_line.split_whitespace().nth(1).unwrap_or_default();
    let (_, query) = target
        .split_once('?')
        .ok_or_else(|| "Missing OAuth query parameters.".to_string())?;
    let mut code = None;
    let mut state = None;
    let mut err = None;
    for kv in query.split('&') {
        let Some((k, v)) = kv.split_once('=') else {
            continue;
        };
        let val = percent_decode(v);
        match k {
            "code" => code = Some(val),
            "state" => state = Some(val),
            "error" => err = Some(val),
            _ => {}
        }
    }
    if let Some(e) = err {
        return Err(format!("Google sign-in declined: {e}"));
    }
    if state.as_deref() != Some(expected_state) {
        return Err("OAuth state mismatch; please try signing in again.".into());
    }
    code.filter(|c| !c.is_empty())
        .ok_or_else(|| "Missing authorization code.".into())
}

/// Parse Google's token endpoint JSON response.
pub fn parse_token_response(body: &str) -> Result<TokenReply, String> {
    let v: Value =
        serde_json::from_str(body).map_err(|e| format!("Invalid token response: {e}"))?;
    if let Some(err) = v.get("error").and_then(|x| x.as_str()) {
        let desc = v
            .get("error_description")
            .and_then(|x| x.as_str())
            .unwrap_or(err);
        return Err(desc.to_string());
    }
    let access_token = v
        .get("access_token")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Token response missing access_token.".to_string())?
        .to_string();
    let refresh_token = v
        .get("refresh_token")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok(TokenReply {
        access_token,
        refresh_token,
    })
}

/// Parse Google Calendar API v3 `events.list` JSON into [`IcsEvent`]s so it
/// plugs straight into the Today tab's month calendar view.
pub fn parse_calendar_events(json: &str) -> Vec<IcsEvent> {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = v.get("items").and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if item.get("status").and_then(|x| x.as_str()) == Some("cancelled") {
            continue;
        }
        let title = item
            .get("summary")
            .and_then(|x| x.as_str())
            .unwrap_or("(No title)")
            .trim();
        let location = item
            .get("location")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let Some(start) = item.get("start") else {
            continue;
        };
        let end = item.get("end");
        if let Some(d) = start.get("date").and_then(|x| x.as_str()) {
            let ed = end
                .and_then(|e| e.get("date"))
                .and_then(|x| x.as_str())
                .unwrap_or(d);
            out.push(IcsEvent {
                title: title.to_string(),
                day: d.to_string(),
                start_min: None,
                end_day: ed.to_string(),
                end_min: None,
                utc: false,
                location,
            });
        } else if let Some(dt) = start.get("dateTime").and_then(|x| x.as_str()) {
            let Some((sday, smin, sutc)) = parse_rfc3339_local(dt) else {
                continue;
            };
            let (eday, emin) = end
                .and_then(|e| e.get("dateTime"))
                .and_then(|x| x.as_str())
                .and_then(parse_rfc3339_local)
                .map_or((sday.clone(), Some((smin + 60).min(1439))), |(d, m, _)| {
                    (d, Some(m))
                });
            out.push(IcsEvent {
                title: title.to_string(),
                day: sday,
                start_min: Some(smin),
                end_day: eday,
                end_min: emin,
                utc: sutc,
                location,
            });
        }
    }
    out.sort_by(|a, b| {
        a.day
            .cmp(&b.day)
            .then_with(|| a.start_min.cmp(&b.start_min))
            .then_with(|| a.title.cmp(&b.title))
    });
    out
}

/// Parse an RFC 3339 timestamp (`YYYY-MM-DDTHH:MM:SS[Z|+HH:MM]`).
/// When the timestamp already includes a local offset (`+HH:MM`/`-HH:MM`),
/// keeps its wall-clock day/time (`utc = false`); when it ends in `Z`, marks
/// `utc = true` so the viewer shifts it to local time.
fn parse_rfc3339_local(s: &str) -> Option<(String, u32, bool)> {
    if s.len() < 16 || s.as_bytes()[10] != b'T' {
        return None;
    }
    let day = s[0..10].to_string();
    let hh: u32 = s[11..13].parse().ok()?;
    let mm: u32 = s[14..16].parse().ok()?;
    let utc = s.ends_with('Z');
    Some((day, hh.min(23) * 60 + mm.min(59), utc))
}

/// Parse Gmail's `/profile` response to extract the signed-in email address.
pub fn parse_gmail_profile_email(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    v.get("emailAddress")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Parse Gmail's `messages.list` JSON into message IDs.
pub fn parse_gmail_list_ids(body: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    v.get("messages")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("id").and_then(|x| x.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Parse Gmail's `resultSizeEstimate` for unread inbox count.
pub fn parse_gmail_unread(body: &str) -> u32 {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("resultSizeEstimate")?.as_u64())
        .unwrap_or(0) as u32
}

/// Parse a Gmail `messages.get?format=metadata` response into a [`MailItem`].
pub fn parse_gmail_message(body: &str) -> Option<MailItem> {
    let v: Value = serde_json::from_str(body).ok()?;
    let id = v.get("id")?.as_str()?.to_string();
    let snippet = unescape_html(v.get("snippet").and_then(|x| x.as_str()).unwrap_or(""));
    let unread = v
        .get("labelIds")
        .and_then(|x| x.as_array())
        .is_some_and(|arr| arr.iter().any(|l| l.as_str() == Some("UNREAD")));
    let mut from = String::new();
    let mut subject = String::new();
    if let Some(headers) = v
        .get("payload")
        .and_then(|p| p.get("headers"))
        .and_then(|h| h.as_array())
    {
        for h in headers {
            let name = h.get("name").and_then(|x| x.as_str()).unwrap_or("");
            let val = h.get("value").and_then(|x| x.as_str()).unwrap_or("");
            if name.eq_ignore_ascii_case("From") {
                from = clean_sender(val);
            } else if name.eq_ignore_ascii_case("Subject") {
                subject = val.trim().to_string();
            }
        }
    }
    if subject.is_empty() {
        subject = "(No subject)".into();
    }
    if from.is_empty() {
        from = "Unknown sender".into();
    }
    Some(MailItem {
        id,
        from,
        subject,
        snippet,
        unread,
    })
}

/// Shorten `"Display Name <email@host>"` to `"Display Name"` (or `"email@host"`).
pub fn clean_sender(from: &str) -> String {
    let s = from.trim();
    if let Some((name, _)) = s.split_once('<') {
        let n = name.trim().trim_matches('"').trim();
        if !n.is_empty() {
            return n.to_string();
        }
    }
    s.trim_matches(['<', '>', '"']).trim().to_string()
}

fn unescape_html(s: &str) -> String {
    s.replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

/// Percent-decode a URL query component (treating `+` as space).
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc7636_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn builds_auth_url_with_calendar_and_gmail_scopes() {
        let u = auth_url("cid.apps", "http://127.0.0.1:5123", "chal", "st123");
        assert!(u.starts_with(AUTH_URL));
        assert!(u.contains("client_id=cid.apps"));
        assert!(u.contains("calendar.readonly"));
        assert!(u.contains("gmail.readonly"));
        assert!(u.contains("code_challenge_method=S256"));
        assert!(u.contains("access_type=offline"));
    }

    #[test]
    fn parses_callback_and_checks_state() {
        assert_eq!(
            parse_callback_query("GET /?state=abc&code=4%2Fxyz HTTP/1.1", "abc").as_deref(),
            Ok("4/xyz")
        );
        assert!(parse_callback_query("GET /?state=wrong&code=123 HTTP/1.1", "abc").is_err());
        assert!(parse_callback_query("GET /?error=access_denied HTTP/1.1", "abc").is_err());
    }

    #[test]
    fn parses_calendar_and_gmail_responses() {
        let cal = r#"{"items":[
            {"summary":"Standup","start":{"dateTime":"2026-12-21T09:30:00+05:30"},"end":{"dateTime":"2026-12-21T10:00:00+05:30"},"location":"Meet"},
            {"summary":"Holiday","start":{"date":"2026-12-25"},"end":{"date":"2026-12-26"}}
        ]}"#;
        let evs = parse_calendar_events(cal);
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].title, "Standup");
        assert_eq!(evs[0].start_min, Some(9 * 60 + 30));
        assert!(!evs[0].utc);
        assert_eq!(evs[1].title, "Holiday");
        assert_eq!(evs[1].start_min, None);

        let msg = r#"{"id":"m1","snippet":"Hey &amp; welcome","labelIds":["INBOX","UNREAD"],"payload":{"headers":[{"name":"From","value":"\"Google Team\" <team@google.com>"},{"name":"Subject","value":"Welcome"}]}}"#;
        let item = parse_gmail_message(msg).unwrap();
        assert_eq!(item.from, "Google Team");
        assert_eq!(item.subject, "Welcome");
        assert_eq!(item.snippet, "Hey & welcome");
        assert!(item.unread);
    }
}
