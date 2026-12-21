//! CPUI rendering for the system monitor dashboard.
//!
//! The whole interface is rebuilt every frame (immediate mode): a heading with
//! a live status line, four metric cards, a ranked process table and a footer
//! with the pause / copy actions. Rendering only reads a [`Snapshot`]; clicks
//! are returned as [`Actions`] so the plugin can update its own state and call
//! the host.

use cpui::{Align, Color, ColorStop, GradientShape, IconName, Rect, Sizing, Style, Theme, Ui};

use crate::monitor::{ProcInfo, Snapshot, format_bytes, format_rate};

// Accent palette carried over from the GPUI dashboard.
const BLUE: u32 = 0x7C9CFF;
const VIOLET: u32 = 0xA78BFA;
const GREEN: u32 = 0x34D399;
const TEAL: u32 = 0x22D3EE;
const AMBER: u32 = 0xFBBF24;
const ROSE: u32 = 0xFB7185;

/// What the UI needs to know besides the snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewState {
    pub paused: bool,
    /// The "已复制报告" confirmation is still showing.
    pub copied: bool,
    /// `sysinfo` initialised; when false the process table shows a notice.
    pub system_available: bool,
}

/// Interactions collected while drawing; applied by [`crate::MonitorPlugin::ui`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actions {
    pub toggle_pause: bool,
    pub copy_report: bool,
}

/// Draws the dashboard into `ui` and reports which buttons were clicked.
pub fn draw(ui: &mut Ui<'_>, snapshot: &Snapshot, state: ViewState) -> Actions {
    let t = ui.theme();
    let mut actions = Actions::default();
    ui.column().fill().gap(10.0).children(|ui| {
        header(ui, &t, state);
        cards(ui, &t, snapshot);
        process_panel(ui, &t, snapshot, state);
        footer(ui, &t, state, &mut actions);
    });
    actions
}

// ---------------------------------------------------------------------------
// Theme helpers
//
// The launcher paints the plugin panel on its own dark (or light) backdrop, so
// cards use translucent overlays like the old GPUI design, built from the
// active CPUI theme instead of hard-coded white / navy values.
// ---------------------------------------------------------------------------

/// A translucent white overlay on dark themes and ink overlay on light themes.
fn overlay(t: &Theme, alpha: u8) -> Color {
    if t.is_dark() {
        Color::hex(0xFFFFFF).alpha(alpha as f32 / 255.0)
    } else {
        Color::hex(0x1B2440).alpha((alpha as f32 / 255.0) * 0.9)
    }
}

/// Tertiary text: section captions, hints and dim numeric columns.
fn dim(t: &Theme) -> Color {
    if t.is_dark() {
        Color::hex(0x626B82)
    } else {
        Color::hex(0x8A93AA)
    }
}

/// An accent colour that keeps enough contrast on the active theme: the bright
/// dark-theme accents are deepened a little on the light theme.
fn accent_color(t: &Theme, hex: u32) -> Color {
    let base = Color::hex(hex);
    if t.is_dark() {
        base
    } else {
        base.mix(Color::hex(0x0B1220), 0.30)
    }
}

/// A translucent accent tint, e.g. for icon tiles.
fn accent_tint(t: &Theme, hex: u32, alpha: u8) -> Color {
    accent_color(t, hex).alpha(alpha as f32 / 255.0)
}

// ---------------------------------------------------------------------------
// Header
// ---------------------------------------------------------------------------

fn header(ui: &mut Ui<'_>, t: &Theme, state: ViewState) {
    let live = if state.paused { dim(t) } else { t.success };
    ui.row()
        .w_fill()
        .h(30.0)
        .items_center()
        .gap(9.0)
        .children(|ui| {
            ui.container(
                Style::row()
                    .size(30.0, 30.0)
                    .items_center()
                    .justify_center()
                    .rounded(9.0)
                    .bg(accent_tint(t, TEAL, 0x22))
                    .border(1.0, accent_tint(t, TEAL, 0x3D)),
            )
            .children(|ui| {
                ui.icon(IconName::Monitor)
                    .size(16.0)
                    .text_color(accent_color(t, TEAL));
            });
            ui.heading("系统监控");
            ui.container(Style::row().items_center().gap(5.0).ml(2.0))
                .children(|ui| {
                    ui.container(Style::row().size(6.0, 6.0).rounded(3.0).bg(live));
                    ui.text(if state.paused {
                        "已暂停刷新"
                    } else {
                        "实时 · 每秒刷新"
                    })
                    .text_size(11.5)
                    .text_color(t.muted_foreground);
                });
            ui.spacer();
            ui.text("数据来自 sysinfo")
                .text_size(11.0)
                .text_color(dim(t));
        });
}

// ---------------------------------------------------------------------------
// Metric cards
// ---------------------------------------------------------------------------

struct MetricCard {
    icon: IconName,
    label: &'static str,
    value: String,
    /// Either a plain note (network upload rate) or the usage caption.
    sub: String,
    /// `Some(percent)` draws a progress bar; `None` for the network card.
    percent: Option<f32>,
    accent_hex: u32,
    accent2_hex: u32,
}

