//! Linux system resource sampling (`/proc` and `/sys`).
//!
//! Zero background polling: samples are collected only on demand when the
//! System view is active or explicitly requested.

use poni_core::sysmon::{cpu_split, fmt_bytes, fmt_pct, fmt_uptime, CpuTimes};
use std::fs;
use std::path::Path;

/// Snapshot of system resource usage.
#[derive(Debug, Clone, Default)]
pub struct SystemSnapshot {
    pub cpu_pct: f32,
    pub cpu_text: String,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub mem_pct: f32,
    pub mem_text: String,
    pub uptime_s: u64,
    pub uptime_text: String,
    pub disk_used_bytes: u64,
    pub disk_total_bytes: u64,
    pub disk_pct: f32,
    pub disk_text: String,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub cpu_temp_c: Option<f32>,
    pub gpu_available: bool,
    pub gpu_busy_pct: Option<f32>,
}

/// Stateful sampler holding the previous `/proc/stat` sample for delta CPU %.
#[derive(Default)]
pub struct SystemSampler {
    prev_cpu: Option<CpuTimes>,
}

impl SystemSampler {
    pub fn new() -> Self {
        Self { prev_cpu: None }
    }

    /// Take one reading without blocking or spawning processes.
    pub fn sample(&mut self) -> SystemSnapshot {
        let mut snap = SystemSnapshot::default();

        if let Ok(stat) = fs::read_to_string("/proc/stat") {
            if let Some(now) = parse_proc_stat_cpu(&stat) {
                if let Some(prev) = self.prev_cpu {
                    if let Some((busy, _user, _kernel)) = cpu_split(prev, now) {
                        snap.cpu_pct = busy.clamp(0.0, 1.0);
                    }
                }
                self.prev_cpu = Some(now);
            }
        }
        snap.cpu_text = fmt_pct(snap.cpu_pct);

        if let Ok(meminfo) = fs::read_to_string("/proc/meminfo") {
            let (used, total) = parse_meminfo(&meminfo);
            snap.mem_used_bytes = used;
            snap.mem_total_bytes = total;
            if total > 0 {
                snap.mem_pct = (used as f64 / total as f64).clamp(0.0, 1.0) as f32;
                snap.mem_text = format!("{} / {}", fmt_bytes(used), fmt_bytes(total));
            }
        }

        if let Ok(uptime) = fs::read_to_string("/proc/uptime") {
            snap.uptime_s = parse_uptime(&uptime);
            snap.uptime_text = fmt_uptime(snap.uptime_s);
        }

        if let Some((used, total)) = sample_root_fs() {
            snap.disk_used_bytes = used;
            snap.disk_total_bytes = total;
            if total > 0 {
                snap.disk_pct = (used as f64 / total as f64).clamp(0.0, 1.0) as f32;
                snap.disk_text = format!("{} / {}", fmt_bytes(used), fmt_bytes(total));
            }
        }

        if let Ok(net) = fs::read_to_string("/proc/net/dev") {
            let (rx, tx) = parse_net_dev(&net);
            snap.net_rx_bytes = rx;
            snap.net_tx_bytes = tx;
        }

        snap.cpu_temp_c = read_cpu_temp(Path::new("/sys/class/hwmon"));
        snap.gpu_busy_pct = read_gpu_busy(Path::new("/sys/class/drm"));
        snap.gpu_available = snap.gpu_busy_pct.is_some();

        snap
    }
}

/// Parse the aggregate `cpu` line of `/proc/stat` into `poni_core::sysmon::CpuTimes`.
pub fn parse_proc_stat_cpu(content: &str) -> Option<CpuTimes> {
    let line = content.lines().find(|l| l.starts_with("cpu "))?;
    let mut parts = line.split_whitespace().skip(1);
    let user: u64 = parts.next()?.parse().ok()?;
    let nice: u64 = parts.next()?.parse().ok()?;
    let system: u64 = parts.next()?.parse().ok()?;
    let idle: u64 = parts.next()?.parse().ok()?;
    let iowait: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let irq: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let softirq: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let idle_total = idle.saturating_add(iowait);
    // `poni_core::sysmon::CpuTimes` follows `GetSystemTimes`: `kernel` includes `idle`.
    Some(CpuTimes {
        idle: idle_total,
        kernel: system
            .saturating_add(irq)
            .saturating_add(softirq)
            .saturating_add(idle_total),
        user: user.saturating_add(nice),
    })
}

