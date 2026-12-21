//! System metrics collection, formatting and report generation.
//!
//! Everything in this module is independent of the UI layer:
//! * [`Collector`] wraps `sysinfo` and keeps the state needed to turn raw
//!   counters into rates;
//! * [`Snapshot`] is one immutable sample, shared by the dashboard and the
//!   "copy report" action;
//! * formatting, ranking and report generation are pure functions covered by
//!   unit tests.

use std::cmp::Ordering;
use std::time::{Duration, Instant};

use sysinfo::{Disks, MINIMUM_CPU_UPDATE_INTERVAL, Networks, ProcessesToUpdate, System};

/// Number of processes kept in a snapshot (and in the copied report).
pub const TOP_PROCESSES: usize = 6;

/// Time between two regular samples.
pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

/// One process row of the snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcInfo {
    pub name: String,
    pub pid: u32,
    /// Percentage of the whole machine (all cores), `0.0..=100.0`.
    pub cpu: f32,
    /// Resident memory in bytes.
    pub mem: u64,
}

/// One sample of every metric shown by the dashboard.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// Global CPU usage, `0.0..=100.0`.
    pub cpu_usage: f32,
    /// Logical CPU count (at least 1 once a sample was taken).
    pub cpu_cores: usize,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disk_used: u64,
    pub disk_total: u64,
    /// Network receive rate in bytes per second.
    pub net_rx_rate: f64,
    /// Network transmit rate in bytes per second.
    pub net_tx_rate: f64,
    /// The busiest processes, already ranked and truncated to [`TOP_PROCESSES`].
    pub processes: Vec<ProcInfo>,
    /// Total number of processes seen in the sample.
    pub process_count: usize,
}

impl Snapshot {
    /// Memory usage in percent; `0.0` when the total is unknown.
    pub fn memory_percent(&self) -> f32 {
        percent(self.mem_used, self.mem_total)
    }

    /// Disk usage in percent; `0.0` when the total is unknown.
    pub fn disk_percent(&self) -> f32 {
        percent(self.disk_used, self.disk_total)
    }

    /// Plain-text snapshot copied to the clipboard by "复制报告".
    pub fn report(&self) -> String {
        let mut lines = Vec::new();
        lines.push("Kite 系统监控快照".to_string());
        lines.push(format!(
            "CPU: {:.1}%  ({} 核)",
            self.cpu_usage, self.cpu_cores
        ));
        lines.push(format!(
            "内存: {} / {} ({:.1}%)",
            format_bytes(self.mem_used),
            format_bytes(self.mem_total),
            self.memory_percent()
        ));
        lines.push(format!(
            "磁盘: {} / {} ({:.1}%)",
            format_bytes(self.disk_used),
            format_bytes(self.disk_total),
            self.disk_percent()
        ));
        lines.push(format!(
            "网络: ↓ {}  ↑ {}",
            format_rate(self.net_rx_rate),
            format_rate(self.net_tx_rate)
        ));
        lines.push(format!("进程总数: {}", self.process_count));
        lines.push("占用最高的进程:".to_string());
        for process in &self.processes {
            lines.push(format!(
                "  {:<28} PID {:<6} CPU {:>5.1}%  内存 {}",
                truncate_chars(&process.name, 28),
                process.pid,
                process.cpu,
                format_bytes(process.mem)
            ));
        }
        lines.join("\n")
    }
}

/// `used / total` as a percentage, mapping a zero total to `0.0`.
fn percent(used: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (used as f64 / total as f64 * 100.0) as f32
    }
}

