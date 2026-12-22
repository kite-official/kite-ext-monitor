//! Kite 系统监控插件 —— 关键字 `mon `。
//!
//! 基于 `kite-sdk` 0.2（Kite 插件 ABI v1）与 CPUI 0.4.2 的立即模式插件：
//! 每次 `ui()` 调用都完整绘制一遍仪表盘：整高圆角面板内是标题与实时状态、
//! 右上角的「暂停/继续」「复制报告」按钮、四张指标卡，以及一直延伸到底部
//! 的进程表（与旧版 GPUI 布局一致）。指标由 `sysinfo` 在 UI 线程上按 1 秒
//! 间隔采样，不创建后台线程；采集与文本报告在 [`monitor`] 模块里，渲染在
//! [`view`] 模块里。

mod monitor;
mod view;

use std::time::{Duration, Instant};

use cpui::Ui;
use kite_sdk::{HostApi, Plugin, PluginCtx, export_plugin};

use monitor::{Collector, SAMPLE_INTERVAL, Snapshot};

/// 运行中每 250ms 请求一次重绘：采样每 1 秒发生一次，按钮和状态也能及时刷新。
const REPAINT_INTERVAL: Duration = Duration::from_millis(250);
/// 启动预热：前两次采样只间隔 250ms（之后恢复 1 秒），尽快拿到 CPU 与进程读数。
const WARMUP_SAMPLES: u32 = 2;
const WARMUP_SAMPLE_INTERVAL: Duration = Duration::from_millis(250);
/// 「已复制报告」按钮状态的持续时间。
const COPY_NOTICE: Duration = Duration::from_millis(2200);

/// 插件实例状态：进入关键字时创建，离开或隐藏时销毁。
pub struct MonitorPlugin {
    collector: Collector,
    snapshot: Snapshot,
    paused: bool,
    /// 已完成的采样次数（用于启动预热）。
    samples_taken: u32,
    last_sample: Instant,
    copied_at: Option<Instant>,
}

impl MonitorPlugin {
    fn should_sample(&self, now: Instant) -> bool {
        if self.paused {
            return false;
        }
        let interval = if self.samples_taken < WARMUP_SAMPLES {
            WARMUP_SAMPLE_INTERVAL
        } else {
            SAMPLE_INTERVAL
        };
        now.saturating_duration_since(self.last_sample) >= interval
    }

    fn sample(&mut self) {
        self.snapshot = self.collector.sample();
        self.last_sample = Instant::now();
        self.samples_taken = self.samples_taken.saturating_add(1);
    }

    fn copy_notice_active(&self, now: Instant) -> bool {
        self.copied_at
            .is_some_and(|at| now.saturating_duration_since(at) < COPY_NOTICE)
    }

    /// 清除过期的「已复制报告」提示。
    fn expire_copy_notice(&mut self, now: Instant) {
        if self.copied_at.is_some() && !self.copy_notice_active(now) {
            self.copied_at = None;
        }
    }

    /// 「暂停 / 继续」：切换标志；继续时立刻采样，不等下一个 1 秒节拍。
    fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.copied_at = None;
        if !self.paused {
            self.sample();
        }
    }

    /// 「复制报告」：把当前快照交给宿主剪贴板，并开始显示「已复制报告」。
    fn copy_report(&mut self, copy: impl FnOnce(&str)) {
        copy(&self.snapshot.report());
        self.copied_at = Some(Instant::now());
    }
}