fn cards(ui: &mut Ui<'_>, t: &Theme, s: &Snapshot) {
    let cpu = s.cpu_usage.clamp(0.0, 100.0);
    let mem = s.memory_percent().clamp(0.0, 100.0);
    let disk = s.disk_percent().clamp(0.0, 100.0);
    ui.grid_cols(4).gap(10.0).children(|ui| {
        metric_card(
            ui,
            t,
            MetricCard {
                icon: IconName::Cpu,
                label: "CPU",
                value: format!("{:.0}%", cpu),
                sub: format!("{} 核 · 全局占用", s.cpu_cores.max(1)),
                percent: Some(cpu),
                accent_hex: BLUE,
                accent2_hex: VIOLET,
            },
        );
        metric_card(
            ui,
            t,
            MetricCard {
                icon: IconName::Database,
                label: "内存",
                value: format!("{:.0}%", mem),
                sub: format!(
                    "{} / {}",
                    format_bytes(s.mem_used),
                    format_bytes(s.mem_total)
                ),
                percent: Some(mem),
                accent_hex: GREEN,
                accent2_hex: TEAL,
            },
        );
        metric_card(
            ui,
            t,
            MetricCard {
                icon: IconName::HardDrive,
                label: "磁盘",
                value: format!("{:.0}%", disk),
                sub: format!(
                    "{} / {}",
                    format_bytes(s.disk_used),
                    format_bytes(s.disk_total)
                ),
                percent: Some(disk),
                accent_hex: AMBER,
                accent2_hex: ROSE,
            },
        );
        metric_card(
            ui,
            t,
            MetricCard {
                icon: IconName::Wifi,
                label: "网络",
                value: format_rate(s.net_rx_rate),
                sub: format!("↑ {}", format_rate(s.net_tx_rate)),
                percent: None,
                accent_hex: TEAL,
                accent2_hex: GREEN,
            },
        );
    });
}

fn metric_card(ui: &mut Ui<'_>, t: &Theme, card: MetricCard) {
    let accent = accent_color(t, card.accent_hex);
    let accent2 = accent_color(t, card.accent2_hex);
    let value_size = if card.percent.is_some() { 26.0 } else { 23.0 };
    ui.container(
        Style::column()
            .w_fill()
            .h(118.0)
            .p(12.0)
            .gap(3.0)
            .bg(overlay(t, 0x08))
            .border(1.0, overlay(t, 0x0D))
            .rounded(13.0)
            .overflow_hidden(),
    )
    .children(|ui| {
        // Label: icon + name on the left, accent dot on the right.
        ui.row().w_fill().items_center().gap(6.0).children(|ui| {
            ui.icon(card.icon).size(13.0).text_color(accent);
            ui.text(card.label)
                .text_size(11.5)
                .font_medium()
                .text_color(t.muted_foreground);
            ui.spacer();
            ui.container(
                Style::row()
                    .size(6.0, 6.0)
                    .rounded(3.0)
                    .bg(accent.alpha(0.85)),
            );
        });
        ui.text(card.value)
            .text_size(value_size)
            .font_semibold()
            .text_color(t.foreground);
        ui.text(card.sub)
            .text_size(11.0)
            .text_color(dim(t))
            .truncate()
            .w_fill();
        ui.spacer();
        if let Some(percent) = card.percent {
            let fraction = (percent / 100.0).clamp(0.0, 1.0);
            ui.canvas(Sizing::FILL, 5.0)
                .pointer_events_none()
                .paint(move |p| {
                    let (w, h) = p.size();
                    // The canvas has no size on the very first frame; nothing
                    // to draw then, the next frame redraws when the size is known.
                    if w <= 0.0 || h <= 0.0 {
                        return;
                    }
                    p.rounded(Rect::new(0.0, 0.0, w, h), h / 2.0, overlay(p.theme(), 0x14));
                    if fraction > 0.0 {
                        // Keep a tiny usage visible as a rounded dot.
                        let fill_w = (w * fraction).clamp(h, w);
                        let stops = [ColorStop::new(accent, 0.0), ColorStop::new(accent2, 1.0)];
                        p.fill_gradient(
                            Rect::new(0.0, 0.0, fill_w, h),
                            h / 2.0,
                            GradientShape::Linear(90.0),
                            &stops,
                        );
                    }
                });
        }
    });
}

// ---------------------------------------------------------------------------
// Process table
// ---------------------------------------------------------------------------

/// Widths shared by the column header and every process row.
const COL_RANK: f32 = 24.0;
const COL_PID: f32 = 74.0;
const COL_CPU: f32 = 62.0;
const COL_MEM: f32 = 76.0;
const ROW_GAP: f32 = 10.0;
const ROW_PAD: f32 = 8.0;