/// Clamps a usage percentage into `0.0..=100.0`; non-finite values become `0.0`.
pub fn clamp_percent(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// Converts sysinfo's per-core process CPU usage into a percentage of the whole
/// machine (like Task Manager) and clamps it to `0.0..=100.0`.
pub fn process_cpu_percent(raw: f32, cores: usize) -> f32 {
    clamp_percent(raw / cores.max(1) as f32)
}

/// Average CPU usage of a process since it started, in percent of the whole
/// machine, from its accumulated CPU time (milliseconds) and run time (seconds).
///
/// sysinfo reports a process's CPU usage as a delta between two refreshes and
/// needs at least [`MINIMUM_CPU_UPDATE_INTERVAL`] between them. While that first
/// delta is not available yet, this average is shown instead (it is also what
/// sysinfo itself reports for its first delta), so the process list is populated
/// from the very first frame. Non-positive run times yield `0.0`.
pub fn average_cpu_percent(accumulated_ms: u64, run_time_secs: u64, cores: usize) -> f32 {
    if run_time_secs == 0 {
        return 0.0;
    }
    let percent = accumulated_ms as f64 / (run_time_secs as f64 * 1000.0) * 100.0;
    clamp_percent((percent / cores.max(1) as f64) as f32)
}

/// Sorts processes by CPU (descending), then by memory (descending), and keeps
/// the first `limit` rows.
pub fn rank_processes(processes: &mut Vec<ProcInfo>, limit: usize) {
    processes.sort_by(|a, b| {
        b.cpu
            .partial_cmp(&a.cpu)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.mem.cmp(&a.mem))
    });
    processes.truncate(limit);
}

/// Formats a byte count using binary units.
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let value = bytes as f64;
    if value >= GB {
        format!("{:.1} GB", value / GB)
    } else if value >= MB {
        format!("{:.0} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{} B", bytes)
    }
}

/// Formats a transfer rate in bytes per second.
pub fn format_rate(bytes_per_sec: f64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    if bytes_per_sec >= MB {
        format!("{:.1} MB/s", bytes_per_sec / MB)
    } else if bytes_per_sec >= KB {
        format!("{:.0} KB/s", bytes_per_sec / KB)
    } else {
        format!("{:.0} B/s", bytes_per_sec.max(0.0))
    }
}

/// Shortens `text` to at most `max` characters, appending an ellipsis when cut.
pub fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut result: String = text.chars().take(max.saturating_sub(1)).collect();
        result.push('…');
        result
    }
}

/// Reads the current process list into ranked, truncated rows plus the total
/// process count.
///
/// With `estimate_cpu` the per-process CPU column is the average since process
/// start (see [`average_cpu_percent`]) instead of sysinfo's measured delta.
fn collect_processes(sys: &System, cores: usize, estimate_cpu: bool) -> (Vec<ProcInfo>, usize) {
    let mut processes: Vec<ProcInfo> = sys
        .processes()
        .iter()
        .map(|(pid, process)| ProcInfo {
            name: process.name().to_string_lossy().to_string(),
            pid: pid.as_u32(),
            cpu: if estimate_cpu {
                average_cpu_percent(process.accumulated_cpu_time(), process.run_time(), cores)
            } else {
                // sysinfo reports per-core percentages; normalise to the whole
                // machine so it reads like Task Manager.
                process_cpu_percent(process.cpu_usage(), cores)
            },
            mem: process.memory(),
        })
        .collect();
    let process_count = processes.len();
    rank_processes(&mut processes, TOP_PROCESSES);
    (processes, process_count)
}

/// The sum of received and transmitted bytes over every network interface.
fn network_totals(networks: &Networks) -> (u64, u64) {
    let rx: u64 = networks.values().map(|data| data.total_received()).sum();
    let tx: u64 = networks.values().map(|data| data.total_transmitted()).sum();
    (rx, tx)
}

/// Samples system metrics with `sysinfo`.
///
/// Construction never panics: if `sysinfo` cannot initialise, the collector is
/// simply unavailable and [`Collector::sample`] returns an empty snapshot.
pub struct Collector {
    sys: Option<System>,
    disks: Option<Disks>,
    networks: Option<Networks>,
    /// `(received, transmitted, at)` of the previous network sample.
    last_net: (u64, u64, Instant),
    /// When `refresh_processes` last ran; sysinfo needs at least
    /// [`MINIMUM_CPU_UPDATE_INTERVAL`] between two refreshes to compute CPU usage.
    last_process_refresh: Option<Instant>,
    /// Last ranked process rows and total count, reused when a refresh would be
    /// too soon to produce meaningful CPU usage.
    processes: Vec<ProcInfo>,
    process_count: usize,
    /// Process refreshes completed since the prime refresh. sysinfo reports its
    /// first delta (an average since process start) after the first refresh and
    /// a measured interval only after the second; [`average_cpu_percent`] is
    /// shown until then.
    process_refreshes: u32,
}

