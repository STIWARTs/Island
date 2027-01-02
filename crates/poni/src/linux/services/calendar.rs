//! Local `.ics` calendar sync and Google OAuth 2.0 (Calendar v3 + Gmail Primary).
//!
//! Reuses `poni_core::ics` and `poni_core::google` with system `curl` so zero
//! extra HTTP/TLS crates are compiled into the Linux backend. Runs strictly on
//! demand (when the user connects, clicks Sync, or switches to Today once stale).

use poni_core::google::{self, MailItem};
use poni_core::ics::{self, IcsEvent};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const CAL_BASE_URL: &str = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
const GMAIL_PROFILE_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me/profile";
const GMAIL_LIST_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me/messages";

/// Fetch and parse an `.ics` calendar URL using `curl`.
pub fn fetch_ics(url: &str) -> Result<Vec<IcsEvent>, String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Calendar URL must start with https:// or http://".to_string());
    }
    let body = curl_get(trimmed, None)?;
    let events = ics::parse(&body);
    Ok(events)
}

/// Result of completing Google OAuth 2.0 loopback sign-in.
#[derive(Debug, Clone)]
pub struct GoogleAuthDone {
    pub refresh_token: String,
    pub email: String,
    pub events: Vec<IcsEvent>,
    pub mail: Vec<MailItem>,
    pub unread: u32,
}

/// Result of syncing Google Calendar + Gmail Primary inbox.
#[derive(Debug, Clone)]
pub struct GoogleSyncData {
    pub email: String,
    pub events: Vec<IcsEvent>,
    pub mail: Vec<MailItem>,
    pub unread: u32,
}

/// Run the desktop loopback OAuth 2.0 PKCE flow using `xdg-open` and `curl`.
pub fn google_sign_in(client_id: &str, client_secret: &str) -> Result<GoogleAuthDone, String> {
    let cid = client_id.trim();
    let secret = client_secret.trim();
    if cid.is_empty() || secret.is_empty() {
        return Err("Enter both Google Client ID and Client Secret first.".to_string());
    }

    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Could not bind local OAuth callback port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Could not read callback port: {e}"))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let verifier = random_b64url(32)?;
    let challenge = google::pkce_challenge(&verifier);
    let state = random_b64url(16)?;
    let url = google::auth_url(cid, &redirect_uri, &challenge, &state);

    let _ = Command::new("xdg-open").arg(&url).spawn();

    // Wait up to 3 minutes for the browser redirect.
    listener
        .set_nonblocking(false)
        .map_err(|e| format!("listener config: {e}"))?;
    let (mut stream, _) = listener
        .accept()
        .map_err(|e| format!("OAuth callback failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));

    let mut req_line = String::new();
    {
        let mut reader = BufReader::new(&stream);
        reader
            .read_line(&mut req_line)
            .map_err(|e| format!("Failed reading OAuth callback: {e}"))?;
    }

    let code_res = google::parse_callback_query(&req_line, &state);
    let html = match &code_res {
        Ok(_) => "<html><body style='font-family:sans-serif;text-align:center;padding:48px'><h2>Connected to Cutie</h2><p>You can close this tab and return to the island.</p></body></html>",
        Err(e) => {
            let _ = write_http(&mut stream, &format!("<html><body><h2>Sign-in failed</h2><p>{e}</p></body></html>"));
            return Err(e.clone());
        }
    };
    let _ = write_http(&mut stream, html);
    let code = code_res?;

    let token_body = google::token_exchange_body(cid, secret, &code, &redirect_uri, &verifier);
    let token_json = curl_post_form(TOKEN_URL, &token_body)?;
    let tokens = google::parse_token_response(&token_json)?;
    let refresh_token = tokens
        .refresh_token
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "Google did not return a refresh token. Re-consent with offline access.".to_string()
        })?;

    let synced = fetch_google_with_token(&tokens.access_token)?;
    Ok(GoogleAuthDone {
        refresh_token,
        email: synced.email,
        events: synced.events,
        mail: synced.mail,
        unread: synced.unread,
    })
}

/// Refresh the access token and fetch Google Calendar events + Gmail Primary inbox.
pub fn google_sync(
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Result<GoogleSyncData, String> {
    let cid = client_id.trim();
    let secret = client_secret.trim();
    let rt = refresh_token.trim();
    if cid.is_empty() || secret.is_empty() || rt.is_empty() {
        return Err("Google account is not configured.".to_string());
    }
    let body = google::token_refresh_body(cid, secret, rt);
    let token_json = curl_post_form(TOKEN_URL, &body)?;
    let tokens = google::parse_token_response(&token_json)?;
    fetch_google_with_token(&tokens.access_token)
}

fn fetch_google_with_token(access_token: &str) -> Result<GoogleSyncData, String> {
    let email = curl_get(GMAIL_PROFILE_URL, Some(access_token))
        .ok()
        .and_then(|b| google::parse_gmail_profile_email(&b))
        .unwrap_or_default();

    let cal_url = format!("{CAL_BASE_URL}?singleEvents=true&orderBy=startTime&maxResults=250");
    let events = curl_get(&cal_url, Some(access_token))
        .map(|b| google::parse_calendar_events(&b))
        .unwrap_or_default();

    let unread = curl_get(
        &format!("{GMAIL_LIST_URL}?labelIds=INBOX&q=category%3Aprimary%20is%3Aunread&maxResults=1"),
        Some(access_token),
    )
    .ok()
    .map(|b| google::parse_gmail_unread(&b))
    .unwrap_or(0);

    let ids = curl_get(
        &format!("{GMAIL_LIST_URL}?labelIds=INBOX&q=category%3Aprimary&maxResults=12"),
        Some(access_token),
    )
    .ok()
    .map(|b| google::parse_gmail_list_ids(&b))
    .unwrap_or_default();

    let mut mail = Vec::new();
    for id in ids {
        let msg_url = format!("{GMAIL_LIST_URL}/{id}?format=metadata&metadataHeaders=From&metadataHeaders=Subject&metadataHeaders=Date");
        if let Ok(body) = curl_get(&msg_url, Some(access_token)) {
            if let Some(item) = google::parse_gmail_message(&body) {
                mail.push(item);
            }
        }
    }

    Ok(GoogleSyncData {
        email,
        events,
        mail,
        unread,
    })
}

fn write_http(stream: &mut std::net::TcpStream, html: &str) -> std::io::Result<()> {
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}

fn random_b64url(len: usize) -> Result<String, String> {
    use std::io::Read;
    let mut buf = vec![0u8; len];
    let mut f = std::fs::File::open("/dev/urandom").map_err(|e| format!("urandom: {e}"))?;
    f.read_exact(&mut buf)
        .map_err(|e| format!("urandom read: {e}"))?;
    Ok(google::base64url_encode(&buf))
}

fn curl_get(url: &str, bearer: Option<&str>) -> Result<String, String> {
    let mut cmd = Command::new("curl");
    cmd.args(["-fsSL", "--max-time", "15", "--retry", "1"]);
    if let Some(tok) = bearer {
        cmd.arg("-H").arg(format!("Authorization: Bearer {tok}"));
    }
    cmd.arg(url);
    let out = cmd
        .output()
        .map_err(|e| format!("curl unavailable (install curl): {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Request failed: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn curl_post_form(url: &str, body: &str) -> Result<String, String> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "15",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/x-www-form-urlencoded",
            "--data-binary",
            body,
            url,
        ])
        .output()
        .map_err(|e| format!("curl unavailable: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Token request failed: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
