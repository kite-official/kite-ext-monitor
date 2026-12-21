//! CPUI rendering for the system monitor dashboard.
//!
//! The whole interface is rebuilt every frame (immediate mode), using the same
//! structure and palette as the original GPUI extension: one full-height
//! rounded panel containing a compact header (title + live status on the left,
//! pause / copy buttons on the right), four metric cards and a process table
//! that stretches to the bottom edge. Rendering only reads a [`Snapshot`];
//! clicks are returned as [`Actions`] so the plugin can update its own state
//! and call the host.

use cpui::accesskit::Role;
use cpui::{
    Align, Color, ColorStop, CursorIcon, Font, FontWeight, Gradient, GradientShape, Key, Rect,
    Response, Sizing, Style, Theme, Ui,
};

use crate::monitor::{ProcInfo, Snapshot, format_bytes, format_rate};

// Palette carried over from the GPUI dashboard.
const BLUE: u32 = 0x7C9CFF;
const VIOLET: u32 = 0xA78BFA;
const GREEN: u32 = 0x34D399;
const TEAL: u32 = 0x22D3EE;
const AMBER: u32 = 0xFBBF24;
const ROSE: u32 = 0xFB7185;

/// Dark-theme text colours used by the old dashboard.
const TEXT_PRIMARY: u32 = 0xF2F5FB;
const TEXT_MUTED: u32 = 0x8D96AD;
const TEXT_DIM: u32 = 0x5F6880;

/// The old panel sat on a subtly blue-black backdrop, slightly lighter at the
/// top than at the bottom. The GPUI host painted it; in CPUI the plugin draws
/// the panel itself with a close approximation of that gradient.
const PANEL_TOP: u32 = 0x111623;
const PANEL_BOTTOM: u32 = 0x0D111B;

// Light-theme counterparts. The old extension was dark-only; with CPUI the
// dashboard also has to stay readable on the light launcher backdrop.
const LIGHT_PRIMARY: u32 = 0x111827;
const LIGHT_MUTED: u32 = 0x475569;
const LIGHT_DIM: u32 = 0x64748B;
const LIGHT_PANEL: u32 = 0xFFFFFF;
const LIGHT_PANEL_BORDER: u32 = 0xDDE3EC;
const LIGHT_SURFACE: u32 = 0xF8FAFC;
const LIGHT_BORDER: u32 = 0xE2E8F0;
const LIGHT_TRACK: u32 = 0xE8EDF4;
const LIGHT_ROW_LINE: u32 = 0xEDF1F5;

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

    // The whole plugin area is one full-height rounded panel (the old host
    // painted this frame; CPUI plugins draw their own). Inside, the header,
    // the cards and the table are stacked with the original 11 px rhythm.
    let panel = Style::column()
        .fill()
        .p(14.0)
        .gap(11.0)
        .rounded(14.0)
        .border(1.0, panel_border(&t))
        .overflow_hidden();
    let panel = if t.is_dark() {
        panel.bg_gradient(Gradient::linear(
            180.0,
            Color::hex(PANEL_TOP),
            Color::hex(PANEL_BOTTOM),
        ))
    } else {
        panel.bg(Color::hex(LIGHT_PANEL))
    };

    ui.container(panel).children(|ui| {
        header(ui, &t, state, &mut actions);
        cards(ui, &t, snapshot);
        process_panel(ui, &t, snapshot, state);
    });

    actions
}

// ---------------------------------------------------------------------------
// Theme helpers
// ---------------------------------------------------------------------------

/// Builds a colour from a hex value and an 8-bit alpha.
fn alpha(hex: u32, a: u8) -> Color {
    Color::hex(hex).alpha(a as f32 / 255.0)
}

fn white(a: u8) -> Color {
    alpha(0xFFFFFF, a)
}

/// Primary text: the old `#F2F5FB` on dark, an ink tone on light.
fn primary(t: &Theme) -> Color {
    if t.is_dark() {
        Color::hex(TEXT_PRIMARY)
    } else {
        Color::hex(LIGHT_PRIMARY)
    }
}

/// Secondary text: the old `#8D96AD` on dark, slate on light.
fn muted(t: &Theme) -> Color {
    if t.is_dark() {
        Color::hex(TEXT_MUTED)
    } else {
        Color::hex(LIGHT_MUTED)
    }
}

