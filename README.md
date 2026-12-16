# kite-ext-monitor

Kite 的**系统监控**扩展，原生 Rust + GPUI 实现，无 WebView；指标由 `sysinfo` 采集。

![系统监控截图](docs/screenshot.png)

## 扩展功能（关键字 `mon`）

输入 `mon`（或 `sysmon`、`monitor`、`系统监控`、`监控`、`性能`、`进程`、`jk`、`xtjk`、`jc`）回车进入：

- **实时仪表盘**：CPU（核数 + 全局占用）、内存、磁盘、网络上下行速率，每秒刷新；
- **进程列表**：占用最高的进程（名称、PID、CPU、内存）与进程总数；
- **暂停 / 继续**刷新；
- **复制报告**：把当前快照（各指标 + Top 进程）导出为文本并复制到剪贴板。

在扩展界面按 `Ctrl + D` 可分离为独立窗口。

## 安装

Kite 启动器**不内置任何扩展**，推荐在 Kite 的 **设置 → 扩展商店** 搜索 `kite-ext-monitor`（或「系统监控」）后点击「安装」，
扩展会被安装到 `%APPDATA%\Kite\extensions`。

也可以从本仓库的 [Releases](https://github.com/kite-official/kite-ext-monitor/releases) 下载最新的
`kite-ext-monitor-windows-x64.zip`，解压得到 `kite_ext_monitor.dll`，放到 `%APPDATA%\Kite\extensions`
（或 `kite.exe` 同级的 `extensions\` 目录、`kite.exe` 旁边）。

## 本地开发

扩展必须与启动器在同一个 Cargo 工作区、用同一工具链编译（框架会校验 ABI 版本）：

```powershell
git clone https://github.com/kite-official/kite
git clone https://github.com/kite-official/kite-ext-monitor kite/extensions/kite-ext-monitor
cd kite
cargo build -p kite-launcher -p kite-ext-monitor
# 运行 target\debug\kite.exe，本地构建的扩展 DLL 会被自动发现
```

## CI

`.github/workflows/release.yml` 调用 [kite-build-actions](https://github.com/kite-official/kite-build-actions)
的 `build-extension.yml`：检出 `kite_ref` 指定的 Kite 工作区，把本仓库拷入 `extensions/ext-under-test`，
用固定工具链 `1.100.0-x86_64-pc-windows-msvc` 运行测试并编译 `cdylib`，打包 `kite-ext-monitor-windows-x64.zip`；
推送 `v*` 标签时创建 GitHub Release 并附带该 zip。

## 许可

MIT
