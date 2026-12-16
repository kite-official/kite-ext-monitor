//! Kite 示例扩展：系统监控。
//!
//! 演示要点：
//! * 扩展可以自由使用任何 Rust crate（这里使用 `sysinfo` 采集系统指标）；
//! * 后台异步任务每秒刷新数据并通过 `ExtensionHost::notify` 驱动宿主重绘；
//! * 使用 GPUI 构建仪表盘式自定义界面（指标卡片、进度条、进程列表）；
//! * 通过宿主的剪贴板服务导出文本报告。

use kite_sdk::gpui::{
    ClickEvent, Div, FontWeight, Rgba, Window, div, linear_color_stop, linear_gradient, prelude::*, px, relative,
    rgba,
};
use kite_sdk::prelude::*;
use kite_sdk::{Extension, ExtensionHost, export_extension};
use std::cmp::Ordering;
use std::time::{Duration, Instant};
use sysinfo::{Disks, Networks, ProcessesToUpdate, System};

// ---------------------------------------------------------------------------
// Palette
// ---------------------------------------------------------------------------

fn text_primary() -> Rgba {
    rgb(0xF2F5FB)
}
fn text_muted() -> Rgba {
    rgb(0x8D96AD)
}
fn text_dim() -> Rgba {
    rgb(0x5F6880)
}
fn white(alpha: u8) -> Rgba {
    rgba((0xFFFFFF << 8) | alpha as u32)
}
fn tint(hex: u32, alpha: u8) -> Rgba {
    rgba((hex << 8) | alpha as u32)
}

const BLUE: u32 = 0x7C9CFF;
const VIOLET: u32 = 0xA78BFA;
const GREEN: u32 = 0x34D399;
const TEAL: u32 = 0x22D3EE;
const AMBER: u32 = 0xFBBF24;
const ROSE: u32 = 0xFB7185;

// ---------------------------------------------------------------------------
// Data model
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ProcInfo {
    name: String,
    pid: u32,
    cpu: f32,
    mem: u64,
}

struct MonitorExtension {
    host: ExtensionHost,
    sys: System,
    disks: Disks,
    networks: Networks,
    cpu_usage: f32,
    cpu_cores: usize,
    mem_used: u64,
    mem_total: u64,
    disk_used: u64,
    disk_total: u64,
    net_rx_rate: f64,
    net_tx_rate: f64,
    last_net: (u64, u64, Instant),
    processes: Vec<ProcInfo>,
    process_count: usize,
    paused: bool,
    copy_notice: bool,
    last_refresh: Instant,
}

impl MonitorExtension {
    fn refresh(&mut self) {
        let now = Instant::now();
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        self.networks.refresh(true);
        self.disks.refresh(true);

        self.cpu_usage = self.sys.global_cpu_usage();
        self.cpu_cores = self.sys.cpus().len().max(1);
        self.mem_used = self.sys.used_memory();
        self.mem_total = self.sys.total_memory();

        let mut disk_total = 0u64;
        let mut disk_available = 0u64;
        for disk in &self.disks {
            let total = disk.total_space();
            if total > 0 {
                disk_total = disk_total.saturating_add(total);
                disk_available = disk_available.saturating_add(disk.available_space());
            }
        }
        self.disk_total = disk_total;
        self.disk_used = disk_total.saturating_sub(disk_available);

        let rx_now: u64 = self.networks.iter().map(|(_, data)| data.total_received()).sum();
        let tx_now: u64 = self
            .networks
            .iter()
            .map(|(_, data)| data.total_transmitted())
            .sum();
        let elapsed = self.last_net.2.elapsed().as_secs_f64().max(0.05);
        if rx_now >= self.last_net.0 && tx_now >= self.last_net.1 && self.last_refresh.elapsed().as_millis() > 100 {
            self.net_rx_rate = (rx_now - self.last_net.0) as f64 / elapsed;
            self.net_tx_rate = (tx_now - self.last_net.1) as f64 / elapsed;
        } else {
            self.net_rx_rate = 0.0;
            self.net_tx_rate = 0.0;
        }
        self.last_net = (rx_now, tx_now, now);

        let cores = self.cpu_cores as f32;
        let mut processes: Vec<ProcInfo> = self
            .sys
            .processes()
            .iter()
            .map(|(pid, process)| ProcInfo {
                name: process.name().to_string_lossy().to_string(),
                pid: pid.as_u32(),
                // sysinfo reports per-core percentages; normalise to total
                // system capacity so it reads like Task Manager.
                cpu: (process.cpu_usage() / cores).clamp(0.0, 100.0),
                mem: process.memory(),
            })
            .collect();
        self.process_count = processes.len();
        processes.sort_by(|a, b| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(Ordering::Equal)
                .then_with(|| b.mem.cmp(&a.mem))
        });
        processes.truncate(6);
        self.processes = processes;
        self.last_refresh = now;
    }

    fn report(&self) -> String {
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

    fn memory_percent(&self) -> f32 {
        if self.mem_total == 0 {
            0.0
        } else {
            (self.mem_used as f64 / self.mem_total as f64 * 100.0) as f32
        }
    }

    fn disk_percent(&self) -> f32 {
        if self.disk_total == 0 {
            0.0
        } else {
            (self.disk_used as f64 / self.disk_total as f64 * 100.0) as f32
        }
    }
}