fn process_panel(ui: &mut Ui<'_>, t: &Theme, s: &Snapshot, state: ViewState) {
    ui.container(
        Style::column()
            .w_fill()
            .h_fill()
            .p(12.0)
            .gap(4.0)
            .bg(overlay(t, 0x07))
            .border(1.0, overlay(t, 0x0B))
            .rounded(13.0)
            .overflow_hidden(),
    )
    .tabular_nums(true)
    .children(|ui| {
        ui.row().w_fill().items_center().children(|ui| {
            ui.text("占用最高的进程")
                .text_size(11.5)
                .font_medium()
                .text_color(dim(t));
            ui.spacer();
            ui.text(format!("共 {} 个进程", s.process_count))
                .text_size(11.5)
                .text_color(dim(t));
        });

        // Column captions, aligned with the cells below.
        ui.row()
            .w_fill()
            .h(24.0)
            .items_center()
            .gap(ROW_GAP)
            .px(ROW_PAD)
            .children(|ui| {
                ui.text("#").text_size(10.5).text_color(dim(t)).w(COL_RANK);
                ui.text("进程").text_size(10.5).text_color(dim(t)).w_fill();
                ui.text("PID")
                    .text_size(10.5)
                    .text_color(dim(t))
                    .w(COL_PID)
                    .text_align(Align::End);
                ui.text("CPU")
                    .text_size(10.5)
                    .text_color(dim(t))
                    .w(COL_CPU)
                    .text_align(Align::End);
                ui.text("内存")
                    .text_size(10.5)
                    .text_color(dim(t))
                    .w(COL_MEM)
                    .text_align(Align::End);
            });

        ui.separator();

        if s.processes.is_empty() {
            ui.container(
                Style::row()
                    .w_fill()
                    .h_fill()
                    .items_center()
                    .justify_center(),
            )
            .children(|ui| {
                ui.text(if state.system_available {
                    "正在采集进程数据…"
                } else {
                    "无法读取系统信息（sysinfo 初始化失败）"
                })
                .text_size(12.0)
                .text_color(dim(t));
            });
        } else {
            for (index, process) in s.processes.iter().enumerate() {
                process_row(ui, t, index, process);
            }
        }
    });
}

fn process_row(ui: &mut Ui<'_>, t: &Theme, index: usize, process: &ProcInfo) {
    let cpu_color = if process.cpu >= 20.0 {
        accent_color(t, ROSE)
    } else if process.cpu >= 5.0 {
        accent_color(t, AMBER)
    } else {
        accent_color(t, BLUE)
    };
    let stripe = if index.is_multiple_of(2) {
        overlay(t, 0x04)
    } else {
        Color::hex(0x000000).alpha(0.0)
    };
    ui.container(
        Style::row()
            .w_fill()
            .h(38.0)
            .items_center()
            .gap(ROW_GAP)
            .px(ROW_PAD)
            .rounded(7.0)
            .bg(stripe),
    )
    .children(|ui| {
        ui.text(format!("{:02}", index + 1))
            .text_size(11.0)
            .text_color(dim(t))
            .w(COL_RANK)
            .mono();
        ui.text(&process.name)
            .text_size(13.0)
            .font_medium()
            .truncate()
            .w_fill();
        ui.text(format!("PID {}", process.pid))
            .text_size(11.5)
            .text_color(dim(t))
            .w(COL_PID)
            .text_align(Align::End)
            .mono();
        ui.text(format!("{:.1}%", process.cpu))
            .text_size(12.5)
            .font_semibold()
            .text_color(cpu_color)
            .w(COL_CPU)
            .text_align(Align::End);
        ui.text(format_bytes(process.mem))
            .text_size(12.5)
            .text_color(t.muted_foreground)
            .w(COL_MEM)
            .text_align(Align::End);
    });
}

// ---------------------------------------------------------------------------
// Footer: hint + pause / copy actions
// ---------------------------------------------------------------------------

fn footer(ui: &mut Ui<'_>, t: &Theme, state: ViewState, actions: &mut Actions) {
    ui.row()
        .w_fill()
        .h(34.0)
        .items_center()
        .gap(8.0)
        .children(|ui| {
            ui.icon(IconName::Info).size(12.0).text_color(dim(t));
            ui.text(if state.paused {
                "已暂停刷新 · 点击「继续」恢复实时采样"
            } else {
                "复制报告会导出当前指标与占用最高的进程"
            })
            .text_size(11.0)
            .text_color(dim(t))
            .truncate()
            .w_fill();
            ui.spacer();

            let pause_label = if state.paused { "继续" } else { "暂停" };
            let pause_icon = if state.paused {
                IconName::Play
            } else {
                IconName::Pause
            };
            if ui
                .button(pause_label)
                .icon(pause_icon)
                .outline()
                .small()
                .tooltip(if state.paused {
                    "继续刷新"
                } else {
                    "暂停刷新"
                })
                .clicked()
            {
                actions.toggle_pause = true;
            }

            let copy_label = if state.copied {
                "已复制报告"
            } else {
                "复制报告"
            };
            let copy_icon = if state.copied {
                IconName::ClipboardCheck
            } else {
                IconName::Copy
            };
            let copy = if state.copied {
                ui.button(copy_label).icon(copy_icon).small().outline()
            } else {
                ui.button(copy_label).icon(copy_icon).small().primary()
            };
            if copy.tooltip("复制当前快照（指标 + Top 进程）").clicked() {
                actions.copy_report = true;
            }
        });
}
