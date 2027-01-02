//! Local Wi-Fi Health step sync server (`http://<LAN-IP>:47471/steps?count=STEPS`).
//!
//! Runs strictly on demand when the user enables the Health add-on, stops
//! immediately on disable or shutdown, and uses only `std::net`.

use crate::linux::services::phonedrop::lan_ipv4;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

pub const HEALTH_PORT: u16 = 47471;

/// Handle that cleanly stops the HTTP listener when dropped.
pub struct ActiveHealthServer {
    stop: Arc<AtomicBool>,
}

impl Drop for ActiveHealthServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Format the local URL shown on the Health page for phone shortcuts.
pub fn local_url() -> String {
    let ip = lan_ipv4()
        .map(|i| i.to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    format!("http://{ip}:{HEALTH_PORT}/steps?count=STEPS")
}

/// Start listening on `0.0.0.0:47471` for step count updates.
pub fn start(steps_tx: mpsc::Sender<u32>) -> Result<(ActiveHealthServer, String), String> {
    let listener = TcpListener::bind(("0.0.0.0", HEALTH_PORT))
        .map_err(|e| format!("Could not bind Health sync port {HEALTH_PORT}: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Health server config: {e}"))?;

    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = stop.clone();
    let url = local_url();

    std::thread::Builder::new()
        .name("cutie-health-sync".into())
        .spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                        let mut line = String::new();
                        {
                            let mut reader = BufReader::new(&stream);
                            let _ = reader.read_line(&mut line);
                        }
                        let (status, body) = if let Some(steps) = parse_steps_request(&line) {
                            let _ = steps_tx.blocking_send(steps);
                            ("200 OK", format!("{{\"ok\":true,\"steps\":{steps}}}\n"))
                        } else {
                            ("400 Bad Request", "{\"ok\":false,\"error\":\"use /steps?count=1234\"}\n".to_string())
                        };
                        let resp = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(120));
                    }
                    Err(_) => break,
                }
            }
        })
        .map_err(|e| format!("Spawn Health server: {e}"))?;

    Ok((ActiveHealthServer { stop }, url))
}

/// Extract `count` (or `steps`) query parameter from `GET /steps?count=4200 HTTP/1.1`.
pub fn parse_steps_request(req_line: &str) -> Option<u32> {
    let target = req_line.split_whitespace().nth(1)?;
    let (path, query) = target.split_once('?')?;
    if path != "/steps" {
        return None;
    }
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=')?;
        if matches!(k, "count" | "steps") {
            return v.parse::<u32>().ok().map(|n| n.min(200_000));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steps_query_safely() {
        assert_eq!(
            parse_steps_request("GET /steps?count=6420 HTTP/1.1\r\n"),
            Some(6420)
        );
        assert_eq!(
            parse_steps_request("POST /steps?steps=9100 HTTP/1.1"),
            Some(9100)
        );
        assert_eq!(parse_steps_request("GET /other?count=100 HTTP/1.1"), None);
        assert_eq!(parse_steps_request("GET /steps?count=abc HTTP/1.1"), None);
        assert_eq!(
            parse_steps_request("GET /steps?count=9999999 HTTP/1.1"),
            Some(200_000)
        );
    }
}
