<div align="center">

# escrcpy-rs

**纯 Rust + Apple Liquid Glass 视觉体系打造的轻量级高性能 Android 投屏、多机群控、自动化与 MCP/AI 工作台**

[![Release](https://img.shields.io/github/v/release/Jakliuyuy/escrcpy-rs?style=flat-square&color=007AFF)](https://github.com/Jakliuyuy/escrcpy-rs/releases/latest)
[![Windows CI](https://img.shields.io/github/actions/workflow/status/Jakliuyuy/escrcpy-rs/release-windows.yml?style=flat-square&label=Windows%20x64%20CI)](https://github.com/Jakliuyuy/escrcpy-rs/actions/workflows/release-windows.yml)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B%20(Edition%202024)-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![GUI](https://img.shields.io/badge/GUI-Iced%200.14%20(wgpu)-4A90E2?style=flat-square)](https://iced.rs/)
[![Scrcpy](https://img.shields.io/badge/scrcpy-v5.0.1%20(SDL3%20%2B%20D3D11VA)-34C759?style=flat-square)](https://github.com/Genymobile/scrcpy)
[![License](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](LICENSE)

**简体中文** | [English](README_EN.md)

</div>

---

## 目录

- [项目简介与架构优势](#项目简介与架构优势)
- [下载与安装（Windows x64）](#下载与安装windows-x64)
- [核心功能全景（13 大模块）](#核心功能全景13-大模块)
- [Apple Liquid Glass 视觉体系](#apple-liquid-glass-视觉体系)
- [系统架构与 Workspace 结构](#系统架构与-workspace-结构)
- [MCP Server 与 Copilot AI 接入指南](#mcp-server-与-copilot-ai-接入指南)
- [配置目录、便携模式与持久化](#配置目录便携模式与持久化)
- [从源码构建、测试与真机/模拟器联调](#从源码构建测试与真机模拟器联调)
- [自动化 CI/CD 打包与发布](#自动化-cicd-打包与发布)
- [常见问题（FAQ）](#常见问题faq)
- [致谢与开源许可](#致谢与开源许可)

---

## 项目简介与架构优势

`escrcpy-rs` 是一款参考 [`viarotel-org/escrcpy`](https://github.com/viarotel-org/escrcpy) 并从零以 **纯 Rust** 重构的桌面端 Android 控制工作台。项目摒弃了 Electron / Node.js / Chromium 多进程开销，基于 **Iced 0.14 (`wgpu` + `tokio`)** 构建原生 GUI，同时完整覆盖开源版与进阶工作台能力，并严格遵循 **Apple Liquid Glass (macOS 26/27 HIG)** 两层视觉设计规范。

### 为什么选择 `escrcpy-rs`？

| 维度 | 传统 Electron 方案 | `escrcpy-rs` 纯 Rust 架构 |
|---|---|---|
| **运行时依赖** | 捆绑 Chromium + Node.js（进程多、内存高） | 单一原生可执行文件，零 WebView / Node.js 依赖 |
| **安装包体积** | 通常 100–130+ MB | **NSIS 安装包仅 ~18.0 MiB** / **绿色便携包 ~25.9 MiB**（已含 `scrcpy v5.0.1` + `adb 37.0.1` + `gnirehtet v2.5.1`） |
| **视频硬解渲染** | 调用外部或内嵌解码器 | **100% 复用官方 `scrcpy v5.0.1`**（SDL3 + FFmpeg 9 + D3D11VA / VA-API / VideoToolbox 硬件零拷贝解码） |
| **ADB 通信机制** | 频繁拉起子进程或轮询 | **纯 Rust 直连 `127.0.0.1:5037` TCP 协议**，`host:track-devices-l` 零轮询事件流 + `sync:` 64 KiB 分片高速传输 |
| **群控与键位延迟** | 依赖 `adb shell input`（150–400ms 且无多点） | **混合双轨**：Rust 直连官方 `scrcpy-server` 纯控制通道（`video=false audio=false control=true`），**<5ms 多点触控注入** |
| **图像识别自动化** | 常需捆绑 ~80MB OpenCV C++ | **纯 Rust 2x 金字塔积分图 NCC 模板匹配** + `quick-xml` `uiautomator` 控件树，零 C++ 依赖 |
| **AI / MCP 集成** | 需独立 Node/Python 桥接服务 | **原生 Rust 双模**：内置 JSON-RPC 2.0 MCP Server（`stdio` + 本地 HTTP/SSE）+ 应用内多模型 Copilot 面板 |
| **视觉与无障碍** | 常见全局磨砂导致层次混乱 | 严格双层 **Apple Liquid Glass**（内容层实底卡片 + 功能层自定义 WGSL 边缘折射玻璃），完整深浅色与无障碍降级 |

---

## 下载与安装（Windows x64）

前往 [**GitHub Releases**](https://github.com/Jakliuyuy/escrcpy-rs/releases/latest) 下载最新 Windows x64 发行版（所有外部运行时均在 CI 中按上游官方 `SHA256SUMS.txt` 严格校验后打包，开箱即用）：

| 发行形式 | 文件名 | 大小 (`v0.1.0`) | 适用场景与特性 |
|---|---|---|---|
| **NSIS 安装版** | `escrcpy-rs-setup-x64.exe` | ~18.0 MiB | 标准向导安装、自动注册开始菜单/桌面快捷方式与卸载项，配置存入 `%APPDATA%\escrcpy-rs\` |
| **绿色便携版** | `escrcpy-rs-portable-x64.zip` | ~25.9 MiB | 解压即用、免注册表写入，内置 `.portable` 标记文件，所有配置/日志/键位/工作流存入同级 `./data/` |
| **校验清单** | `SHA256SUMS.txt` | 187 B | 官方发布的双包 SHA-256 校验值 |

### 校验下载文件完整性（Windows PowerShell）

```powershell
# 核对下载的安装包或便携包 SHA-256 是否与 SHA256SUMS.txt 一致
Get-FileHash .\escrcpy-rs-setup-x64.exe -Algorithm SHA256
Get-FileHash .\escrcpy-rs-portable-x64.zip -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

> **内置运行时版本（CI SHA-256 校验）**：
> - `scrcpy-win64-v5.0.1.zip`（含 `scrcpy.exe`、`scrcpy-server`、`adb.exe 37.0.1`、SDL3 与 FFmpeg DLL）
> - `gnirehtet-rust-win64-v2.5.1.zip`（含 Rust 原生 `gnirehtet.exe` 与 `gnirehtet.apk`）

---

## 核心功能全景（13 大模块）

### 1. 设备管理、无线配对与 mDNS 自动发现 (`escrcpy-adb`)
- **智能复用 ADB 守护进程**：Rust 客户端直接通过 TCP 连接 `127.0.0.1:5037`；当本机尚未启动 ADB 时自动拉起内置 `adb.exe`，**绝不强杀 Android Studio 等既有 ADB 会话**；支持在设置中自定义主机/端口、ADB 路径与一键重启。
- **零轮询设备监听**：基于 `host:track-devices-l` 长连接实时推送设备上下线与状态变更，自动拉取型号、Android 版本、屏幕分辨率、电量与自定义设备备注。
- **全套无线连接能力**：支持一键 USB 转 TCP/IP、手动 `IP:Port` 历史快连、**Android 11+ 无线调试配对码与二维码扫码配对**（标准 `WIFI:T:ADB;S:...;P:...;;`），以及**双源 mDNS 自动发现**（Rust 原生 `mdns-sd` + `adb mdns services` 合并，规避 Windows 防火墙拦截）。

### 2. 全量 `scrcpy v5.0.1` 参数引擎 (`escrcpy-config` + `escrcpy-scrcpy`)
- 完整覆盖 **9 大偏好分组**：常规（Common）、视频（Video，含 `--hwdec=auto/d3d11va/vaapi/videotoolbox`）、音频（Audio）、窗口（Window）、设备（Device）、输入（Input）、录屏（Record）、摄像头（Camera）、启动与虚拟屏（Launch & Virtual Display）及 OTG 模式。
- **全局 + 单设备三态覆写**：每项设备独立参数支持 `Inherit（继承全局）` / `Override On/Value（强制开启或指定值）` / `Override Off（显式关闭）`，互不干扰。
- 支持自定义附加参数（`scrcpy_append` / `gnirehtet_append`）、配置自动持久化、JSON 导出/导入与一键恢复默认。

### 3. 贴边悬浮控制栏 (`escrcpy-platform` + `escrcpy-app`)
- 以独立无边框透明置顶的 **Clear Glass 液态玻璃胶囊窗口** 运行。
- Windows 端通过原生 `SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE)` 零轮询追踪 `scrcpy.exe` 窗口位置与大小，支持 **PerMonitorV2 高 DPI 多屏换算**与**窗口边缘自动隐藏**。
- 内置 19 项可拖拽排序快捷动作：切换应用、主页、返回、启动应用、息屏控制、通知中心、电源、旋转屏幕、音量加/减/静音、截图、重启、安装 APK、文件管理、终端、Gnirehtet、群控开关、键位映射。

### 4. 可选嵌入式投屏窗口 (`escrcpy-platform`)
- 开启嵌入式模式后，自动以 `--window-borderless` 启动官方 `scrcpy.exe`，在 Windows 端利用原生 Win32 `SetParent` + `WS_CHILD` + `WS_CLIPCHILDREN` 将其精确嵌入主工作台预览区域。
- 在获得一体化工作台布局的同时，**100% 保留官方 SDL3 + D3D11VA 零拷贝硬解**；支持随时一键弹出为独立窗口或嵌回工作台，非 Windows 平台自动回退为并排停靠模式。

### 5. 实时多机群控（输入广播）(`escrcpy-scrcpy`)
- Rust 直接与每台从机的官方 `scrcpy-server` 建立纯控制 TCP 通道（`video=false audio=false control=true`），完整编解码全部 23 种控制消息与 3 种设备消息。
- 监听主控机输入事件，按每台从机的**真实分辨率、宽高比与当前旋转角度自动归一化坐标**，经 `tokio` 并发扇出 `INJECT_TOUCH_EVENT`、`INJECT_KEYCODE`、`SET_CLIPBOARD`，实现 **<5ms 级低延迟同步控机**。

### 6. 游戏键位映射与透明 HUD 浮层 (`escrcpy-scrcpy` + `escrcpy-app`)
- 透明置顶 HUD 浮层与 `scrcpy` 窗口实时对齐，支持**编辑态（拖拽摆放节点）**与**运行态（`WS_EX_TRANSPARENT` 点击穿透 + `WH_KEYBOARD_LL`/`WH_MOUSE_LL` 低级输入钩子）**无缝切换。
- 支持 5 种映射节点（JSON 方案持久化至 `keymaps/`）：
  - `tap`：单键点击
  - `joystick_wasd`：WASD 八向虚拟摇杆（平滑方向向量插值）
  - `swipe`：自定义起止点与时长滑动
  - `camera_look`：鼠标视角控制（支持热键开关锁定）
  - `macro`：复合宏序列（`Tap` / `Swipe` / `WaitMs` / `Keycode`）
- 内置 **10 槽位确定性 `PointerAllocator`（`pointer_id` `100..=109`）**，避免摇杆长按与技能点击并发时发生多点触控 ID 冲突或断触，松键时保证补发 `ACTION_UP`。

### 7. 高速 `sync:` 双向文件管理器 (`escrcpy-adb`)
- 纯 Rust 实现 ADB `sync:` 二进制协议（`LIST` / `STAT` / `SEND` / `RECV`），采用 **64 KiB 分片流式传输**，大文件传输保持恒定低内存，支持实时进度与 `CancellationToken` 中断取消。
- 支持目录浏览、路径导航、快捷目录（`/sdcard/DCIM`、`/sdcard/Download` 等）、上传/下载、新建文件夹、重命名、移动与删除。

### 8. App 管理与独立虚拟屏启动 (`escrcpy-adb` + `escrcpy-scrcpy`)
- 一键列出设备已安装应用（区分用户应用 / 系统应用，支持关键字筛选），支持批量安装 APK、卸载、强行停止、提取 APK 到本地。
- 支持直接调用 `scrcpy v5.0.1` 的 `--new-display --start-app` 在独立虚拟屏中运行指定 App，并可一键创建 Windows `.lnk`（或 Linux `.desktop`）桌面快捷方式直达单个应用。

### 9. 可视化多机网格排布与批量操作 (`escrcpy-app` + `escrcpy-automation`)
- 内置 Iced Canvas 可视化多机窗口布局编辑器，支持在多显示器工作区内拖拽/调整各设备窗口大小与一键网格自动排布，保存后自动转换为每台设备的 `--window-x/y/width/height`。
- 支持多机并发批量投屏、批量截图、批量安装 APK、批量推送文件与批量执行工作流（受可配置的 `concurrency_limit` 并发上限保护）。

### 10. 内置 ADB 交互终端 (`escrcpy-adb` + `escrcpy-app`)
- 原生对接 ADB `shell,v2` / `shell:` 流式字节通道，内置轻量滚动终端视图、命令历史、常用快捷命令模板与日志导出，采用定长环形缓冲防止高频 `logcat` 刷屏拖慢界面。

### 11. Gnirehtet 反向共享网络 (`escrcpy-scrcpy`)
- 内置托管官方 Rust 版 `gnirehtet.exe` (`v2.5.1`) 与 `gnirehtet.apk`，支持单机一键启停反向供网（让手机通过 USB 共享电脑网络），实时监控 relay 守护进程状态。

### 12. 纯 Rust 自动化工作流与定时任务 (`escrcpy-automation`)
- 完整支持 **14 种步骤原语**（JSON 持久化至 `workflows/`，支持魔法变量与 CSV 批量参数注入）：
  - 基础交互：`Tap`、`Swipe`、`Keycode`、`TextInput`、`Wait`
  - 系统与应用：`Shell`、`LaunchApp`、`ForceStopApp`、`InstallApk`、`Screenshot`、`Record`
  - 条件与流程控制：
    - `UiAutomatorFind`：基于 `quick-xml` 解析 `uiautomator` 控件树，按文本 / resource-id / class / content-desc 条件分支（`on_found` / `on_missing`）
    - `ImageTemplateMatch`：**纯 Rust 2x 金字塔积分图归一化互相关（NCC）图像模板匹配**（支持 ROI 裁剪、相似度阈值、自动点击匹配点与双分支，零 OpenCV 依赖）
    - `Loop`：定次循环嵌套
- 内置标准 **Cron 定时调度器**（`cron` crate）与并发批量运行器，支持多设备同时执行与单步实时进度回报。

### 13. 双模原生 MCP Server 与内置 Copilot AI 助手 (`escrcpy-mcp`)
- **对外标准 MCP Server**：原生 Rust 实现 JSON-RPC 2.0，同时支持 `--mcp-stdio` 无头标准输入输出模式与本地 HTTP/SSE 服务（默认 `127.0.0.1:27190`，含 `Host` / `Origin` 白名单校验防 DNS 重绑定攻击）。
- **应用内 Copilot 多模型对话面板**：支持配置多个自定义 **OpenAI 兼容（含 DeepSeek / 中转站等）**、**Anthropic**、**本地 Ollama** 服务商，复用同一套 21 工具注册表实现自然语言看图/读控件树自动操控设备。
- **三级 Fail-Closed 安全权限门禁**：默认最保守的 `ReadOnly`，高危工具支持执行前二次确认（详阅 [MCP Server 与 Copilot AI 接入指南](#mcp-server-与-copilot-ai-接入指南)）。

---

## Apple Liquid Glass 视觉体系

界面基于 `Iced 0.14` + `wgpu` 从零实现 Apple macOS 26/27 HIG 液态玻璃语言，核心视觉约束如下：

1. **严格两层架构分离**：
   - **内容层（零玻璃）**：所有设备卡片、参数表、文件表格、日志与聊天正文全部落在高对比实底分组表面上——浅色模式采用 Grouped 灰底 `#F2F2F7` + 纯白卡片 `#FFFFFF`；深色模式采用 Base `#111216` + 抬升炭灰卡片 `#1C1D22`（拒绝纯黑扁平色块）。
   - **功能层（真液态玻璃）**：无边框标题栏、通栏侧边栏、贴边悬浮控制栏与 HUD 工具栏由自研着色器 [`crates/escrcpy-app/src/shaders/liquid_glass.wgsl`](crates/escrcpy-app/src/shaders/liquid_glass.wgsl) 驱动，实现**背景模糊 + SDF 边缘折射位移 + `135°` 方向高光边框（Rim Light）**，Clear Glass 变体自动叠加 35% 暗色遮罩保证符号 ≥4.5:1 对比度。
2. **克制排版与材质细节**：
   - 内置 OFL 开源 **`Inter` v4.1**（Regular / Medium / Semibold / Bold，禁用 Thin/Light 字重）搭配 `cosmic-text` 自动回退系统 CJK 字体（Windows `Microsoft YaHei UI` / macOS `PingFang SC` / Linux `Noto Sans CJK`）。
   - 主窗口采用确定性应用内环境光底图（跨 Win10 / Win11 / macOS / Linux 无闪烁），同时在设置中提供 **Win11 原生 DWM Mica / Acrylic 穿透材质**可选开关。
3. **双语、深浅色与完整无障碍降级**：
   - 实时切换 **简体中文 / English** 与 **浅色 / 深色 / 跟随系统**主题。
   - 独立支持 **减弱透明度（Reduce Transparency）**、**减弱动态效果（Reduce Motion）** 与 **增强对比度（Increase Contrast）**，关闭透明时自动切换为高对比实底材质。

---

## 系统架构与 Workspace 结构

```mermaid
flowchart TD
    subgraph UI["escrcpy-app (Iced 0.14 Multi-Window Daemon + wgpu)"]
        MainWin["主工作台窗口 (Liquid Glass Chrome + 实底内容卡片)"]
        FloatBar["贴边悬浮控制栏 (无边框透明 Clear Glass 胶囊窗)"]
        KeyOverlay["游戏键位透明 HUD 浮层 (编辑态 / 点击穿透运行态)"]
        Shader["liquid_glass.wgsl (模糊 + SDF 边缘折射 + 135° 高光边)"]
    end

    subgraph Core["Rust 异步核心层 (Tokio Workspace)"]
        Config["escrcpy-config (9 大类参数 / 三态覆写 / 便携探测 / i18n)"]
        ADB["escrcpy-adb (127.0.0.1:5037 TCP / track-devices-l / sync / shell,v2 / pair / mDNS)"]
        ScrcpyMgr["escrcpy-scrcpy (v5.0.1 CLI / scrcpy-server 纯控制通道 / 群控 / 键位 / Gnirehtet)"]
        Platform["escrcpy-platform (Win32 SetWinEventHook / SetParent / DPI / Hooks / Mica / 托盘)"]
        AutoEng["escrcpy-automation (14 种步骤 / uiautomator / 积分图 NCC 匹配 / Cron / 批处理)"]
        McpAI["escrcpy-mcp (21 工具注册表 / 3 级权限 / MCP stdio & SSE / Copilot 客户端)"]
    end

    subgraph Bin["SHA-256 校验内置运行时"]
        ScrcpyBin["scrcpy.exe v5.0.1 (SDL3 + D3D11VA) + scrcpy-server"]
        AdbBin["adb.exe 37.0.1"]
        GnirehtetBin["gnirehtet.exe v2.5.1 + gnirehtet.apk"]
    end

    MainWin --> Core
    FloatBar --> Core
    KeyOverlay --> ScrcpyMgr
    UI --> Shader
    ADB --> AdbBin
    ScrcpyMgr --> ScrcpyBin
    ScrcpyMgr --> ADB
    AutoEng --> ADB
    AutoEng --> ScrcpyMgr
    McpAI --> ADB
    McpAI --> ScrcpyMgr
    McpAI --> AutoEng
    Platform --> ScrcpyBin
    ScrcpyMgr --> GnirehtetBin
```

### 目录结构

```text
escrcpy-rs/
├── Cargo.toml                        # Workspace 清单（Rust 1.88+, Edition 2024）
├── LICENSE                           # MIT License
├── README.md / README_EN.md          # 中英双语完整文档
├── .github/workflows/
│   └── release-windows.yml           # windows-latest 自动测试、校验运行时、NSIS/便携打包与 Release 发布
├── scripts/
│   ├── SHA256SUMS.runtime            # 官方 scrcpy v5.0.1 & gnirehtet v2.5.1 锁定校验值
│   ├── fetch-runtime.sh              # Linux/macOS 运行时下载与校验脚本
│   └── fetch-runtime.ps1             # Windows PowerShell 运行时下载与校验脚本
├── resources/
│   ├── fonts/                        # 内置 Inter v4.1 (OFL-1.1)
│   ├── icons/                        # 应用图标 (app.ico)
│   └── windows/                      # app.manifest (PerMonitorV2 + Common Controls v6) 与 installer.nsi
└── crates/
    ├── escrcpy-config/               # 配置模型、便携/安装路径解析、三态合并、JSON 导入导出、zh-CN/en-US 词典
    ├── escrcpy-adb/                  # 纯 Rust ADB TCP 客户端、track-devices-l、sync:、shell,v2、无线配对/QR、mDNS、App 管理
    ├── escrcpy-scrcpy/               # scrcpy v5.0.1 命令构建、进程托管、scrcpy-server 纯控制编解码、群控、键位、Gnirehtet
    ├── escrcpy-platform/             # 跨平台 WindowHost trait + Win32 原生实现 + Linux/macOS 回退
    ├── escrcpy-automation/           # 工作流执行器、uiautomator XML、纯 Rust 积分图 NCC 匹配、Cron、批处理
    ├── escrcpy-mcp/                  # 21 工具注册表、3 级权限门禁、MCP stdio & HTTP/SSE、多模型 Copilot 客户端
    └── escrcpy-app/                  # Iced 0.14 多窗口 Daemon、WGSL 液态玻璃着色器与全部 11 个 UI 视图模块
```

---

## MCP Server 与 Copilot AI 接入指南

### 1. 方式一：`stdio` 模式（推荐，直接接入外部 AI 客户端）

`escrcpy-rs` 在入口处做了 `--mcp-stdio` 无头快速路径：**不拉起 GUI、直接连接 ADB 并输出纯 JSON-RPC 2.0 到 stdout（日志定向至 stderr）**，非常适合挂载到 Claude Desktop、Cursor、Antigravity 等支持 MCP 的客户端：

```json
{
  "mcpServers": {
    "escrcpy-rs": {
      "command": "C:\\Program Files\\escrcpy-rs\\escrcpy-rs.exe",
      "args": ["--mcp-stdio"]
    }
  }
}
```

> 便携版请将 `command` 替换为你的便携目录路径（如 `D:\\Tools\\escrcpy-rs\\escrcpy-rs.exe`），它会自动读取同级 `./data/config.json` 中的 ADB 与权限等级配置。

### 2. 方式二：本地 HTTP / SSE 模式

在软件内 **Copilot & MCP** 页面一键开启本地 MCP HTTP 服务（默认关闭，仅监听 `127.0.0.1:27190`，强制校验 `Host`/`Origin` 拒绝非本机来源）：
- SSE 事件流：`GET http://127.0.0.1:27190/sse`
- SSE 消息投递：`POST http://127.0.0.1:27190/message`
- 直连 JSON-RPC：`POST http://127.0.0.1:27190/mcp`

### 3. 21 个内置 MCP 工具与三级权限门禁

权限遵循 **Fail-Closed（默认拒绝）** 原则，可在设置或 MCP 页面随时切换等级（默认 `ReadOnly`）：

| 安全等级 | 开放工具清单 |
|---|---|
| **`ReadOnly`（默认）** | `list_devices`、`get_device_details`、`screenshot`、`dump_ui_hierarchy`、`list_packages`、`list_files` |
| **`Interactive`**（含上层） | `tap`、`swipe`、`press_key`、`input_text`、`launch_app`、`rotate_device`、`set_clipboard` |
| **`FullControl`**（含上层） | `adb_shell`、`push_file`、`pull_file`、`delete_file`、`install_apk`、`uninstall_package`、`force_stop_app`、`run_workflow` |

### 4. 应用内 Copilot 配置

在 **Copilot & MCP** 面板添加模型服务商即可直接在软件内自然语言控机：
- **OpenAI / 兼容接口（DeepSeek / SiliconFlow / OneAPI 等）**：选择 `OpenAi`，填写 Base URL、API Key 与 Model ID。
- **Anthropic (Claude)**：选择 `Anthropic`，填写官方或兼容端点、API Key 与模型名。
- **本地 Ollama**：选择 `Ollama`，指向本地 `http://127.0.0.1:11434`，零 API 费用离线运行。

---

## 配置目录、便携模式与持久化

`escrcpy-rs` 启动时自动探测与可执行文件同级的 `.portable` 标记文件：

| 运行模式 | 触发条件 | 数据根目录 | 目录内容 |
|---|---|---|---|
| **绿色便携模式** | 可执行文件同级存在 `.portable` 文件 | `<exe_dir>/data/` | `config.json`、`logs/`、`cache/`、`keymaps/`、`workflows/` |
| **标准安装模式** | 无 `.portable` 文件 | Windows: `%APPDATA%\escrcpy-rs\`<br>Linux: `$XDG_CONFIG_HOME/escrcpy-rs`<br>macOS: `~/Library/Application Support/escrcpy-rs` | 同上 |

### 外部运行时（`adb` / `scrcpy` / `gnirehtet`）查找优先级
1. 设置中用户手动指定的自定义目录（`adb_dir` / `scrcpy_dir` / `gnirehtet_dir`）
2. 环境变量 `ESCRCPY_RUNTIME_DIR` 指向的目录（`scrcpy/` 与 `gnirehtet/` 子目录）
3. 可执行文件同级 `<exe_dir>/runtime/{scrcpy,gnirehtet}/`（或平铺目录回退）
4. 开发模式下工作区根目录 `runtime/{scrcpy,gnirehtet}/`

---

## 从源码构建、测试与真机/模拟器联调

### 环境要求
- **Rust 工具链**：`rustc >= 1.88`（推荐最新 stable，项目使用 Rust Edition 2024）
- **Windows 编译**：`x86_64-pc-windows-msvc` 目标（打包 NSIS 安装包需 `makensis`）
- **Linux 开发 / 跨平台检查**：常规 Wayland/X11 开发头；跨目标检查 Windows 可安装 `rustup target add x86_64-pc-windows-gnu`

### 1. 克隆并拉取校验外部运行时

```bash
git clone https://github.com/Jakliuyuy/escrcpy-rs.git
cd escrcpy-rs

# Linux / macOS：自动从官方 Release 拉取、按 scripts/SHA256SUMS.runtime 校验并解压到 runtime/
./scripts/fetch-runtime.sh
./scripts/fetch-runtime.sh --verify-only
```

```powershell
# Windows PowerShell
.\scripts\fetch-runtime.ps1
.\scripts\fetch-runtime.ps1 -VerifyOnly -RequirePresent
```

### 2. 编译与离线单元测试

```bash
# 运行全部 57 项离线单元测试、协议回归、WGSL (naga) 着色器校验与 MCP 冒烟测试
cargo test --workspace

# Linux 原生编译检查 & Windows 跨目标检查
cargo check --workspace
cargo check --workspace --target x86_64-pc-windows-gnu

# 构建 Release 版本
cargo build --release --bin escrcpy-rs
```

### 3. 运行桌面端或无头 MCP 服务

```bash
# 启动 Apple Liquid Glass 桌面端
cargo run -p escrcpy-app

# 以无头 MCP stdio 模式启动
cargo run -p escrcpy-app -- --mcp-stdio
```

### 4. 真机 / Android 11 模拟器（Redroid）端到端集成测试

项目内置 3 项标记为 `#[ignore]` 的真实设备端到端测试（默认连接 `127.0.0.1:5037` ADB 服务与 `127.0.0.1:55555` Android 11 Redroid 模拟器），覆盖：
- `escrcpy-adb`：`host:track-devices-l` 实时事件、`sync:` 文件推拉校验、`shell` 与包列表
- `escrcpy-scrcpy`：真实 `scrcpy-server v5.0.1` 纯控制通道握手与触控/按键注入
- `escrcpy-automation`：真实 `uiautomator` 控件树抓取与纯 Rust 图像模板匹配

```bash
adb connect 127.0.0.1:55555
cargo test --workspace -- --ignored --nocapture
```

---

## 自动化 CI/CD 打包与发布

项目配置了 [`.github/workflows/release-windows.yml`](.github/workflows/release-windows.yml)，在 `windows-latest` 上自动执行完整发布流水线：

1. 安装 Rust stable (`x86_64-pc-windows-msvc`) 并缓存依赖
2. 运行 `scripts/fetch-runtime.ps1` 拉取并强制校验 `scrcpy-win64-v5.0.1.zip` 与 `gnirehtet-rust-win64-v2.5.1.zip` 的 SHA-256
3. 执行 `cargo test --workspace` 全量测试
4. 编译 `target\release\escrcpy-rs.exe`（自动嵌入图标、`PerMonitorV2` 与 Common Controls v6 清单）
5. 使用 NSIS (`resources/windows/installer.nsi`) 生成 `escrcpy-rs-setup-x64.exe`
6. 组装并校验含 `.portable` 哨兵与完整运行时的绿色便携包 `escrcpy-rs-portable-x64.zip`
7. 生成 `SHA256SUMS.txt`，上传 Workflow Artifact；当推送 `v*` 标签（如 `git tag v0.2.0 && git push origin v0.2.0`）时自动创建并更新 GitHub Release

---

## 常见问题（FAQ）

**Q：启动后提示找不到 `adb` 或 `scrcpy`？**  
A：官方 Release 发行版已内置全部运行时。如果你是从源码直接 `cargo run`，请先执行 `./scripts/fetch-runtime.sh`（Windows 下为 `.\scripts\fetch-runtime.ps1`），或在软件设置中手动指定已有的 `adb` / `scrcpy` 目录。

**Q：会和 Android Studio 或我自己在终端开的 `adb` 冲突吗？**  
A：不会。`escrcpy-rs` 默认以「智能复用」模式直连 `127.0.0.1:5037`，检测到已有 ADB 服务在线时直接复用，绝不强杀现有连接；只有未检测到守护进程时才拉起内置 `adb.exe`。

**Q：为什么我开了嵌入式投屏或游戏键位映射后，在非 Windows 平台上表现不同？**  
A：`SetParent` 窗口宿主嵌入与 `SetWinEventHook` 贴边追踪依赖 Win32 窗口管理 API，在 Windows x64 上提供完整原生体验；在 Linux / macOS 上会通过 `escrcpy-platform` 自动降级为独立停靠窗口并保持全部 ADB / 投屏 / 控制通道功能可用。

**Q：如何完全重置所有设置，或迁移配置到另一台电脑？**  
A：在偏好设置页面支持一键 **导出 JSON / 导入 JSON / 恢复默认**；如果使用绿色便携版，直接打包整个程序目录（含 `.portable` 与 `./data/`）即可无损迁移。

**Q：为什么 MCP 默认只允许读取操作，AI 不能直接点击手机？**  
A：出于安全防护，`mcp_permission` 默认设为 `ReadOnly`（仅允许查设备、截屏、读控件树、列文件）。如需让 AI 操控屏幕，请在 **Copilot & MCP** 页面手动切换为 `Interactive`（允许点按/滑动/输入）或 `FullControl`（允许 Shell、装卸应用与文件写入）。

---

## 致谢与开源许可

- 架构灵感与功能对标：[`viarotel-org/escrcpy`](https://github.com/viarotel-org/escrcpy)
- 核心音视频硬解与控制协议引擎：[`Genymobile/scrcpy`](https://github.com/Genymobile/scrcpy)（v5.0.1）
- 反向网络共享引擎：[`Genymobile/gnirehtet`](https://github.com/Genymobile/gnirehtet)（v2.5.1）
- 纯 Rust GUI 引擎：[`iced-rs/iced`](https://github.com/iced-rs/iced)（0.14）

本项目主体代码基于 **MIT License** 开源，详见 [LICENSE](LICENSE)。
内置 `Inter` v4.1 字体遵循 **SIL Open Font License 1.1 (OFL-1.1)**；打包分发的上游运行时（`scrcpy`、`adb`、`gnirehtet`）各自遵循其上游原始开源许可协议。