/// Tertiary text: the old `#5F6880` on dark, a readable slate on light.
fn dim(t: &Theme) -> Color {
    if t.is_dark() {
        Color::hex(TEXT_DIM)
    } else {
        Color::hex(LIGHT_DIM)
    }
}

fn panel_border(t: &Theme) -> Color {
    if t.is_dark() {
        white(0x12)
    } else {
        Color::hex(LIGHT_PANEL_BORDER)
    }
}

/// Card / process-panel background: translucent white in the old dark theme.
fn surface(t: &Theme, alpha: u8) -> Color {
    if t.is_dark() {
        white(alpha)
    } else {
        Color::hex(LIGHT_SURFACE)
    }
}

fn surface_border(t: &Theme, alpha: u8) -> Color {
    if t.is_dark() {
        white(alpha)
    } else {
        Color::hex(LIGHT_BORDER)
    }
}

/// Progress-bar track: `white(0x12)` in the old dark theme.
fn track(t: &Theme) -> Color {
    if t.is_dark() {
        white(0x12)
    } else {
        Color::hex(LIGHT_TRACK)
    }
}

/// Hairline under each process row: `white(0x07)` in the old dark theme.
fn row_line(t: &Theme) -> Color {
    if t.is_dark() {
        white(0x07)
    } else {
        Color::hex(LIGHT_ROW_LINE)
    }
}

/// An accent colour that keeps enough contrast on the active theme: the old
/// bright accents on dark, the same hues deepened on light.
fn accent_color(t: &Theme, hex: u32) -> Color {
    let base = Color::hex(hex);
    if t.is_dark() {
        base
    } else {
        base.mix(Color::hex(0x0B1220), 0.36)
    }
}

// ---------------------------------------------------------------------------
// Header: title + live status on the left, pause / copy pills on the right
// ---------------------------------------------------------------------------