impl Collector {
    /// Creates the collector and primes the CPU / network counters so the first
    /// [`sample`](Collector::sample) already has meaningful values.
    pub fn new() -> Self {
        let now = Instant::now();
        let sys = System::new().ok().map(|mut sys| {
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            sys.refresh_processes(ProcessesToUpdate::All, true);
            sys
        });
        // The prime refresh happened now; sysinfo needs
        // MINIMUM_CPU_UPDATE_INTERVAL before its next process refresh counts.
        let primed = sys.as_ref().map(|_| Instant::now());
        let disks = Disks::new_with_refreshed_list().ok();
        let networks = Networks::new_with_refreshed_list().ok();
        let (rx, tx) = networks.as_ref().map(network_totals).unwrap_or((0, 0));
        let (processes, process_count) = sys
            .as_ref()
            .map(|sys| collect_processes(sys, sys.cpus().len().max(1), true))
            .unwrap_or_default();
        Self {
            sys,
            disks,
            networks,
            last_net: (rx, tx, now),
            last_process_refresh: primed,
            processes,
            process_count,
            process_refreshes: 0,
        }
    }

    /// Whether `sysinfo` initialised and metrics can be read.
    pub fn system_available(&self) -> bool {
        self.sys.is_some()
    }

    /// Refreshes every source and returns a new snapshot.
    ///
    /// Network rates are only computed once at least 100 ms passed since the
    /// previous sample, so bursts of quick samples (e.g. the warm-up frames at
    /// startup) do not produce wild rates. Processes are refreshed at most once
    /// per [`MINIMUM_CPU_UPDATE_INTERVAL`] (200 ms): refreshing sooner would
    /// reset sysinfo's CPU window and leave every process at `0.0%`; the last
    /// ranked rows are kept and reused until the next due refresh.
    pub fn sample(&mut self) -> Snapshot {
        let now = Instant::now();
        let mut snapshot = Snapshot::default();

        if let Some(sys) = self.sys.as_mut() {
            sys.refresh_cpu_usage();
            sys.refresh_memory();

            snapshot.cpu_cores = sys.cpus().len().max(1);
            snapshot.cpu_usage = clamp_percent(sys.global_cpu_usage());
            snapshot.mem_used = sys.used_memory();
            snapshot.mem_total = sys.total_memory();

            let processes_due = self
                .last_process_refresh
                .is_none_or(|at| now.saturating_duration_since(at) >= MINIMUM_CPU_UPDATE_INTERVAL);
            if processes_due {
                sys.refresh_processes(ProcessesToUpdate::All, true);
                self.last_process_refresh = Some(now);
                self.process_refreshes = self.process_refreshes.saturating_add(1);
                // Until two refreshes are in, sysinfo has no measured delta:
                // show the average-since-start estimate instead.
                let estimate_cpu = self.process_refreshes < 2;
                let (processes, count) = collect_processes(sys, snapshot.cpu_cores, estimate_cpu);
                self.processes = processes;
                self.process_count = count;
            }
            snapshot.processes = self.processes.clone();
            snapshot.process_count = self.process_count;
        }

        if let Some(disks) = self.disks.as_mut() {
            disks.refresh(true);
            let mut disk_total = 0u64;
            let mut disk_available = 0u64;
            for disk in disks.iter() {
                let total = disk.total_space();
                if total > 0 {
                    disk_total = disk_total.saturating_add(total);
                    disk_available = disk_available.saturating_add(disk.available_space());
                }
            }
            snapshot.disk_total = disk_total;
            snapshot.disk_used = disk_total.saturating_sub(disk_available);
        }

        if let Some(networks) = self.networks.as_mut() {
            networks.refresh(true);
            let (rx_now, tx_now) = network_totals(networks);
            let elapsed = now.saturating_duration_since(self.last_net.2).as_secs_f64();
            if elapsed >= 0.1 && rx_now >= self.last_net.0 && tx_now >= self.last_net.1 {
                snapshot.net_rx_rate = (rx_now - self.last_net.0) as f64 / elapsed;
                snapshot.net_tx_rate = (tx_now - self.last_net.1) as f64 / elapsed;
            }
            self.last_net = (rx_now, tx_now, now);
        }

        snapshot
    }
}