impl Plugin for MonitorPlugin {
    const ID: &'static str = "kite.monitor";
    const NAME: &'static str = "系统监控";
    const KEYWORD: &'static str = "mon";
    const DESCRIPTION: &'static str = "实时查看 CPU、内存、磁盘、网络速率和占用最高的进程";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUTHOR: &'static str = "Kite";
    const ICON: &'static str = "Monitor";
    const ACCENT: u32 = 0x22D3EE;
    const HOMEPAGE: &'static str = "https://github.com/kite-official/kite-ext-monitor";
    fn new(_host: &HostApi) -> Self {
        let mut collector = Collector::new();
        // 预热计数器后立即取一份快照，首帧就有内存 / 磁盘 / 进程数据。
        let snapshot = collector.sample();
        Self {
            collector,
            snapshot,
            paused: false,
            samples_taken: 0,
            last_sample: Instant::now(),
            copied_at: None,
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx<'_>) {
        let now = Instant::now();
        self.expire_copy_notice(now);
        if self.should_sample(now) {
            self.sample();
        }

        let state = view::ViewState {
            paused: self.paused,
            copied: self.copy_notice_active(now),
            system_available: self.collector.system_available(),
        };
        let actions = view::draw(ui, &self.snapshot, state);

        if actions.toggle_pause {
            self.toggle_pause();
        }
        if actions.copy_report {
            // 宿主的 copy_text 会写入剪贴板并显示确认 toast。
            self.copy_report(|text| ctx.copy_text(text));
        }

        // 按钮点击后的状态变化（暂停/继续、已复制提示）需要下一帧才能看到。
        if actions.toggle_pause || actions.copy_report {
            ui.request_repaint_after(Duration::from_millis(16));
        }
        // 运行中保持 250ms 的重绘节拍；暂停时只在「已复制」提示需要消退时重绘。
        if !self.paused || self.copied_at.is_some() {
            ui.request_repaint_after(REPAINT_INTERVAL);
        }
    }
}

export_plugin!(MonitorPlugin);

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};

    use cpui::{App, Context, Key, Offscreen, Theme, Ui};
    use kite_sdk::FfiStr;

    fn empty_host() -> HostApi {
        HostApi {
            abi_version: kite_sdk::ABI_VERSION,
            cpui_version: FfiStr::empty(),
            host: std::ptr::null_mut(),
            copy_text: None,
            open_url: None,
            notify: None,
            set_query: None,
            close: None,
            hide: None,
        }
    }

    #[test]
    fn exported_abi_manifest_matches_the_plugin() {
        assert_eq!(crate::kite_plugin_abi_version(), 1);
        let cpui_version = unsafe { crate::kite_plugin_cpui_version().to_string() };
        assert_eq!(cpui_version, "0.4.2");

        let manifest = unsafe { &*crate::kite_plugin_manifest() };
        assert_eq!(manifest.abi_version, 1);
        let field = |value: FfiStr| unsafe { value.to_string() };
        assert_eq!(field(manifest.id), "kite.monitor");
        assert_eq!(field(manifest.name), "系统监控");
        assert_eq!(field(manifest.keyword), "mon");
        assert!(field(manifest.description).contains("CPU"));
        assert_eq!(field(manifest.version), "0.2.2");

        // Optional SDK 0.3 metadata export: author / icon / accent / homepage.
        let metadata = unsafe { &*crate::kite_plugin_metadata() };
        assert_eq!(metadata.abi_version, 1);
        assert_eq!(field(metadata.author), "Kite");
        assert_eq!(field(metadata.icon), "Monitor");
        assert_eq!(metadata.accent, 0x22D3EE);
        assert_eq!(
            field(metadata.homepage),
            "https://github.com/kite-official/kite-ext-monitor"
        );

        // The ABI requires a lowercase ASCII keyword without spaces.
        let keyword = field(manifest.keyword);
        assert!(!keyword.is_empty());
        assert!(keyword.chars().all(|c| c.is_ascii_lowercase()));
    }

    #[test]
    fn pause_stops_sampling_and_resume_samples_immediately() {
        let host = empty_host();
        let mut plugin = MonitorPlugin::new(&host);
        assert!(!plugin.paused);
        let before = plugin.samples_taken;

        plugin.toggle_pause();
        assert!(plugin.paused);
        assert_eq!(plugin.samples_taken, before, "pausing must not sample");
        let far_future = Instant::now() + Duration::from_secs(30);
        assert!(
            !plugin.should_sample(far_future),
            "a paused plugin never becomes due for sampling"
        );

        plugin.toggle_pause();
        assert!(!plugin.paused);
        assert_eq!(
            plugin.samples_taken,
            before + 1,
            "resuming takes a fresh sample right away"
        );
        // After the warm-up, samples are one second apart again.
        assert!(!plugin.should_sample(plugin.last_sample));
        assert!(plugin.should_sample(plugin.last_sample + SAMPLE_INTERVAL));
    }

    #[test]
    fn copy_report_sends_the_snapshot_and_expires_the_notice() {
        let host = empty_host();
        let mut plugin = MonitorPlugin::new(&host);
        let mut copied: Option<String> = None;
        plugin.copy_report(|text| copied = Some(text.to_string()));

        let report = copied.expect("copy_report must hand the report to the host");
        assert!(report.starts_with("Kite 系统监控快照"));
        assert!(report.contains("进程总数:"));
        assert_eq!(report, plugin.snapshot.report());

        let copied_at = plugin.copied_at.expect("notice starts on copy");
        assert!(plugin.copy_notice_active(copied_at));
        assert!(plugin.copy_notice_active(copied_at + Duration::from_millis(500)));
        assert!(!plugin.copy_notice_active(copied_at + COPY_NOTICE));
        plugin.expire_copy_notice(copied_at + COPY_NOTICE);
        assert!(plugin.copied_at.is_none(), "an expired notice is cleared");

        // Pausing hides a pending notice (as the GPUI dashboard did).
        plugin.copy_report(|_| {});
        assert!(plugin.copied_at.is_some());
        plugin.toggle_pause();
        assert!(plugin.copied_at.is_none());
    }

    /// Records the strings the plugin hands to the host's `copy_text` callback.
    #[derive(Default)]
    struct Recorder {
        copied: Mutex<Vec<String>>,
    }

    unsafe extern "C" fn record_copy(host: *mut c_void, ptr: *const u8, len: usize) {
        // SAFETY: the harness keeps the `Arc<Recorder>` alive for the plugin's
        // whole lifetime and the host only passes valid UTF-8 for this call.
        let recorder = unsafe { &*(host as *const Recorder) };
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        recorder
            .copied
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(bytes).into_owned());
    }

    /// Drives the real ABI entry points (`kite_plugin_create` / `render` /
    /// `destroy`) inside CPUI's offscreen target, the same way the launcher does.
    struct Harness {
        plugin: *mut c_void,
        recorder: Arc<Recorder>,
        _host: Box<HostApi>,
    }

    impl Harness {
        fn new() -> Self {
            let recorder = Arc::new(Recorder::default());
            let host = Box::new(HostApi {
                abi_version: kite_sdk::ABI_VERSION,
                cpui_version: FfiStr::from_static(kite_sdk::CPUI_VERSION),
                host: Arc::as_ptr(&recorder) as *mut c_void,
                copy_text: Some(record_copy),
                open_url: None,
                notify: None,
                set_query: None,
                close: None,
                hide: None,
            });
            let plugin = unsafe { kite_sdk::__private::create::<MonitorPlugin>(&*host) };
            assert!(!plugin.is_null(), "kite_plugin_create must succeed");
            Self {
                plugin,
                recorder,
                _host: host,
            }
        }
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            unsafe { kite_sdk::__private::destroy::<MonitorPlugin>(self.plugin) };
        }
    }

    impl App for Harness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            // 732 × 558 is the content region the launcher gives the plugin at
            // 780 × 684; the same content also fits the 920 × 680 detached window.
            let query = b"";
            let code = unsafe {
                kite_sdk::__private::render::<MonitorPlugin>(
                    self.plugin,
                    ui as *mut Ui<'_> as *mut c_void,
                    query.as_ptr(),
                    query.len(),
                )
            };
            assert_eq!(code, 0, "kite_plugin_render must report success");
        }
    }

    #[test]
    fn offscreen_keyboard_drives_the_header_buttons_through_the_abi() {
        let mut harness = Harness::new();
        let mut target = Offscreen::new(732.0, 558.0, 1.0).expect("offscreen target");
        let mut ctx = Context::new(Theme::dark());
        for _ in 0..3 {
            ctx.frame(&mut target, &mut harness);
        }
        assert!(harness.recorder.copied.lock().unwrap().is_empty());

        // Focus order in the header: "暂停" first, "复制报告" second.
        for _ in 0..2 {
            ctx.input.push_key(Key::Tab);
            ctx.frame(&mut target, &mut harness);
        }
        ctx.input.push_key(Key::Enter);
        for _ in 0..3 {
            ctx.frame(&mut target, &mut harness);
        }

        let copied = harness.recorder.copied.lock().unwrap().clone();
        assert_eq!(copied.len(), 1, "Enter on 复制报告 must copy exactly once");
        assert!(copied[0].starts_with("Kite 系统监控快照"), "{}", copied[0]);
        assert!(copied[0].contains("占用最高的进程:"), "{}", copied[0]);

        // The first button toggles pause: Tab back to it and press Enter; the
        // copy button must not fire again and rendering keeps working.
        ctx.input.push_key(Key::Tab);
        ctx.frame(&mut target, &mut harness);
        ctx.input.push_key(Key::Enter);
        for _ in 0..3 {
            ctx.frame(&mut target, &mut harness);
        }
        assert_eq!(harness.recorder.copied.lock().unwrap().len(), 1);
    }
}