fn header(ui: &mut Ui<'_>, t: &Theme, state: ViewState, actions: &mut Actions) {
    let live = if state.paused {
        dim(t)
    } else {
        accent_color(t, GREEN)
    };

    ui.row()
        .w_fill()
        .h(28.0)
        .items_center()
        .gap(9.0)
        .children(|ui| {
            ui.text("系统监控")
                .text_size(15.0)
                .font_semibold()
                .text_color(primary(t));
            ui.container(Style::row().items_center().gap(5.0))
                .children(|ui| {
                    ui.container(Style::row().size(6.0, 6.0).rounded(3.0).bg(live));
                    ui.text(if state.paused {
                        "已暂停刷新"
                    } else {
                        "实时 · 每秒刷新"
                    })
                    .text_size(11.5)
                    .text_color(muted(t));
                });
            ui.spacer();

            let (pause_label, pause_tip) = if state.paused {
                ("继续", "继续刷新")
            } else {
                ("暂停", "暂停刷新")
            };
            if pill(ui, t, pause_label, 48.0, PillTone::Secondary, pause_tip) {
                actions.toggle_pause = true;
            }

            if state.copied {
                if pill(
                    ui,
                    t,
                    "已复制报告",
                    84.0,
                    PillTone::Success,
                    "已复制当前快照（指标 + Top 进程）",
                ) {
                    actions.copy_report = true;
                }
            } else if pill(
                ui,
                t,
                "复制报告",
                72.0,
                PillTone::Primary,
                "复制当前快照（指标 + Top 进程）",
            ) {
                actions.copy_report = true;
            }
        });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PillTone {
    /// Gray outline pill: 暂停 / 继续.
    Secondary,
    /// Blue tinted pill: 复制报告.
    Primary,
    /// Green tinted confirmation: 已复制报告.
    Success,
}

/// The old header buttons were 28 px tall pills with 12 px horizontal padding,
/// a 1 px border and no icons. CPUI's built-in buttons are rectangular, so the
/// pills are drawn on a focusable canvas; Enter / Space activate them exactly
/// like a built-in button, and a pointer click (or touch) does too.
fn pill(
    ui: &mut Ui<'_>,
    t: &Theme,
    label: &str,
    width: f32,
    tone: PillTone,
    tooltip: &str,
) -> bool {
    let dark = t.is_dark();
    // (background, border, text, hover background, hover text)
    let (bg, border, fg, hover_bg, hover_fg) = match (dark, tone) {
        (true, PillTone::Secondary) => {
            (white(0x0C), white(0x14), muted(t), white(0x18), primary(t))
        }
        (true, PillTone::Primary) => (
            alpha(BLUE, 0x22),
            alpha(BLUE, 0x44),
            Color::hex(BLUE),
            alpha(BLUE, 0x34),
            Color::hex(BLUE),
        ),
        (true, PillTone::Success) => (
            alpha(GREEN, 0x26),
            alpha(GREEN, 0x44),
            Color::hex(GREEN),
            alpha(GREEN, 0x32),
            Color::hex(GREEN),
        ),
        (false, PillTone::Secondary) => (
            Color::hex(0xF1F5F9),
            Color::hex(0xCBD5E1),
            Color::hex(LIGHT_MUTED),
            Color::hex(0xE2E8F0),
            Color::hex(0x0F172A),
        ),
        (false, PillTone::Primary) => (
            Color::hex(0xEEF2FF),
            Color::hex(0xB9C8FF),
            Color::hex(0x4F6FE0),
            Color::hex(0xE0E7FF),
            Color::hex(0x3B57C4),
        ),
        (false, PillTone::Success) => (
            Color::hex(0xECFDF5),
            Color::hex(0xA7F3D0),
            Color::hex(0x047857),
            Color::hex(0xD1FAE5),
            Color::hex(0x047857),
        ),
    };
    let font = Font::ui(12.0).weight(FontWeight::MEDIUM);

    let response: Response = ui
        .canvas(width, 28.0)
        .rounded(14.0)
        .aria_role(Role::Button)
        .aria_label(label)
        .keys(&[Key::Enter, Key::Space])
        .paint(move |p| {
            let (w, h) = p.size();
            // The canvas has no size on the very first frame; the next frame
            // redraws it once layout is known.
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let hovered = p.response().hovered();
            let pressed = p.response().pressed();
            let background = if hovered || pressed { hover_bg } else { bg };
            let foreground = if pressed {
                hover_fg.alpha(0.85)
            } else if hovered {
                hover_fg
            } else {
                fg
            };
            // A border-coloured pill with the fill inset by 1 px gives the
            // thin outline of the original buttons without a separate stroke.
            p.rounded(Rect::new(0.0, 0.0, w, h), h / 2.0, border);
            p.rounded(
                Rect::new(1.0, 1.0, (w - 2.0).max(0.0), (h - 2.0).max(0.0)),
                (h - 2.0) / 2.0,
                background,
            );
            let text_x = (w - p.measure(font, label)) / 2.0;
            p.text(font, (text_x, (h - 16.0) / 2.0), label, foreground);
        });

    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    ui.tooltip(&response, tooltip);
    response.clicked()
        || ui.key_pressed_on(&response, Key::Enter)
        || ui.key_pressed_on(&response, Key::Space)
}

// ---------------------------------------------------------------------------
// Metric cards
// ---------------------------------------------------------------------------

struct MetricCard {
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
    let network = card.percent.is_none();
    let value_size = if network { 22.0 } else { 26.0 };
    // GPUI and CPUI lay text out with slightly different line boxes. These
    // margins reproduce the old card rhythm: label at the top, the value with
    // its caption a little lower (the smaller network value sits 4 px below
    // the others), and the accent line hugging the bottom of the card.
    let stack_margin = if network { 13.0 } else { 8.0 };
    let stack_gap = if network { 7.0 } else { 5.0 };
    let value_line = if network { 31.0 } else { 35.0 };

    ui.container(
        Style::column()
            .w_fill()
            .h(106.0)
            .px(12.0)
            .py(11.0)
            .bg(surface(t, 0x08))
            .border(1.0, surface_border(t, 0x0D))
            .rounded(13.0)
            .overflow_hidden(),
    )
    .children(|ui| {
        // Label on the left, a small accent dot on the right (no icons, as in
        // the original dashboard).
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .mt(2.0)
            .children(|ui| {
                ui.text(card.label)
                    .text_size(11.5)
                    .font_medium()
                    .text_color(muted(t));
                ui.container(
                    Style::row()
                        .size(6.0, 6.0)
                        .rounded(3.0)
                        .bg(accent.alpha(0.8)),
                );
            });

        // Big value with its caption right underneath.
        ui.container(Style::column().mt(stack_margin).gap(stack_gap))
            .children(|ui| {
                ui.text(card.value)
                    .text_size(value_size)
                    .line_height(value_line)
                    .font_semibold()
                    .text_color(primary(t));
                ui.text(card.sub)
                    .text_size(11.0)
                    .line_height(13.0)
                    .text_color(dim(t))
                    .truncate()
                    .w_fill();
            });

        // Bottom accent line: a 5 px rounded track filled in proportion to the
        // usage, gradient from the first accent to the second.
        if let Some(percent) = card.percent {
            let fraction = (percent / 100.0).clamp(0.0, 1.0);
            let track_color = track(t);
            ui.canvas(Sizing::FILL, 5.0)
                .pointer_events_none()
                .paint(move |p| {
                    let (w, h) = p.size();
                    // The canvas has no size on the very first frame; nothing
                    // to draw then, the next frame redraws when the size is known.
                    if w <= 0.0 || h <= 0.0 {
                        return;
                    }
                    p.rounded(Rect::new(0.0, 0.0, w, h), h / 2.0, track_color);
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
// Process table: header + 6 rows with hairline separators, filling the panel
// ---------------------------------------------------------------------------

/// Column widths from the GPUI table (rank 18, PID 62, CPU 66, memory 78).
const COL_RANK: f32 = 18.0;
const COL_PID: f32 = 62.0;
const COL_CPU: f32 = 66.0;
const COL_MEM: f32 = 78.0;
const ROW_GAP: f32 = 10.0;

/// A row is 29 px tall in the old table: 28 px of content plus a 1 px hairline.
const ROW_CONTENT: f32 = 28.0;
const ROW_LINE: f32 = 1.0;

fn process_panel(ui: &mut Ui<'_>, t: &Theme, s: &Snapshot, state: ViewState) {
    ui.container(
        Style::column()
            .w_fill()
            .h_fill()
            .min_h(0.0)
            .px(12.0)
            .pt(13.0)
            .pb(10.0)
            .bg(surface(t, 0x07))
            .border(1.0, surface_border(t, 0x0B))
            .rounded(13.0)
            .overflow_hidden(),
    )
    .tabular_nums(true)
    .children(|ui| {
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .mb(4.0)
            .children(|ui| {
                ui.text("占用最高的进程")
                    .text_size(11.5)
                    .line_height(16.0)
                    .font_medium()
                    .text_color(dim(t));
                ui.text(format!("共 {} 个进程", s.process_count))
                    .text_size(11.5)
                    .line_height(16.0)
                    .text_color(dim(t));
            });

        // The GPUI table went straight from its panel heading to row 01: it
        // had no "# / 进程 / PID / CPU / 内存" caption row, so neither does
        // this one (the column widths below still match the old table).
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
            let last = s.processes.len() - 1;
            for (index, process) in s.processes.iter().enumerate() {
                process_row(ui, t, index, process, index == last);
            }
        }
    });
}

fn process_row(ui: &mut Ui<'_>, t: &Theme, index: usize, process: &ProcInfo, last: bool) {
    let cpu_color = if process.cpu >= 20.0 {
        accent_color(t, ROSE)
    } else if process.cpu >= 5.0 {
        accent_color(t, AMBER)
    } else {
        accent_color(t, BLUE)
    };

    ui.row()
        .w_fill()
        .h(ROW_CONTENT)
        .items_center()
        .gap(ROW_GAP)
        .children(|ui| {
            ui.text(format!("{:02}", index + 1))
                .text_size(11.0)
                .text_color(dim(t))
                .w(COL_RANK);
            ui.text(&process.name)
                .text_size(12.5)
                .font_medium()
                .text_color(primary(t))
                .truncate()
                .w_fill();
            ui.text(format!("PID {}", process.pid))
                .text_size(11.5)
                .text_color(dim(t))
                .w(COL_PID)
                .mono();
            ui.text(format!("{:.1}%", process.cpu))
                .text_size(12.5)
                .font_semibold()
                .text_color(cpu_color)
                .w(COL_CPU)
                .text_align(Align::End);
            ui.text(format_bytes(process.mem))
                .text_size(12.5)
                .text_color(muted(t))
                .w(COL_MEM)
                .text_align(Align::End);
        });

    // Every row but the last has a hairline along its bottom edge. The old
    // table had no zebra striping and no rounded row backgrounds.
    if !last {
        let line = row_line(t);
        ui.canvas(Sizing::FILL, ROW_LINE)
            .pointer_events_none()
            .paint(move |p| {
                let (w, h) = p.size();
                if w > 0.0 && h > 0.0 {
                    p.rect(Rect::new(0.0, 0.0, w, h), line);
                }
            });
    }
}
