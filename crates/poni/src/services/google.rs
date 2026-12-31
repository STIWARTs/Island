//! Google OAuth 2.0 loopback sign-in (PKCE) and Calendar + Gmail sync.
//!
//! Runs strictly on one-shot background threads when the user clicks Sign in
//! or Sync, or when Today opens with stale data. Nothing runs at rest.

use crate::events::{AppEvent, EventSink};
use crate::services::http::{Client, MtaGuard, DEFAULT_TIMEOUT};
use poni_core::google::{self, MailItem};
use poni_core::ics::IcsEvent;
use poni_core::urlenc::with_query;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use windows::Win32::Security::Cryptography::{
    BCryptGenRandom, BCRYPT_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};

const USER_AGENT: &str = "Cutie/1.0";
const AUTH_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_MAIL: usize = 10;

#[derive(Clone, Debug)]
pub struct AuthDone {
    pub refresh_token: String,
    pub email: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SyncData {
    pub events: Vec<IcsEvent>,
    pub mail: Vec<MailItem>,
    pub unread: u32,
    pub email: Option<String>,
}

/// Generate `n` cryptographically random bytes encoded as base64url (no padding).
fn random_token(n: usize) -> Result<String, String> {
    let mut buf = vec![0u8; n];
    let status = unsafe {
        BCryptGenRandom(
            BCRYPT_ALG_HANDLE::default(),
            &mut buf,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status.is_err() {
        return Err("Could not generate random OAuth verifier.".into());
    }
    Ok(google::base64url_encode(&buf))
}

/// Start the loopback OAuth 2.0 + PKCE flow, open the default browser to
/// Google's consent screen, and report `AppEvent::GoogleAuth` when done.
pub fn sign_in(client_id: String, client_secret: String, sink: EventSink) {
    let _ = std::thread::Builder::new()
        .name("poni-google-auth".into())
        .spawn(move || {
            let _com = MtaGuard::new();
            let res = run_sign_in(&client_id, &client_secret);
            sink.send(AppEvent::GoogleAuth(res));
        });
}

fn run_sign_in(client_id: &str, client_secret: &str) -> Result<AuthDone, String> {
    if client_id.trim().is_empty() {
        return Err("Paste your Google Cloud Client ID first.".into());
    }
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Could not start loopback server: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let redirect_uri = format!("http://127.0.0.1:{port}");

    let verifier = random_token(32)?;
    let challenge = google::pkce_challenge(&verifier);
    let state = random_token(16)?;
    let url = google::auth_url(client_id, &redirect_uri, &challenge, &state);
    crate::shell::open(&url);

    let deadline = Instant::now() + AUTH_TIMEOUT;
    let code = loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first = req.lines().next().unwrap_or_default();
                let target = first.split_whitespace().nth(1).unwrap_or_default();
                if target.starts_with("/favicon.ico") {
                    let _ =
                        stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                    continue;
                }
                let parsed = google::parse_callback_query(first, &state);
                let html = match &parsed {
                    Ok(_) => "<!doctype html><meta charset=utf-8><body style='font-family:system-ui;background:#111;color:#fff;padding:40px;text-align:center'><h2>Signed in to Cutie!</h2><p>Google Calendar and Gmail are connected. You can close this tab.</p></body>",
                    Err(_) => "<!doctype html><meta charset=utf-8><body style='font-family:system-ui;background:#111;color:#fff;padding:40px;text-align:center'><h2>Sign-in did not complete</h2><p>You can close this tab and try again in Cutie.</p></body>",
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                break parsed?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("Timed out waiting for Google sign-in in browser.".into());
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => return Err(format!("Loopback listener failed: {e}")),
        }
    };

    let client = Client::uncached(USER_AGENT).map_err(|e| e.to_string())?;
    let body =
        google::token_exchange_body(client_id, client_secret, &code, &redirect_uri, &verifier);
    let resp = client
        .post_bytes(
            google::TOKEN_URL,
            &[],
            body.as_bytes(),
            "application/x-www-form-urlencoded",
            DEFAULT_TIMEOUT,
        )
        .map_err(|e| e.to_string())?;
    let tokens = google::parse_token_response(&resp.body)?;
    let refresh_token = tokens
        .refresh_token
        .ok_or_else(|| "Google did not return a refresh token. Remove Cutie in your Google Account permissions and try again.".to_string())?;
    let auth = format!("Bearer {}", tokens.access_token);
    let email = client
        .get_with_headers(
            google::GMAIL_PROFILE_URL,
            &[("Authorization", &auth)],
            DEFAULT_TIMEOUT,
        )
        .ok()
        .filter(|r| r.status == 200)
        .and_then(|r| google::parse_gmail_profile_email(&r.body));
    Ok(AuthDone {
        refresh_token,
        email,
    })
}

/// Refresh the access token and fetch Calendar events + recent Gmail inbox messages.
pub fn sync(
    client_id: String,
    client_secret: String,
    refresh_token: String,
    time_min: String,
    time_max: String,
    sink: EventSink,
) {
    let _ = std::thread::Builder::new()
        .name("poni-google-sync".into())
        .spawn(move || {
            let _com = MtaGuard::new();
            let res = run_sync(
                &client_id,
                &client_secret,
                &refresh_token,
                &time_min,
                &time_max,
            );
            sink.send(AppEvent::GoogleSync(res));
        });
}

fn run_sync(
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
    time_min: &str,
    time_max: &str,
) -> Result<SyncData, String> {
    let client = Client::uncached(USER_AGENT).map_err(|e| e.to_string())?;
    let body = google::token_refresh_body(client_id, client_secret, refresh_token);
    let tok_resp = client
        .post_bytes(
            google::TOKEN_URL,
            &[],
            body.as_bytes(),
            "application/x-www-form-urlencoded",
            DEFAULT_TIMEOUT,
        )
        .map_err(|e| e.to_string())?;
    let tokens = google::parse_token_response(&tok_resp.body)?;
    let auth = format!("Bearer {}", tokens.access_token);
    let headers = [("Authorization", auth.as_str())];

    let cal_url = with_query(
        google::CALENDAR_EVENTS_URL,
        &[
            ("singleEvents", "true"),
            ("orderBy", "startTime"),
            ("maxResults", "250"),
            ("timeMin", time_min),
            ("timeMax", time_max),
        ],
    );
    let cal_resp = client
        .get_with_headers(&cal_url, &headers, DEFAULT_TIMEOUT)
        .map_err(|e| e.to_string())?;
    if cal_resp.status != 200 {
        return Err(format!("Calendar API HTTP {}", cal_resp.status));
    }
    let events = google::parse_calendar_events(&cal_resp.body);

    let unread_url = with_query(
        google::GMAIL_MESSAGES_URL,
        &[
            ("q", "in:inbox category:primary is:unread"),
            ("maxResults", "100"),
        ],
    );
    let unread = client
        .get_with_headers(&unread_url, &headers, DEFAULT_TIMEOUT)
        .ok()
        .filter(|r| r.status == 200)
        .map(|r| google::parse_gmail_unread(&r.body))
        .unwrap_or(0);

    let list_url = with_query(
        google::GMAIL_MESSAGES_URL,
        &[
            ("q", "in:inbox category:primary"),
            ("maxResults", &MAX_MAIL.to_string()),
        ],
    );
    let mut mail = Vec::new();
    if let Ok(list_resp) = client.get_with_headers(&list_url, &headers, DEFAULT_TIMEOUT) {
        if list_resp.status == 200 {
            for id in google::parse_gmail_list_ids(&list_resp.body)
                .into_iter()
                .take(MAX_MAIL)
            {
                let msg_url = format!(
                    "{}/{id}?format=metadata&metadataHeaders=From&metadataHeaders=Subject",
                    google::GMAIL_MESSAGES_URL
                );
                if let Ok(mr) = client.get_with_headers(&msg_url, &headers, DEFAULT_TIMEOUT) {
                    if mr.status == 200 {
                        if let Some(item) = google::parse_gmail_message(&mr.body) {
                            mail.push(item);
                        }
                    }
                }
            }
        }
    }

    let email = client
        .get_with_headers(google::GMAIL_PROFILE_URL, &headers, DEFAULT_TIMEOUT)
        .ok()
        .filter(|r| r.status == 200)
        .and_then(|r| google::parse_gmail_profile_email(&r.body));

    Ok(SyncData {
        events,
        mail,
        unread,
        email,
    })
}
