//! Linux system resource sampling (`/proc`, `/sys`, and optional `nvidia-smi`).
//!
//! Zero background polling: samples are collected only on demand when the
//! System view is active or explicitly requested.

use poni_core::sysmon::{cpu_split, fmt_bytes, fmt_pct, fmt_uptime, CpuTimes};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

/// Snapshot of system resource usage.
#[derive(Debug, Clone, Default)]
pub struct SystemSnapshot {
    pub cpu_pct: f32,
    pub cpu_text: String,
    pub cpu_cores: u32,
    pub cpu_temp_c: Option<f32>,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub mem_cached_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub mem_pct: f32,
    pub mem_text: String,
    pub mem_cached_text: String,
    pub mem_swap_text: String,
    pub uptime_s: u64,
    pub uptime_text: String,
    pub disk_used_bytes: u64,
    pub disk_total_bytes: u64,
    pub disk_pct: f32,
    pub disk_text: String,
    pub disk_rw_bps: u64,
    pub disk_rw_text: String,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
    pub net_text: String,
    pub net_rx_text: String,
    pub net_tx_text: String,
    pub gpu_available: bool,
    pub gpu_name: String,
    pub gpu_busy_pct: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_vram_used_mb: u64,
    pub gpu_vram_total_mb: u64,
    pub gpu_vram_text: String,
}

/// Stateful sampler holding previous counters for delta CPU, disk, and network rates.
pub struct SystemSampler {
    prev_cpu: Option<CpuTimes>,
    prev_net: Option<(u64, u64)>,
    prev_disk_sectors: Option<u64>,
    prev_at: Option<Instant>,
    has_nvidia_smi: Option<bool>,
    cpu_cores: u32,
}

