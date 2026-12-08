<div align="center">

# escrcpy-rs

**A lightweight, pure-Rust desktop Android mirroring, multi-device group control, automation, and MCP/AI workstation with an Apple Liquid Glass UI**

[![Release](https://img.shields.io/github/v/release/Jakliuyuy/escrcpy-rs?style=flat-square&color=007AFF)](https://github.com/Jakliuyuy/escrcpy-rs/releases/latest)
[![Windows CI](https://img.shields.io/github/actions/workflow/status/Jakliuyuy/escrcpy-rs/release-windows.yml?style=flat-square&label=Windows%20x64%20CI)](https://github.com/Jakliuyuy/escrcpy-rs/actions/workflows/release-windows.yml)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B%20(Edition%202024)-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![GUI](https://img.shields.io/badge/GUI-Iced%200.14%20(wgpu)-4A90E2?style=flat-square)](https://iced.rs/)
[![Scrcpy](https://img.shields.io/badge/scrcpy-v5.0.1%20(SDL3%20%2B%20D3D11VA)-34C759?style=flat-square)](https://github.com/Genymobile/scrcpy)
[![License](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](LICENSE)

[简体中文](README.md) | **English**

</div>

---

## Table of Contents

- [Overview & Why Rust](#overview--why-rust)
- [Download & Installation (Windows x64)](#download--installation-windows-x64)
- [Feature Matrix (13 Core Modules)](#feature-matrix-13-core-modules)
- [Apple Liquid Glass Design System](#apple-liquid-glass-design-system)
- [Architecture & Workspace Layout](#architecture--workspace-layout)
- [MCP Server & Copilot AI Integration](#mcp-server--copilot-ai-integration)
- [Portable vs. Installed Storage](#portable-vs-installed-storage)
- [Build, Test & Live Emulator Verification](#build-test--live-emulator-verification)
- [CI/CD Packaging & Release](#cicd-packaging--release)
- [FAQ](#faq)
- [Acknowledgements & License](#acknowledgements--license)

---

## Overview & Why Rust

`escrcpy-rs` is a clean-room, **pure-Rust** desktop refactoring inspired by [`viarotel-org/escrcpy`](https://github.com/viarotel-org/escrcpy). Built on **Iced 0.14 (`wgpu` + `tokio`)** with zero Electron, Chromium, or Node.js overhead, it combines full `scrcpy v5.0.1` hardware-accelerated mirroring with native Win32 window management, low-latency multi-device group control, game key mapping, pure-Rust visual automation, and dual-mode MCP/Copilot AI control inside a strict **Apple Liquid Glass (macOS 26/27 HIG)** two-layer interface.

| Dimension | Traditional Electron Stack | `escrcpy-rs` (Pure Rust) |
|---|---|---|
| **Runtime Footprint** | Bundled Chromium + Node.js | Single native binary; zero WebView/Node runtime |
| **Package Size** | ~100–130+ MB | **~18.0 MiB NSIS installer** / **~25.9 MiB Portable ZIP** (including `scrcpy v5.0.1`, `adb 37.0.1`, and `gnirehtet v2.5.1`) |
| **Video Hardware Decoding** | Wrapper / custom decoder | **100% official `scrcpy v5.0.1`** (SDL3 + FFmpeg 9 + D3D11VA / VA-API / VideoToolbox zero-copy hardware decoding) |
| **ADB Protocol** | Subprocess spawning / polling | **Pure-Rust TCP (`127.0.0.1:5037`)**: zero-polling `host:track-devices-l` stream & 64 KiB chunked `sync:` transfers |
| **Group Control & Keymap Latency** | `adb shell input` (150–400ms, single-touch) | **Hybrid dual-track**: direct Rust TCP control-only channel to `scrcpy-server` (`video=false audio=false control=true`), **<5ms multi-touch injection** |
| **Visual Automation** | Often bundles ~80MB OpenCV C++ | **Pure-Rust 2x-pyramid integral-image NCC template matching** + `quick-xml` `uiautomator` hierarchy |
| **AI & MCP** | Separate Node/Python bridge | **Native Rust dual-mode**: built-in JSON-RPC 2.0 MCP Server (`stdio` + localhost HTTP/SSE) & in-app multi-provider Copilot panel |
| **Visual System** | Flat frosted glassmorphism | Authentic two-layer **Apple Liquid Glass** (opaque content cards + custom WGSL rim-refraction glass chrome) |

---

## Download & Installation (Windows x64)

Download the latest Windows x64 binaries from [**GitHub Releases**](https://github.com/Jakliuyuy/escrcpy-rs/releases/latest) (all bundled upstream runtimes are SHA-256 verified during CI):

| Package | File | Size (`v0.1.0`) | Notes |
|---|---|---|---|
| **NSIS Installer** | `escrcpy-rs-setup-x64.exe` | ~18.0 MiB | Standard Windows installer with Start Menu / Desktop shortcuts and uninstaller; stores data in `%APPDATA%\escrcpy-rs\` |
| **Portable Archive** | `escrcpy-rs-portable-x64.zip` | ~25.9 MiB | Extract-and-run with `.portable` sentinel file; stores all config, logs, keymaps, and workflows in `./data/` beside the executable |
| **Checksums** | `SHA256SUMS.txt` | 187 B | Official SHA-256 verification file |

### Verify Downloads (Windows PowerShell)

```powershell
Get-FileHash .\escrcpy-rs-setup-x64.exe -Algorithm SHA256
Get-FileHash .\escrcpy-rs-portable-x64.zip -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

> **Bundled & SHA-256 Verified Runtimes**:
> - `scrcpy-win64-v5.0.1.zip` (`scrcpy.exe`, `scrcpy-server`, `adb.exe 37.0.1`, SDL3 & FFmpeg DLLs)
> - `gnirehtet-rust-win64-v2.5.1.zip` (`gnirehtet.exe` & `gnirehtet.apk`)

---

## Feature Matrix (13 Core Modules)

1. **Device Management, Wireless Pairing & Dual-Source mDNS (`escrcpy-adb`)**: Smart reuse of `127.0.0.1:5037` ADB daemon (auto-starts bundled `adb.exe` only when absent; never kills existing ADB sessions), zero-polling `host:track-devices-l`, battery/model/resolution metadata, custom remarks, TCP/IP switch, Android 11+ pairing code & QR (`WIFI:T:ADB;S:...;P:...;;`), and dual-source mDNS discovery (`mdns-sd` + `adb mdns services`).
2. **Full `scrcpy v5.0.1` Preference Engine (`escrcpy-config` + `escrcpy-scrcpy`)**: All 9 categories (Common, Video with `--hwdec`, Audio, Window, Device, Input, Record, Camera, Launch/Virtual Display + OTG) with 3-state per-device overrides (`Inherit` / `Override On/Value` / `Override Off`), auto-persistence, JSON import/export, and one-click reset.
3. **Edge-Docked Floating Control Bar (`escrcpy-platform` + `escrcpy-app`)**: Frameless, transparent, always-on-top Clear Glass capsule window synced to `scrcpy.exe` via Win32 `SetWinEventHook`, with PerMonitorV2 DPI scaling, edge auto-hide, and 19 reorderable controls.
4. **Optional Embedded Mirroring Host (`escrcpy-platform`)**: Reparents official `scrcpy.exe --window-borderless` into the main workbench viewport via Win32 `SetParent` + `WS_CHILD` + `WS_CLIPCHILDREN`, retaining 100% native SDL3 + D3D11VA hardware decoding with instant pop-out/dock toggle.
5. **Real-Time Multi-Device Group Control (`escrcpy-scrcpy`)**: Concurrent fan-out over direct Rust `scrcpy-server` control-only TCP sockets (`video=false audio=false control=true`), automatically normalizing coordinates across differing device resolutions, aspect ratios, and rotations.
6. **Game Key Mapping & Transparent HUD Overlay (`escrcpy-scrcpy` + `escrcpy-app`)**: Dual edit/click-through (`WS_EX_TRANSPARENT`) overlay with `WH_KEYBOARD_LL`/`WH_MOUSE_LL` hooks, supporting `tap`, `joystick_wasd`, `swipe`, `camera_look`, and `macro` bindings plus a deterministic 10-slot `PointerAllocator` (`100..=109`) to prevent multi-touch collisions.
7. **High-Speed `sync:` File Manager (`escrcpy-adb`)**: Pure-Rust `LIST`/`STAT`/`SEND`/`RECV` over 64 KiB streaming chunks with cancellation support, quick directories, mkdir, rename, move, and delete.
8. **App Manager & Virtual Display Launcher (`escrcpy-adb` + `escrcpy-scrcpy`)**: Filter user/system packages, batch-install APKs, uninstall, force-stop, extract APKs, launch isolated apps via `scrcpy --new-display --start-app`, and create Windows `.lnk` / Linux `.desktop` shortcuts.
9. **Visual Multi-Device Grid Arranger & Batch Operations (`escrcpy-app`)**: Interactive Iced Canvas layout editor mapping saved window rectangles directly to `--window-x/y/width/height`, plus concurrent batch mirror, screenshot, APK install, and file push.
10. **Built-in ADB Interactive Terminal (`escrcpy-adb` + `escrcpy-app`)**: Streaming `shell,v2` / `shell:` terminal with ring-buffer log protection and command history.
11. **Gnirehtet Reverse Tethering (`escrcpy-scrcpy`)**: Managed Rust `gnirehtet v2.5.1` relay daemon and automatic `gnirehtet.apk` deployment for one-click PC-to-Android USB internet sharing.
12. **Pure-Rust Automation Workflows & Cron (`escrcpy-automation`)**: 14 step primitives (`Tap`, `Swipe`, `Keycode`, `TextInput`, `Shell`, `LaunchApp`, `ForceStopApp`, `InstallApk`, `Wait`, `Screenshot`, `Record`, `UiAutomatorFind`, `ImageTemplateMatch`, `Loop`), magic & CSV batch variables, `quick-xml` accessibility selectors, pure-Rust 2x-pyramid integral-image NCC template matching (zero OpenCV), and Cron scheduling.
13. **Dual-Mode Native Rust MCP Server & In-App Copilot (`escrcpy-mcp`)**: Unified 21-tool registry behind a 3-tier fail-closed permission gate, exposed both as a headless `--mcp-stdio` / localhost HTTP-SSE MCP Server and inside the built-in OpenAI / Anthropic / Ollama Copilot chat sidebar.

---

## Apple Liquid Glass Design System

Built from scratch on `Iced 0.14` + `wgpu` following Apple macOS 26/27 HIG principles:

- **Strict Two-Layer Separation**:
  - **Content Layer (Opaque)**: Light mode uses grouped canvas `#F2F2F7` + elevated white cards `#FFFFFF`; Dark mode uses base `#111216` + elevated charcoal cards `#1C1D22`. Content cards are never frosted.
  - **Functional Layer (True Liquid Glass)**: Frameless title bar, full-height sidebar, floating control bar, and HUD toolbars render via [`crates/escrcpy-app/src/shaders/liquid_glass.wgsl`](crates/escrcpy-app/src/shaders/liquid_glass.wgsl) with backdrop blur, SDF rim refraction, and a `135°` directional rim highlight; Clear Glass controls apply a 35% dimming veil over bright backdrops for ≥4.5:1 legibility.
- **Typography & Window Backdrop**: Bundles OFL `Inter` v4.1 (Regular/Medium/Semibold/Bold) with `cosmic-text` system CJK fallback (`Microsoft YaHei UI` / `PingFang SC` / `Noto Sans CJK`). Deterministic in-app ambient gradient ground across all OSes, plus an optional Windows 11 DWM Mica/Acrylic toggle in Settings.
- **Accessibility & i18n**: Light/Dark/System themes, `zh-CN` / `en-US` localization, and Reduce Transparency / Reduce Motion / Increase Contrast fallbacks.

---

## Architecture & Workspace Layout

```text
crates/
├── escrcpy-config/       # 9-category scrcpy preferences, 3-state overrides, portable/installed paths, JSON I/O, i18n
├── escrcpy-adb/          # Pure-Rust ADB TCP client, track-devices-l, sync:, shell,v2, pairing/QR, mDNS, App Manager
├── escrcpy-scrcpy/       # scrcpy v5.0.1 CLI builder, process manager, control-only TCP codec, group control, keymap, Gnirehtet
├── escrcpy-platform/     # Cross-platform PlatformWindowHost + Win32 native implementation + Linux/macOS fallback
├── escrcpy-automation/   # 14-step workflow runner, uiautomator XML, pure-Rust NCC matcher, Cron, batch runner
├── escrcpy-mcp/          # 21-tool registry, 3-tier fail-closed permissions, MCP stdio + HTTP/SSE, Copilot client
└── escrcpy-app/          # Iced 0.14 multi-window daemon, WGSL Liquid Glass shader, and all 11 UI view modules
```

---

## MCP Server & Copilot AI Integration

### Headless `stdio` Mode (Claude Desktop / Cursor / Antigravity)

`--mcp-stdio` bypasses GUI startup entirely, speaks pure JSON-RPC 2.0 on stdout (logs on stderr), and reuses your saved ADB & permission configuration:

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

### Localhost HTTP / SSE Mode

Disabled by default; toggleable in the **Copilot & MCP** view on `127.0.0.1:27190` (with strict `Host`/`Origin` `403` DNS-rebinding protection):
- `GET /sse` — SSE event stream
- `POST /message` — SSE session JSON-RPC endpoint
- `POST /mcp` — Direct JSON-RPC endpoint

### 21 Tools & 3-Tier Fail-Closed Permissions

| Tier | Permitted Tools |
|---|---|
| **`ReadOnly` (Default)** | `list_devices`, `get_device_details`, `screenshot`, `dump_ui_hierarchy`, `list_packages`, `list_files` |
| **`Interactive`** (+ ReadOnly) | `tap`, `swipe`, `press_key`, `input_text`, `launch_app`, `rotate_device`, `set_clipboard` |
| **`FullControl`** (+ above) | `adb_shell`, `push_file`, `pull_file`, `delete_file`, `install_apk`, `uninstall_package`, `force_stop_app`, `run_workflow` |

---

## Portable vs. Installed Storage

- **Portable Mode**: Place a `.portable` file next to `escrcpy-rs.exe` (included automatically in the portable `.zip`) -> stores `config.json`, `logs/`, `cache/`, `keymaps/`, and `workflows/` in `./data/`.
- **Installed Mode**: Stores data in `%APPDATA%\escrcpy-rs\` (Windows), `$XDG_CONFIG_HOME/escrcpy-rs` (Linux), or `~/Library/Application Support/escrcpy-rs` (macOS).
- **Runtime Resolution Priority**: User-configured custom directories -> `ESCRCPY_RUNTIME_DIR` -> `<exe_dir>/runtime/{scrcpy,gnirehtet}/` -> workspace `runtime/{scrcpy,gnirehtet}/`.

---

## Build, Test & Live Emulator Verification

### Prerequisites
- Rust `1.88+` (Edition 2024)
- Optional: `makensis` (NSIS) on Windows for installer packaging; `x86_64-pc-windows-gnu` target on Linux for cross-checking

### Fetch & Verify External Runtimes

```bash
# Linux / macOS
./scripts/fetch-runtime.sh
./scripts/fetch-runtime.sh --verify-only
```

```powershell
# Windows PowerShell
.\scripts\fetch-runtime.ps1
.\scripts\fetch-runtime.ps1 -VerifyOnly -RequirePresent
```

### Compile, Test & Run

```bash
# Run all 57 offline unit, protocol, WGSL (naga), WCAG contrast, and MCP tests
cargo test --workspace

# Native & Windows cross-target checks
cargo check --workspace
cargo check --workspace --target x86_64-pc-windows-gnu

# Launch desktop workstation or headless MCP server
cargo run -p escrcpy-app
cargo run -p escrcpy-app -- --mcp-stdio
```

### Live Android 11 Emulator End-to-End Tests

With a live ADB server on `127.0.0.1:5037` and Android 11 emulator (e.g., Redroid) reachable at `127.0.0.1:55555`:

```bash
adb connect 127.0.0.1:55555
cargo test --workspace -- --ignored --nocapture
```

---

## CI/CD Packaging & Release

[`.github/workflows/release-windows.yml`](.github/workflows/release-windows.yml) runs on `windows-latest` on every `v*` tag push or manual `workflow_dispatch`:
1. Fetches and SHA-256 verifies `scrcpy-win64-v5.0.1.zip` and `gnirehtet-rust-win64-v2.5.1.zip`.
2. Runs `cargo test --workspace` and builds `target\release\escrcpy-rs.exe`.
3. Builds `escrcpy-rs-setup-x64.exe` via NSIS (`resources/windows/installer.nsi`).
4. Packages & validates `escrcpy-rs-portable-x64.zip` (`.portable` + binary + verified runtimes).
5. Generates `SHA256SUMS.txt` and attaches all three artifacts to the GitHub Release.

---

## FAQ

- **Will `escrcpy-rs` kill my existing Android Studio / CLI `adb` server?** No — it connects directly to `127.0.0.1:5037` and reuses any running server, only bootstrapping bundled `adb.exe` when no daemon is active.
- **Why can't my AI client tap the screen by default?** The MCP permission gate defaults to `ReadOnly` for safety. Switch to `Interactive` or `FullControl` inside the **Copilot & MCP** view when needed.
- **How do I migrate or reset settings?** Use built-in JSON Export / Import / Reset to Defaults in Preferences, or copy the entire portable folder (`.portable` + `./data/`).

---

## Acknowledgements & License

- Inspired by [`viarotel-org/escrcpy`](https://github.com/viarotel-org/escrcpy)
- Powered by [`Genymobile/scrcpy`](https://github.com/Genymobile/scrcpy) (`v5.0.1`), [`Genymobile/gnirehtet`](https://github.com/Genymobile/gnirehtet) (`v2.5.1`), and [`iced-rs/iced`](https://github.com/iced-rs/iced) (`0.14`)

Licensed under the **MIT License** — see [LICENSE](LICENSE). Bundled `Inter` v4.1 fonts are licensed under **OFL-1.1**; upstream bundled runtimes (`scrcpy`, `adb`, `gnirehtet`) retain their respective upstream licenses.
