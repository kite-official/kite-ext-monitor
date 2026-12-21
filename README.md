# kite-ext-monitor

Kite 的**系统监控**插件 —— **Rust + CPUI 纯 CPU 立即模式渲染（kite-sdk 0.2 / 插件 ABI v1）**，无 WebView、无 GPU；指标由 `sysinfo` 采集。当前版本 **0.2.1**，面向 Kite v0.4.0。

![系统监控截图](docs/screenshot.png)

## 功能（关键字 `mon`）

在 Kite 搜索框输入 `mon`（关键字后面输入的内容会被忽略），按 **Enter** 或点击搜索结果进入；仅输入关键字不会自动进入。进入后宿主只保留顶部的扩展标签头（名称、关键字、`×`、`Esc` 返回搜索、设置），**没有宿主搜索参数输入行**：按 `Esc` 或点击标签头的 `×` 返回搜索，按 `Ctrl+D` 由宿主分离为独立窗口（标题栏下直接是插件界面，没有搜索框）。

- **实时仪表盘**：CPU（核数 + 全局占用）、内存、磁盘、网络上下行速率，每 1 秒刷新；
- **进程列表**：按 CPU（其次内存）排序的占用最高进程（最多 6 个，含名称、PID、CPU、内存），以及进程总数；
- **暂停 / 继续**：暂停后保留当前快照并停止采样，继续时立即重新采样；
- **复制报告**：把当前快照（各指标 + Top 进程）导出为文本并复制到剪贴板（宿主会显示确认 toast）。

界面沿用旧版 GPUI 仪表盘的布局与配色：整高圆角面板内，顶部是「系统监控」标题、实时状态与**右上角**的「暂停」「复制报告」按钮；中间一行四张指标卡（CPU / 内存 / 磁盘 / 网络，标签、强调点、数值、说明与底部细强调线）；下方进程表（序号、进程名、PID、CPU、内存，行间细分隔线）一直延伸到面板底部，没有底部说明行或底部按钮。

> **关键字说明**：插件 ABI v1 每个插件只有一个 `KEYWORD`，本插件为 `mon`。旧版 GPUI 扩展的多关键字（`sysmon`、`monitor`、`系统监控`、`监控`、`性能`、`进程`、`jk`、`xtjk`、`jc`）不再支持；请只输入 `mon`，再按 Enter 或点击结果进入。

## 兼容性与安装

- **宿主**：Kite **v0.4.0** 及以上（Windows x64 MSVC）；
- **依赖与 ABI**：`kite-sdk` 0.2（Kite 插件 ABI v1：`Plugin` trait + `export_plugin!`，DLL 导出 `kite_plugin_abi_version` / `kite_plugin_cpui_version` / `kite_plugin_manifest` / `kite_plugin_create` / `kite_plugin_render` / `kite_plugin_destroy`）、`cpui = "=0.4.2"`（必须与宿主精确一致）；
- **当前版本**：**0.2.1**。旧版 GPUI 扩展 DLL（只导出 `kite_extension_entry_v1`）无法加载，请使用本仓库 **0.2.x** 的 DLL。