/// Parse `MemTotal` and `MemAvailable` from `/proc/meminfo` (in bytes).
pub fn parse_meminfo(content: &str) -> (u64, u64) {
    let mut total_kib = 0u64;
    let mut avail_kib = 0u64;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kib = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kib = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        }
    }
    let total = total_kib.saturating_mul(1024);
    let avail = avail_kib.saturating_mul(1024);
    let used = total.saturating_sub(avail);
    (used, total)
}

/// Parse whole uptime seconds from `/proc/uptime`.
pub fn parse_uptime(content: &str) -> u64 {
    content
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .map(|s| s.max(0.0) as u64)
        .unwrap_or(0)
}

/// Sum non-loopback RX and TX byte counters from `/proc/net/dev`.
pub fn parse_net_dev(content: &str) -> (u64, u64) {
    let mut rx_total = 0u64;
    let mut tx_total = 0u64;
    for line in content.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        if iface.trim() == "lo" {
            continue;
        }
        let cols: Vec<&str> = rest.split_whitespace().collect();
        if cols.len() >= 9 {
            let rx: u64 = cols[0].parse().unwrap_or(0);
            let tx: u64 = cols[8].parse().unwrap_or(0);
            rx_total = rx_total.saturating_add(rx);
            tx_total = tx_total.saturating_add(tx);
        }
    }
    (rx_total, tx_total)
}

fn sample_root_fs() -> Option<(u64, u64)> {
    let path = std::ffi::CString::new("/").ok()?;
    let mut buf: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(path.as_ptr(), &mut buf) };
    if rc != 0 {
        return None;
    }
    let frsize = buf.f_frsize as u64;
    let total = (buf.f_blocks as u64).saturating_mul(frsize);
    let avail = (buf.f_bavail as u64).saturating_mul(frsize);
    Some((total.saturating_sub(avail), total))
}

fn read_cpu_temp(hwmon_root: &Path) -> Option<f32> {
    let entries = fs::read_dir(hwmon_root).ok()?;
    for entry in entries.flatten() {
        let dir = entry.path();
        let name = fs::read_to_string(dir.join("name"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if matches!(
            name.as_str(),
            "coretemp" | "k10temp" | "zenpower" | "cpu_thermal"
        ) {
            if let Ok(raw) = fs::read_to_string(dir.join("temp1_input")) {
                if let Ok(millideg) = raw.trim().parse::<f32>() {
                    return Some(millideg / 1000.0);
                }
            }
        }
    }
    None
}

fn read_gpu_busy(drm_root: &Path) -> Option<f32> {
    let entries = fs::read_dir(drm_root).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with("card") || name_str.contains('-') {
            continue;
        }
        let busy_path = entry.path().join("device").join("gpu_busy_percent");
        if let Ok(raw) = fs::read_to_string(busy_path) {
            if let Ok(pct) = raw.trim().parse::<f32>() {
                return Some((pct / 100.0).clamp(0.0, 1.0));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_stat_and_computes_delta() {
        let a = parse_proc_stat_cpu("cpu  100 0 50 850 0 0 0 0\n").unwrap();
        let b = parse_proc_stat_cpu("cpu  130 0 70 900 0 0 0 0\n").unwrap();
        let (busy, user, kernel) = cpu_split(a, b).unwrap();
        assert!((busy - 0.5).abs() < 1e-4);
        assert!((user - 0.3).abs() < 1e-4);
        assert!((kernel - 0.2).abs() < 1e-4);
    }

    #[test]
    fn parses_meminfo_bytes() {
        let sample = "MemTotal:       16384000 kB\nMemFree: 1000 kB\nMemAvailable:    8192000 kB\n";
        let (used, total) = parse_meminfo(sample);
        assert_eq!(total, 16_384_000 * 1024);
        assert_eq!(used, 8_192_000 * 1024);
    }

    #[test]
    fn parses_uptime_and_net_dev_skipping_loopback() {
        assert_eq!(parse_uptime("3725.42 12000.11\n"), 3725);
        let net = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets
    lo: 999999 10 0 0 0 0 0 0 888888 10 0 0 0 0 0 0
wlan0: 1024 1 0 0 0 0 0 0 2048 1 0 0 0 0 0 0
";
        assert_eq!(parse_net_dev(net), (1024, 2048));
    }
}
