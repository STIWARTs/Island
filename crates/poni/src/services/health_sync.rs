//! Tiny local HTTP endpoint for syncing today's step count from a phone
//! (iOS Shortcuts / Apple Health, or Android Tasker / MacroDroid / Health Connect)
//! over local Wi-Fi—no Oyenza account or cloud server required.
//!
//! Only runs while the user turns on "Connect phone" on the Health tab.

use crate::events::{AppEvent, EventSink};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 47471;

pub struct HealthSyncServer {
    stop: Arc<AtomicBool>,
    pub url: String,
    _thread: Option<JoinHandle<()>>,
}

impl HealthSyncServer {
    pub fn start(sink: EventSink) -> Result<Self, String> {
        let listener = TcpListener::bind(("0.0.0.0", DEFAULT_PORT))
            .map_err(|e| format!("Could not listen on port {DEFAULT_PORT}: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let ip = local_ip().unwrap_or_else(|| "127.0.0.1".into());
        let url = format!("http://{ip}:{DEFAULT_PORT}/steps?count=STEPS");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let thread = std::thread::Builder::new()
            .name("poni-health-sync".into())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            handle(&mut stream, &sink);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(120));
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stop,
            url,
            _thread: Some(thread),
        })
    }
}

impl Drop for HealthSyncServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn local_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

fn handle(stream: &mut TcpStream, sink: &EventSink) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buf = [0u8; 4096];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let req = String::from_utf8_lossy(&buf[..n]);
    let first = req.lines().next().unwrap_or_default();
    let target = first.split_whitespace().nth(1).unwrap_or_default();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");

    if path != "/steps" {
        let _ = write_resp(
            stream,
            404,
            r#"{"ok":false,"error":"use /steps?count=1234"}"#,
        );
        return;
    }

    let steps = parse_query_u32(query, "count")
        .or_else(|| parse_query_u32(query, "steps"))
        .or_else(|| parse_body_steps(body));
    let goal = parse_query_u32(query, "goal").or_else(|| parse_body_u32(body, "goal"));

    let Some(steps) = steps else {
        let _ = write_resp(
            stream,
            400,
            r#"{"ok":false,"error":"missing count or steps"}"#,
        );
        return;
    };

    sink.send(AppEvent::StepsUpdate { steps, goal });
    let _ = write_resp(stream, 200, &format!(r#"{{"ok":true,"steps":{steps}}}"#));
}

fn write_resp(stream: &mut TcpStream, status: u16, json: &str) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
        json.len()
    );
    stream.write_all(resp.as_bytes())
}

fn parse_query_u32(query: &str, key: &str) -> Option<u32> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        if k == key {
            v.trim().parse().ok()
        } else {
            None
        }
    })
}

fn parse_body_steps(body: &str) -> Option<u32> {
    let trimmed = body.trim();
    if let Ok(n) = trimmed.parse::<u32>() {
        return Some(n);
    }
    parse_body_u32(trimmed, "steps").or_else(|| parse_body_u32(trimmed, "count"))
}

fn parse_body_u32(body: &str, key: &str) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    v.get(key)?.as_u64().map(|n| n.min(u32::MAX as u64) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_query_and_body_steps() {
        assert_eq!(
            parse_query_u32("count=5420&goal=10000", "count"),
            Some(5420)
        );
        assert_eq!(
            parse_query_u32("count=5420&goal=10000", "goal"),
            Some(10000)
        );
        assert_eq!(parse_body_steps("4200"), Some(4200));
        assert_eq!(parse_body_steps(r#"{"steps":7100}"#), Some(7100));
        assert_eq!(parse_body_steps(r#"{"count":3300}"#), Some(3300));
    }
}
