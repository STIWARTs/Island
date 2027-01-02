//! Diorama theme renderer reusing `studio_diorama::render`.
//!
//! Renders the exact same pixel-art house/tree/sky/glass-ball pill as Windows
//! and macOS to `~/.cache/cutie/diorama-pill.png` using a tiny pure-Rust PNG
//! writer (zlib stored blocks, zero extra dependencies). Runs only when the
//! Diorama theme is active, at most once per minute.

use crate::linux::paths;
use poni_core::datetime::{days_from_civil, LocalDateTime};
use std::fs;
use std::path::PathBuf;
use studio_diorama::{render, Badge, Clock, Moment, View, H};

/// Rendered Diorama pill metadata returned to D-Bus.
pub struct DioramaRender {
    pub path: PathBuf,
    pub width: u32,
    pub is_day: bool,
}

/// Render the Diorama capsule for `local` time and return PNG path, DIP width, and day/night flag.
pub fn render_pill_png(
    local: &LocalDateTime,
    use_24h: bool,
    charging: bool,
    low_battery_pct: Option<u8>,
    show_clock: bool,
) -> Result<DioramaRender, String> {
    let clock = show_clock.then_some(Clock {
        hour: local.hour,
        minute: local.minute,
        h24: use_24h,
    });
    let badge = if charging {
        Some(Badge::Charging)
    } else {
        low_battery_pct.map(Badge::Low)
    };
    let rest_w = studio_diorama::width(clock, badge);
    let minute = local.hour as f32 * 60.0 + local.minute as f32;
    let day =
        (days_from_civil(local.year, local.month, local.day) - days_from_civil(2000, 1, 1)) as i32;
    // Standard sunrise/sunset (06:00 / 18:00) matching Diorama's fallback.
    let mut moment = Moment {
        minute,
        sunrise: 360.0,
        sunset: 1080.0,
        day,
        lens: 0.0,
        clock,
        badge,
        dark: None,
    };
    moment.lens = moment.rest_lens();
    let is_day = !moment.night();
    let view = View {
        w: rest_w,
        h: H,
        rest_w,
        rest_h: H,
        scale: 2.0,
    };
    let pic = render(&moment, &view);
    let png = encode_bgra_png(pic.w, pic.h, &pic.bgra);
    let dir = paths::cache_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create cache dir: {e}"))?;
    let out = dir.join("diorama-pill.png");
    let tmp = dir.join("diorama-pill.png.tmp");
    fs::write(&tmp, &png).map_err(|e| format!("write diorama png: {e}"))?;
    fs::rename(&tmp, &out).map_err(|e| format!("rename diorama png: {e}"))?;
    Ok(DioramaRender {
        path: out,
        width: rest_w.round() as u32,
        is_day,
    })
}

/// Encode opaque top-down BGRA pixels into a valid PNG using stored zlib blocks.
pub fn encode_bgra_png(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let row_bytes = (w as usize) * 3; // RGB (all Diorama pixels are opaque)
    let raw_len = (1 + row_bytes) * (h as usize);
    let mut raw = Vec::with_capacity(raw_len);
    for y in 0..(h as usize) {
        raw.push(0); // filter type 0 (None)
        let row_start = y * (w as usize) * 4;
        for x in 0..(w as usize) {
            let i = row_start + x * 4;
            let b = bgra.get(i).copied().unwrap_or(0);
            let g = bgra.get(i + 1).copied().unwrap_or(0);
            let r = bgra.get(i + 2).copied().unwrap_or(0);
            raw.push(r);
            raw.push(g);
            raw.push(b);
        }
    }

    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.push(0x78); // CMF: deflate, 32K window
    zlib.push(0x01); // FLG: no dict, check bits valid
    let chunks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let len = chunk.len() as u16;
        let nlen = !len;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&nlen.to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(2); // color type: truecolor RGB
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &zlib);
    write_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32_chunk(kind, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32_chunk(kind: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in kind.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_png_signature_and_chunks() {
        let bgra = vec![0x20, 0x40, 0x80, 0xFF, 0x10, 0x30, 0x60, 0xFF];
        let png = encode_bgra_png(2, 1, &bgra);
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert!(png.ends_with(b"IEND\xAE\x42\x60\x82"));
    }

    #[test]
    fn renders_diorama_moment_into_png() {
        let dt = LocalDateTime {
            year: 2027,
            month: 1,
            day: 2,
            hour: 14,
            minute: 30,
            second: 0,
        };
        let clock = Some(Clock {
            hour: dt.hour,
            minute: dt.minute,
            h24: true,
        });
        let rest_w = studio_diorama::width(clock, None);
        let pic = render(
            &Moment {
                minute: 870.0,
                sunrise: 360.0,
                sunset: 1080.0,
                day: 9863,
                lens: 0.0,
                clock,
                badge: None,
                dark: None,
            },
            &View {
                w: rest_w,
                h: H,
                rest_w,
                rest_h: H,
                scale: 1.0,
            },
        );
        let png = encode_bgra_png(pic.w, pic.h, &pic.bgra);
        assert!(png.len() > 1000);
        assert!(png.ends_with(b"IEND\xAE\x42\x60\x82"));
    }
}