impl Default for SystemSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemSampler {
    pub fn new() -> Self {
        let prev_cpu = fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|s| parse_proc_stat_cpu(&s));
        let prev_net = fs::read_to_string("/proc/net/dev")
            .ok()
            .map(|s| parse_net_dev(&s));
        let prev_disk_sectors = fs::read_to_string("/proc/diskstats")
            .ok()
            .map(|s| parse_diskstats_sectors(&s));
        let cpu_cores = fs::read_to_string("/proc/stat")
            .ok()
            .map(|s| s.lines().filter(|l| is_cpu_core_line(l)).count() as u32)
            .unwrap_or(1)
            .max(1);
        Self {
            prev_cpu,
            prev_net,
            prev_disk_sectors,
            prev_at: Some(Instant::now()),
            has_nvidia_smi: None,
            cpu_cores,
        }
    }

    /// Take one reading. `nvidia-smi` is queried only on explicit on-demand calls.
    pub fn sample(&mut self) -> SystemSnapshot {
        let now_t = Instant::now();
        let elapsed_s = self
            .prev_at
            .map(|t| now_t.duration_since(t).as_secs_f64())
            .unwrap_or(0.0);
        let mut snap = SystemSnapshot {
            cpu_cores: self.cpu_cores,
            ..Default::default()
        };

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
            let m = parse_meminfo_full(&meminfo);
            snap.mem_used_bytes = m.used;
            snap.mem_total_bytes = m.total;
            snap.mem_cached_bytes = m.cached;
            snap.swap_used_bytes = m.swap_used;
            snap.swap_total_bytes = m.swap_total;
            if m.total > 0 {
                snap.mem_pct = (m.used as f64 / m.total as f64).clamp(0.0, 1.0) as f32;
                snap.mem_text = format!("{} / {}", fmt_bytes(m.used), fmt_bytes(m.total));
            }
            snap.mem_cached_text = fmt_bytes(m.cached);
            snap.mem_swap_text = if m.swap_total > 0 {
                format!("{} / {}", fmt_bytes(m.swap_used), fmt_bytes(m.swap_total))
            } else {
                "Off".to_string()
            };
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

        if let Ok(ds) = fs::read_to_string("/proc/diskstats") {
            let sectors = parse_diskstats_sectors(&ds);
            if let Some(prev) = self.prev_disk_sectors {
                if elapsed_s >= 0.05 {
                    let delta_bytes = sectors.saturating_sub(prev).saturating_mul(512);
                    snap.disk_rw_bps = (delta_bytes as f64 / elapsed_s) as u64;
                }
            }
            self.prev_disk_sectors = Some(sectors);
        }
        snap.disk_rw_text = format!("{}/s", fmt_bytes(snap.disk_rw_bps));

        if let Ok(net) = fs::read_to_string("/proc/net/dev") {
            let (rx, tx) = parse_net_dev(&net);
            snap.net_rx_bytes = rx;
            snap.net_tx_bytes = tx;
            if let Some((prx, ptx)) = self.prev_net {
                if elapsed_s >= 0.05 {
                    snap.net_rx_bps = (rx.saturating_sub(prx) as f64 / elapsed_s) as u64;
                    snap.net_tx_bps = (tx.saturating_sub(ptx) as f64 / elapsed_s) as u64;
                }
            }
            self.prev_net = Some((rx, tx));
        }
        snap.net_rx_text = format!("{}/s", fmt_bytes(snap.net_rx_bps));
        snap.net_tx_text = format!("{}/s", fmt_bytes(snap.net_tx_bps));
        snap.net_text = format!(
            "{}/s",
            fmt_bytes(snap.net_rx_bps.saturating_add(snap.net_tx_bps))
        );

        snap.cpu_temp_c = read_cpu_temp(Path::new("/sys/class/hwmon"));

        // Prefer nvidia-smi when present (NVIDIA GPUs expose utilization, temp, VRAM).
        let use_nvidia = *self.has_nvidia_smi.get_or_insert_with(nvidia_smi_exists);
        if use_nvidia {
            if let Some(g) = query_nvidia_smi() {
                snap.gpu_available = true;
                snap.gpu_name = g.name;
                snap.gpu_busy_pct = Some(g.busy_pct);
                snap.gpu_temp_c = g.temp_c;
                snap.gpu_vram_used_mb = g.vram_used_mb;
                snap.gpu_vram_total_mb = g.vram_total_mb;
                if g.vram_total_mb > 0 {
                    snap.gpu_vram_text = format!(
                        "{:.1} / {:.1} GB",
                        g.vram_used_mb as f64 / 1024.0,
                        g.vram_total_mb as f64 / 1024.0
                    );
                }
            }
        }
        if !snap.gpu_available {
            snap.gpu_busy_pct = read_gpu_busy(Path::new("/sys/class/drm"));
            snap.gpu_available = snap.gpu_busy_pct.is_some();
        }

        self.prev_at = Some(now_t);
        snap
    }
}

fn is_cpu_core_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("cpu") else {
        return false;
    };
    rest.bytes().next().is_some_and(|b| b.is_ascii_digit())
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

pub struct MemBreakdown {
    pub used: u64,
    pub total: u64,
    pub cached: u64,
    pub swap_used: u64,
    pub swap_total: u64,
}

/// Parse memory and swap totals from `/proc/meminfo` (in bytes).
pub fn parse_meminfo_full(content: &str) -> MemBreakdown {
    let mut total_kib = 0u64;
    let mut avail_kib = 0u64;
    let mut cached_kib = 0u64;
    let mut swap_total_kib = 0u64;
    let mut swap_free_kib = 0u64;
    for line in content.lines() {
        let parse_first = |prefix: &str| -> Option<u64> {
            line.strip_prefix(prefix)?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        };
        if let Some(v) = parse_first("MemTotal:") {
            total_kib = v;
        } else if let Some(v) = parse_first("MemAvailable:") {
            avail_kib = v;
        } else if let Some(v) = parse_first("Cached:") {
            cached_kib = v;
        } else if let Some(v) = parse_first("SwapTotal:") {
            swap_total_kib = v;
        } else if let Some(v) = parse_first("SwapFree:") {
            swap_free_kib = v;
        }
    }
    let total = total_kib.saturating_mul(1024);
    let avail = avail_kib.saturating_mul(1024);
    let swap_total = swap_total_kib.saturating_mul(1024);
    let swap_free = swap_free_kib.saturating_mul(1024);
    MemBreakdown {
        used: total.saturating_sub(avail),
        total,
        cached: cached_kib.saturating_mul(1024),
        swap_used: swap_total.saturating_sub(swap_free),
        swap_total,
    }
}