impl Extension for MonitorExtension {
    fn new(cx: &mut Context<Self>, host: &ExtensionHost) -> Self {
        let sys = System::new().expect("failed to initialise sysinfo");
        let disks = Disks::new_with_refreshed_list().unwrap_or_else(|_| Disks::new().expect("disks"));
        let networks = Networks::new_with_refreshed_list().unwrap_or_else(|_| Networks::new().expect("networks"));
        let now = Instant::now();
        let mut this = Self {
            host: host.clone(),
            sys,
            disks,
            networks,
            cpu_usage: 0.0,
            cpu_cores: 1,
            mem_used: 0,
            mem_total: 0,
            disk_used: 0,
            disk_total: 0,
            net_rx_rate: 0.0,
            net_tx_rate: 0.0,
            last_net: (0, 0, now),
            processes: Vec::new(),
            process_count: 0,
            paused: false,
            copy_notice: false,
            last_refresh: now,
        };
        // Prime the CPU counters so the first visible sample is meaningful.
        this.sys.refresh_cpu_usage();
        this.sys.refresh_memory();
        this.sys.refresh_processes(ProcessesToUpdate::All, true);
        this.last_net = (
            this.networks.iter().map(|(_, d)| d.total_received()).sum(),
            this.networks.iter().map(|(_, d)| d.total_transmitted()).sum(),
            now,
        );

        cx.spawn(async move |weak, cx| {
            let mut first = true;
            loop {
                let delay = if first { 450 } else { 1000 };
                first = false;
                cx.background_executor().timer(Duration::from_millis(delay)).await;
                let alive = weak
                    .update(cx, |ext, cx| {
                        if !ext.paused {
                            ext.refresh();
                            ext.host.notify(cx);
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        this
    }

    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cpu = self.cpu_usage.clamp(0.0, 100.0);
        let mem_pct = self.memory_percent().clamp(0.0, 100.0);
        let disk_pct = self.disk_percent().clamp(0.0, 100.0);

        // ---- Header --------------------------------------------------------
        let live_dot = if self.paused { text_dim() } else { rgb(GREEN) };
        let header = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_primary())
                            .child("系统监控"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(div().size(px(6.)).rounded_full().bg(live_dot))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(text_muted())
                                    .child(if self.paused { "已暂停刷新" } else { "实时 · 每秒刷新" }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("mon-pause")
                            .h(px(28.))
                            .px(px(12.))
                            .rounded_full()
                            .bg(white(0x0C))
                            .border_1()
                            .border_color(white(0x14))
                            .flex()
                            .items_center()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(text_muted())
                            .cursor_pointer()
                            .hover(|style| style.bg(white(0x18)).text_color(text_primary()))
                            .active(|style| style.opacity(0.85))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.paused = !this.paused;
                                this.copy_notice = false;
                                this.host.notify(cx);
                            }))
                            .child(if self.paused { "继续" } else { "暂停" }),
                    )
                    .child(
                        div()
                            .id("mon-copy")
                            .h(px(28.))
                            .px(px(12.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .active(|style| style.opacity(0.85))
                            .when(self.copy_notice, |el| {
                                el.bg(tint(GREEN, 0x26)).text_color(rgb(GREEN)).border_1().border_color(tint(GREEN, 0x44))
                            })
                            .when(!self.copy_notice, |el| {
                                el.bg(tint(BLUE, 0x22))
                                    .text_color(rgb(BLUE))
                                    .border_1()
                                    .border_color(tint(BLUE, 0x44))
                                    .hover(|style| style.bg(tint(BLUE, 0x34)))
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let report = this.report();
                                this.host.copy_to_clipboard(cx, report);
                                this.copy_notice = true;
                                this.host.notify(cx);
                            }))
                            .child(if self.copy_notice { "已复制报告" } else { "复制报告" }),
                    ),
            );

        // ---- Metric cards --------------------------------------------------
        let cards = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(metric_card(
                "CPU",
                format!("{:.0}%", cpu),
                format!("{} 核 · 全局占用", self.cpu_cores),
                cpu,
                BLUE,
                VIOLET,
            ))
            .child(metric_card(
                "内存",
                format!("{:.0}%", mem_pct),
                format!("{} / {}", format_bytes(self.mem_used), format_bytes(self.mem_total)),
                mem_pct,
                GREEN,
                TEAL,
            ))
            .child(metric_card(
                "磁盘",
                format!("{:.0}%", disk_pct),
                format!("{} / {}", format_bytes(self.disk_used), format_bytes(self.disk_total)),
                disk_pct,
                AMBER,
                ROSE,
            ))
            .child(metric_card(
                "网络",
                format_rate(self.net_rx_rate),
                format!("↑ {}", format_rate(self.net_tx_rate)),
                -1.0,
                TEAL,
                GREEN,
            ));

        // ---- Process table -------------------------------------------------
        let mut process_rows = div().flex().flex_col().w_full();
        if self.processes.is_empty() {
            process_rows = process_rows.child(
                div()
                    .py(px(18.))
                    .w_full()
                    .flex()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(text_dim())
                    .child("正在采集进程数据…"),
            );
        }
        let total_rows = self.processes.len();
        for (index, process) in self.processes.iter().enumerate() {
            let cpu_color = if process.cpu >= 20.0 {
                rgb(ROSE)
            } else if process.cpu >= 5.0 {
                rgb(AMBER)
            } else {
                rgb(BLUE)
            };
            let mut row = div()
                .w_full()
                .h(px(29.))
                .flex()
                .items_center()
                .gap(px(10.))
                .border_b_1()
                .border_color(white(0x07))
                .text_size(px(12.5))
                .child(
                    div()
                        .w(px(18.))
                        .font_family("Segoe UI")
                        .text_size(px(11.))
                        .text_color(text_dim())
                        .child(format!("{:02}", index + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_primary())
                        .child(process.name.clone()),
                )
                .child(
                    div()
                        .w(px(62.))
                        .font_family("Consolas")
                        .text_size(px(11.5))
                        .text_color(text_dim())
                        .child(format!("PID {}", process.pid)),
                )
                .child(
                    div()
                        .w(px(66.))
                        .flex()
                        .justify_end()
                        .font_family("Segoe UI")
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cpu_color)
                        .child(format!("{:.1}%", process.cpu)),
                )
                .child(
                    div()
                        .w(px(78.))
                        .flex()
                        .justify_end()
                        .font_family("Segoe UI")
                        .text_color(text_muted())
                        .child(format_bytes(process.mem)),
                );
            if index + 1 == total_rows {
                row = row.border_b_0();
            }
            process_rows = process_rows.child(row);
        }

        let process_header = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .mb(px(4.))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text_dim())
                    .child("占用最高的进程"),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(text_dim())
                    .child(format!("共 {} 个进程", self.process_count)),
            );

        let process_panel = div()
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .rounded(px(13.))
            .bg(white(0x07))
            .border_1()
            .border_color(white(0x0B))
            .px(px(12.))
            .py(px(10.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(process_header)
            .child(process_rows);

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(11.))
            .px(px(4.))
            .py(px(2.))
            .child(header)
            .child(cards)
            .child(process_panel)
    }
}

/// Build one glassy metric card. `percent < 0.0` renders no progress bar
/// (used by the network card, which shows two rates instead).
#[allow(clippy::too_many_arguments)]
fn metric_card(
    label: &'static str,
    value: String,
    sub: String,
    percent: f32,
    accent_hex: u32,
    accent2_hex: u32,
) -> Div {
    let accent = rgb(accent_hex);
    let accent2 = rgb(accent2_hex);
    let mut card = div()
        .flex_1()
        .min_w(px(0.))
        .h(px(106.))
        .rounded(px(13.))
        .bg(white(0x08))
        .border_1()
        .border_color(white(0x0D))
        .px(px(12.))
        .py(px(11.))
        .flex()
        .flex_col()
        .justify_between()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_muted())
                        .child(label),
                )
                .child(div().size(px(6.)).rounded_full().bg(tint(accent_hex, 0xCC))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .font_family("Segoe UI")
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(if percent < 0.0 { px(22.) } else { px(26.) })
                        .text_color(text_primary())
                        .child(value),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(text_dim())
                        .truncate()
                        .child(sub),
                ),
        );

    if percent >= 0.0 {
        let fraction = (percent / 100.0).clamp(0.0, 1.0);
        card = card.child(
            div()
                .w_full()
                .h(px(5.))
                .rounded_full()
                .bg(white(0x12))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(fraction))
                        .rounded_full()
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(accent, 0.0),
                            linear_color_stop(accent2, 1.0),
                        )),
                ),
        );
    }

    card
}

fn format_bytes(bytes: u64) -> String {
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

fn format_rate(bytes_per_sec: f64) -> String {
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

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut result: String = text.chars().take(max.saturating_sub(1)).collect();
        result.push('…');
        result
    }
}

export_extension! {
    extension: MonitorExtension,
    id: "kite.monitor",
    name: "系统监控",
    version: "0.1.0",
    author: "Kite",
    description: "实时查看 CPU、内存、磁盘、网络速率和占用最高的进程",
    icon: "icons/monitor.svg",
    accent: 0x22D3EE,
    commands: [
        {
            keyword: "mon",
            keywords: "sysmon,monitor,系统监控,监控,性能,进程,jk,xtjk,jc",
            title: "系统监控",
            subtitle: "CPU · 内存 · 磁盘 · 网络 · 进程",
            icon: "icons/monitor.svg",
            accent: 0x22D3EE,
        }
    ],
}