1. 从本仓库的 [Releases](https://github.com/kite-official/kite-ext-monitor/releases) 下载 **v0.2.1**（或更新的 0.2.x）的 `kite-ext-monitor-windows-x64.zip`，解压得到 `kite_ext_monitor.dll`；`v0.1.x` 是旧版 GPUI 协议包，不能在 Kite v0.4.0 中加载；
2. 把 DLL 放到 `%APPDATA%\Kite\extensions\`（或 `kite.exe` 同级的 `extensions\` 目录），或者设置环境变量 `KITE_PLUGIN_DIR` 指向 DLL 所在目录（设置后**只**扫描该目录，适合本地开发）；
3. 重启 Kite，在 **设置 → 扩展管理** 中确认「系统监控 0.2.1」已加载，然后在搜索框输入 `mon`，按 **Enter** 或点击搜索结果进入。

> 扩展商店中的上架包由各仓库的 Release 发布。如果商店里的仍是旧 GPUI 包，Kite v0.4.0 会提示协议不兼容并拒绝加载，请按上面的步骤手动安装新版 DLL。

## 本地开发

本仓库是独立的 Cargo crate，直接以兄弟目录引用 Kite 源码里的 SDK，**不需要**把扩展拷进 Kite 工作区：

```powershell
git clone https://github.com/kite-official/kite
git clone https://github.com/kite-official/kite-ext-monitor
cd kite-ext-monitor
cargo test --target-dir target
cargo build --release --target-dir target
# 产物：target\release\kite_ext_monitor.dll
```

依赖要求（必须与宿主一致）：`cpui = "=0.4.2"`、`kite-sdk 0.2`（ABI v1，`Cargo.toml` 里是 `../kite/crates/kite-sdk`）；Rust 2024 edition，建议使用与 Kite CI 相同的工具链（`1.100.0-x86_64-pc-windows-msvc`）。

### 离屏预览

先用 Kite 仓库构建离屏预览器（`cargo build --release -p kite-launcher --bin kite-preview`，下文以 `kite-preview` 代表生成的 `kite-preview.exe`），它会在不打开窗口的情况下渲染真实宿主界面：

```powershell
$w = "$env:TEMP\kite-monitor-preview"
New-Item -ItemType Directory -Force "$w\plugins", "$w\data" | Out-Null
Copy-Item target\release\kite_ext_monitor.dll "$w\plugins\"
$env:KITE_DATA_DIR = "$w\data"
$env:KITE_PLUGIN_DIR = "$w\plugins"
kite-preview "$w\shot.bmp" --ext-keyword mon --frames 4
```

stdout 出现 `plugin: 系统监控 (mon) v0.2.1` 即加载成功（没有 `plugin error`）；加上 `--light` 可预览浅色主题。把 BMP 转为 PNG 即可查看。

## 实现说明

| 文件 | 内容 |
| --- | --- |
| `src/lib.rs` | `MonitorPlugin`（`Plugin` trait）与 `export_plugin!`；1 秒采样节拍、暂停/继续、复制报告、启动预热；以及离屏渲染 + 键盘触发按钮的 ABI 测试 |
| `src/monitor.rs` | `sysinfo` 采集（`Collector`）、`Snapshot`、排序与格式化、文本报告；纯逻辑单元测试 |
| `src/view.rs` | CPUI 立即模式界面：整高圆角面板、标题 + 实时状态、右上角胶囊按钮（暂停/继续、复制报告/已复制报告）、四张指标卡（标签、强调点、数值、说明、底部比例强调线）、延伸到底部的进程表（行间细分隔线） |

- **没有后台线程**：`new()` 里预热计数器并取首帧快照；之后每次 `ui()` 在运行时调用 `ui.request_repaint_after(250ms)` 请求重绘，按 1 秒间隔采样（启动前两次为 250ms 预热）。暂停时停止采样与定时重绘，继续时立即采样。
- **进程 CPU**：`sysinfo` 的进程 CPU 需要至少 200ms 的刷新间隔；在第一个实测差值可用之前，用「累计 CPU 时间 / 运行时间」的均值（与 sysinfo 首个差值同义）填充进程列表，之后切换到实测值。
- **主题**：深色主题沿用旧版配色（文字 `#F2F5FB` / `#8D96AD` / `#5F6880`，蓝紫、绿青、琥珀玫红、青绿四组强调色，约 `#111623 → #0D111B` 的蓝黑面板底，卡片与进程面板为半透明白叠加、行间隔线为 `white(0x07)`）；浅色主题使用白底深字和加深后的强调色，保证可读性、布局不破。
- **导出符号**（`export_plugin!` 生成，ABI = 1，CPUI = `0.4.2`）：`kite_plugin_abi_version`、`kite_plugin_cpui_version`、`kite_plugin_manifest`、`kite_plugin_create`、`kite_plugin_render`、`kite_plugin_destroy`。
- 不读取 `ctx.query()`；`mon` 后面输入的内容不会影响仪表盘。

## 与旧版的差异与已知限制

- ABI v1 下只注册一个关键字 `mon`（旧版多关键字别名见上）；界面按旧版 GPUI 仪表盘还原，底层改为 CPUI 纯 CPU 即时渲染。
- 采样节拍固定为 1 秒，进程表只读且最多显示占用最高的 6 个进程；
- 不提供历史曲线、进程搜索 / 排序切换或结束进程操作。

## CI 与发布

`.github/workflows/release.yml` 是自包含工作流：在 `windows-latest` 上固定 `RUSTUP_TOOLCHAIN=1.100.0-x86_64-pc-windows-msvc`，把 Kite 检出到兄弟目录 `kite/`、本仓库检出到 `extension/`，在 `extension/` 里执行 `cargo test --release`、`cargo build --release`，把 `kite_ext_monitor.dll` 打包为 `kite-ext-monitor-windows-x64.zip` 并上传工件。

- 推送 `main`、PR 或手动 `workflow_dispatch` 会运行测试 / 构建并上传 zip artifact；
- 推送 `v*` 标签时额外创建 / 更新 GitHub Release 并附带该 zip；
- workflow 里 Kite 的 `ref` 目前指向 `main`（ABI v1 的 `kite-sdk` 0.2 先落在 main 上）；Kite `v0.4.0` 打标签后建议把它改为该标签。

## 相关链接

- Kite 官网：<https://kite-official.github.io/>
- 扩展开发指南（GUIDE）：<https://kite-official.github.io/GUIDE.md>
- Kite 主仓库：<https://github.com/kite-official/kite>
- 本仓库 Releases：<https://github.com/kite-official/kite-ext-monitor/releases>

## 许可

MIT
