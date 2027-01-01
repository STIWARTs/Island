//! On-demand LAN Phone Drop server reusing `poni_core::phonedrop`.
//!
//! Starts ONLY when the user explicitly opens Phone Drop on the Shelf page,
//! stops automatically when closed or idle, and requires zero new crates.

use crate::linux::paths;
use poni_core::phonedrop::{fmt_bytes, token, Ask, Config, Event, QrMatrix, Server};
use std::fs::{self, File};
use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use tokio::sync::mpsc;

/// Snapshot of Phone Drop state mirrored over D-Bus.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhoneDropSnapshot {
    pub active: bool,
    pub url: String,
    pub qr_rows: Vec<String>,
    pub status: String,
    pub ask_id: u64,
    pub ask_title: String,
    pub ask_detail: String,
    pub ask_size: String,
}

/// Active server handle (stops the listener automatically on drop).
pub struct ActivePhoneDrop {
    server: Server,
}

impl ActivePhoneDrop {
    pub fn answer(&self, id: u64, accept: bool) {
        self.server.answer(id, accept);
    }

    pub fn set_offer(&self, paths: Vec<PathBuf>) {
        self.server.set_offer(paths);
    }

    pub fn stop(self) {
        self.server.stop();
    }
}

/// Detect the local LAN IPv4 address without sending any network packets.
pub fn lan_ipv4() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// Read 16 random bytes from `/dev/urandom` and encode as upper-case base32.
pub fn random_token() -> io::Result<String> {
    let mut buf = [0u8; 16];
    let mut f = File::open("/dev/urandom")?;
    f.read_exact(&mut buf)?;
    Ok(token::base32(&buf))
}

/// Friendly hostname shown on the phone web page.
pub fn pc_name() -> String {
    fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Cutie Linux".to_string())
}

/// Encode `url` as compact `'1'`/`'0'` QR matrix rows for Cairo drawing.
pub fn qr_rows(url: &str) -> Vec<String> {
    let Some(qr) = QrMatrix::encode(url) else {
        return Vec::new();
    };
    let mut rows = Vec::with_capacity(qr.size);
    for y in 0..qr.size {
        let mut row = String::with_capacity(qr.size);
        for x in 0..qr.size {
            row.push(if qr.get(x, y) { '1' } else { '0' });
        }
        rows.push(row);
    }
    rows
}

/// Format an incoming `/ask` summary matching Windows Shelf's prompt.
pub fn format_ask(ask: &Ask) -> (String, String, String) {
    let count = ask.files.len();
    let title = format!(
        "{} wants to send {} file{}",
        ask.from,
        count,
        if count == 1 { "" } else { "s" }
    );
    let detail = if count <= 2 {
        ask.files
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        format!(
            "{}, {} and {} more",
            ask.files[0].name,
            ask.files[1].name,
            count - 2
        )
    };
    let size = fmt_bytes(ask.total());
    (title, detail, size)
}

/// Start the LAN Phone Drop server on an ephemeral port.
pub fn start(
    offer_paths: Vec<PathBuf>,
    events_tx: mpsc::Sender<Event>,
) -> Result<(ActivePhoneDrop, PhoneDropSnapshot), String> {
    let ip = lan_ipv4().ok_or_else(|| "No local Wi-Fi/LAN address detected".to_string())?;
    let tok = random_token().map_err(|e| format!("Failed to generate session token: {e}"))?;
    let inbox = paths::phone_inbox_dir();
    let cfg = Config::new(SocketAddr::from((ip, 0)), tok, pc_name(), inbox);
    let server = Server::start(cfg, move |ev| {
        let _ = events_tx.blocking_send(ev);
    })
    .map_err(|e| format!("Failed to start Phone Drop server: {e}"))?;
    server.set_offer(offer_paths);

    let url = server.url();
    let rows = qr_rows(&url);
    let snap = PhoneDropSnapshot {
        active: true,
        url,
        qr_rows: rows,
        status: "Scan with your phone on the same Wi-Fi".to_string(),
        ask_id: 0,
        ask_title: String::new(),
        ask_detail: String::new(),
        ask_size: String::new(),
    };
    Ok((ActivePhoneDrop { server }, snap))
}

#[cfg(test)]
mod tests {
    use super::*;
    use poni_core::phonedrop::AskFile;

    #[test]
    fn qr_rows_generates_square_matrix() {
        let rows = qr_rows("HTTP://192.168.1.23:54321/K7Q2M9XWZ4R8T6YB3NPV5HJC2D/");
        assert!(!rows.is_empty());
        assert_eq!(rows.len(), rows[0].len());
        assert!(rows.iter().all(|r| r.len() == rows.len()));
    }

    #[test]
    fn format_ask_summarizes_multiple_files() {
        let ask = Ask {
            id: 7,
            from: "iPhone".to_string(),
            files: vec![
                AskFile {
                    name: "a.jpg".to_string(),
                    size: 1_000_000,
                },
                AskFile {
                    name: "b.jpg".to_string(),
                    size: 2_000_000,
                },
                AskFile {
                    name: "c.jpg".to_string(),
                    size: 3_000_000,
                },
            ],
        };
        let (title, detail, size) = format_ask(&ask);
        assert_eq!(title, "iPhone wants to send 3 files");
        assert_eq!(detail, "a.jpg, b.jpg and 1 more");
        assert_eq!(size, "6.0 MB");
    }

    #[test]
    fn random_token_has_base32_length() {
        let tok = random_token().unwrap();
        assert_eq!(tok.len(), 26);
        assert!(tok
            .bytes()
            .all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)));
    }
}