impl Default for Collector {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(name: &str, pid: u32, cpu: f32, mem: u64) -> ProcInfo {
        ProcInfo {
            name: name.to_string(),
            pid,
            cpu,
            mem,
        }
    }

    fn sample_snapshot() -> Snapshot {
        Snapshot {
            cpu_usage: 17.26,
            cpu_cores: 16,
            mem_used: 16 * 1024 * 1024 * 1024,
            mem_total: 32 * 1024 * 1024 * 1024,
            disk_used: 1837 * 1024 * 1024 * 1024,
            disk_total: 2384 * 1024 * 1024 * 1024,
            net_rx_rate: 69.0 * 1024.0,
            net_tx_rate: 2.6 * 1024.0 * 1024.0,
            processes: vec![
                proc("Chorerodon Harness.exe", 22440, 1.5, 447 * 1024 * 1024),
                proc("kite.exe", 26244, 0.3, 107 * 1024 * 1024),
            ],
            process_count: 297,
        }
    }

    #[test]
    fn format_bytes_uses_binary_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1 KB");
        assert_eq!(format_bytes(1536), "2 KB");
        assert_eq!(format_bytes(1024 * 1024), "1 MB");
        assert_eq!(format_bytes(447 * 1024 * 1024), "447 MB");
        assert_eq!(format_bytes(16 * 1024 * 1024 * 1024), "16.0 GB");
        assert_eq!(format_bytes(1837 * 1024 * 1024 * 1024), "1837.0 GB");
    }

    #[test]
    fn format_rate_uses_binary_units_per_second() {
        assert_eq!(format_rate(0.0), "0 B/s");
        assert_eq!(format_rate(-12.0), "0 B/s");
        assert_eq!(format_rate(1023.0), "1023 B/s");
        assert_eq!(format_rate(69.0 * 1024.0), "69 KB/s");
        assert_eq!(format_rate(2.6 * 1024.0 * 1024.0), "2.6 MB/s");
        assert_eq!(format_rate(f64::NAN), "0 B/s");
    }

    #[test]
    fn truncate_chars_keeps_short_text_and_ellipsizes_long_text() {
        assert_eq!(truncate_chars("kite.exe", 28), "kite.exe");
        assert_eq!(truncate_chars("abcdef", 6), "abcdef");
        assert_eq!(truncate_chars("abcdefg", 6), "abcde…");
        // Counts characters, not bytes, so CJK names are cut at a char boundary.
        assert_eq!(truncate_chars("系统监控工具", 4), "系统监…");
        assert_eq!(truncate_chars("abc", 1), "…");
        assert_eq!(truncate_chars("abc", 0), "…");
    }

    #[test]
    fn percentages_handle_zero_totals_and_clamping() {
        let mut snapshot = Snapshot::default();
        assert_eq!(snapshot.memory_percent(), 0.0);
        assert_eq!(snapshot.disk_percent(), 0.0);
        snapshot.mem_used = 512;
        snapshot.mem_total = 1024;
        snapshot.disk_used = 1;
        snapshot.disk_total = 4;
        assert!((snapshot.memory_percent() - 50.0).abs() < 0.01);
        assert!((snapshot.disk_percent() - 25.0).abs() < 0.01);
        assert_eq!(clamp_percent(-1.0), 0.0);
        assert_eq!(clamp_percent(120.0), 100.0);
        assert_eq!(clamp_percent(f32::NAN), 0.0);
        assert_eq!(clamp_percent(f32::INFINITY), 0.0);
    }

    #[test]
    fn process_cpu_is_normalised_by_cores() {
        assert_eq!(process_cpu_percent(400.0, 16), 25.0);
        assert_eq!(process_cpu_percent(400.0, 0), 100.0);
        assert_eq!(process_cpu_percent(-5.0, 8), 0.0);
        assert_eq!(process_cpu_percent(f32::NAN, 8), 0.0);
        assert_eq!(process_cpu_percent(10_000.0, 8), 100.0);
    }

    #[test]
    fn average_cpu_percent_estimates_usage_since_start() {
        // 8.5 s of CPU time over 8 s of wall time on a 16-core machine.
        let estimate = average_cpu_percent(8_515, 8, 16);
        assert!((estimate - 6.652).abs() < 0.01, "{estimate}");
        // Unknown run time, zero work and non-positive inputs are safe.
        assert_eq!(average_cpu_percent(8_515, 0, 16), 0.0);
        assert_eq!(average_cpu_percent(0, 3600, 16), 0.0);
        assert_eq!(average_cpu_percent(u64::MAX, 1, 1), 100.0);
        // Accumulated time can exceed wall time on multi-core machines.
        assert_eq!(average_cpu_percent(4_000, 2, 1), 100.0);
        assert_eq!(average_cpu_percent(1_000, 1, 4), 25.0);
    }

    #[test]
    fn rank_processes_orders_by_cpu_then_memory_and_truncates() {
        let mut processes = vec![
            proc("idle", 1, 0.1, 900),
            proc("heavy", 2, 12.0, 100),
            proc("tie-small", 3, 3.0, 10),
            proc("tie-big", 4, 3.0, 500),
            proc("medium", 5, 5.0, 300),
            proc("busy", 6, 12.0, 700),
            proc("extra", 7, 0.0, 9999),
        ];
        rank_processes(&mut processes, 4);
        let names: Vec<&str> = processes.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["busy", "heavy", "medium", "tie-big"]);
    }

    #[test]
    fn report_contains_metrics_process_count_and_top_processes() {
        let report = sample_snapshot().report();
        let lines: Vec<&str> = report.lines().collect();

        assert_eq!(lines[0], "Kite 系统监控快照");
        assert_eq!(lines[1], "CPU: 17.3%  (16 核)");
        assert!(
            lines[2].starts_with("内存: 16.0 GB / 32.0 GB (50.0%)"),
            "{}",
            lines[2]
        );
        assert!(
            lines[3].starts_with("磁盘: 1837.0 GB / 2384.0 GB ("),
            "{}",
            lines[3]
        );
        assert!(
            lines[4].starts_with("网络: ↓ 69 KB/s  ↑ 2.6 MB/s"),
            "{}",
            lines[4]
        );
        assert_eq!(lines[5], "进程总数: 297");
        assert_eq!(lines[6], "占用最高的进程:");
        assert_eq!(lines.len(), 9);
        assert!(lines[7].contains("Chorerodon Harness.exe"), "{}", lines[7]);
        assert!(lines[7].contains("PID 22440"), "{}", lines[7]);
        assert!(lines[7].contains("CPU   1.5%"), "{}", lines[7]);
        assert!(lines[7].contains("内存 447 MB"), "{}", lines[7]);
        assert!(lines[8].contains("kite.exe"), "{}", lines[8]);
    }

    #[test]
    fn report_handles_empty_snapshot_without_panicking() {
        let report = Snapshot::default().report();
        assert!(report.contains("CPU: 0.0%  (0 核)"));
        assert!(report.contains("进程总数: 0"));
        assert!(report.ends_with("占用最高的进程:"));
    }

    #[test]
    fn collector_samples_without_panicking() {
        // A real sample touches the OS; it must never panic and must keep its
        // invariants even when an individual source is unavailable.
        let mut collector = Collector::new();
        let first = collector.sample();
        let second = collector.sample();
        for snapshot in [&first, &second] {
            assert!(snapshot.cpu_usage.is_finite());
            assert!((0.0..=100.0).contains(&snapshot.cpu_usage));
            assert!(snapshot.mem_used <= snapshot.mem_total || snapshot.mem_total == 0);
            assert!(snapshot.disk_used <= snapshot.disk_total);
            assert!(snapshot.net_rx_rate.is_finite() && snapshot.net_rx_rate >= 0.0);
            assert!(snapshot.net_tx_rate.is_finite() && snapshot.net_tx_rate >= 0.0);
            assert!(snapshot.processes.len() <= TOP_PROCESSES);
            assert!(snapshot.process_count >= snapshot.processes.len());
            assert!(
                snapshot
                    .processes
                    .windows(2)
                    .all(|pair| pair[0].cpu >= pair[1].cpu)
            );
        }
        if collector.system_available() {
            assert!(second.cpu_cores >= 1);
        }
    }
}