/// Parse `MemTotal` and `MemAvailable` from `/proc/meminfo` (in bytes).
#[allow(dead_code)]
pub fn parse_meminfo(content: &str) -> (u64, u64) {
    let m = parse_meminfo_full(content);
    (m.used, m.total)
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

/// Sum sectors read+written across whole block devices (excluding loop/ram/partitions).
pub fn parse_diskstats_sectors(content: &str) -> u64 {
    let mut total = 0u64;
    for line in content.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let dev = cols[2];
        if dev.starts_with("loop") || dev.starts_with("ram") {
            continue;
        }
        let is_whole = (dev.starts_with("nvme") && !dev.contains('p'))
            || (dev.starts_with("sd") && dev.len() == 3)
            || (dev.starts_with("vd") && dev.len() == 3)
            || (dev.starts_with("nvme") && dev.rfind('p').is_none_or(|i| i <= 4));
        if !is_whole {
            continue;
        }
        let read_s: u64 = cols[5].parse().unwrap_or(0);
        let write_s: u64 = cols[9].parse().unwrap_or(0);
        total = total.saturating_add(read_s).saturating_add(write_s);
    }
    total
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

fn nvidia_smi_exists() -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join("nvidia-smi").is_file())
}

pub struct NvidiaSample {
    pub name: String,
    pub busy_pct: f32,
    pub temp_c: Option<f32>,
    pub vram_used_mb: u64,
    pub vram_total_mb: u64,
}

fn query_nvidia_smi() -> Option<NvidiaSample> {
    let out = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,utilization.gpu,temperature.gpu,memory.used,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_nvidia_smi_csv(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_nvidia_smi_csv(text: &str) -> Option<NvidiaSample> {
    let line = text.lines().find(|l| !l.trim().is_empty())?;
    let cols: Vec<&str> = line.split(',').map(str::trim).collect();
    if cols.len() < 5 {
        return None;
    }
    let name = cols[0].to_string();
    let busy_pct = (cols[1].parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0);
    let temp_c = cols[2].parse::<f32>().ok();
    let vram_used_mb = cols[3].parse::<u64>().unwrap_or(0);
    let vram_total_mb = cols[4].parse::<u64>().unwrap_or(0);
    Some(NvidiaSample {
        name,
        busy_pct,
        temp_c,
        vram_used_mb,
        vram_total_mb,
    })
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
        let sample = "MemTotal:       16384000 kB\nMemFree: 1000 kB\nMemAvailable:    8192000 kB\nCached: 2048000 kB\nSwapTotal: 4096000 kB\nSwapFree: 3072000 kB\n";
        let m = parse_meminfo_full(sample);
        assert_eq!(m.total, 16_384_000 * 1024);
        assert_eq!(m.used, 8_192_000 * 1024);
        assert_eq!(m.cached, 2_048_000 * 1024);
        assert_eq!(m.swap_used, 1_024_000 * 1024);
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

    #[test]
    fn parses_nvidia_smi_csv_line() {
        let s = parse_nvidia_smi_csv("NVIDIA GeForce RTX 3050 Laptop GPU, 28, 49.72, 37, 4096\n")
            .unwrap();
        assert_eq!(s.name, "NVIDIA GeForce RTX 3050 Laptop GPU");
        assert!((s.busy_pct - 0.28).abs() < 1e-4);
        assert_eq!(s.vram_used_mb, 37);
        assert_eq!(s.vram_total_mb, 4096);
    }

    #[test]
    fn parses_diskstats_whole_devices_only() {
        let ds = "\
 259       0 nvme0n1 100 0 1000 0 50 0 2000 0 0 0 0
 259       1 nvme0n1p1 100 0 1000 0 50 0 2000 0 0 0 0
   7       0 loop0 10 0 9999 0 0 0 0 0 0 0 0
";
        assert_eq!(parse_diskstats_sectors(ds), 3000);
    }
}
