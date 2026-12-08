# escrcpy-rs

A lightweight, pure-Rust desktop Android device manager, scrcpy control suite, automation runner, and MCP/Copilot workstation built with **Iced 0.14** (`wgpu` + `tokio`), featuring an Apple Liquid Glass two-layer UI system.

一款基于纯 Rust 与 **Iced 0.14**（`wgpu` + `tokio`）构建的轻量级 Android 设备管理、scrcpy 投屏控制、自动化编排与 MCP/Copilot 工作台，采用 Apple Liquid Glass 双层视觉设计语言。

---

## Features / 核心特性

- **Pure-Rust ADB TCP Protocol (`escrcpy-adb`)**: Direct `127.0.0.1:5037` protocol client with smart server reuse, zero-polling `host:track-devices-l`, high-speed `sync:` file manager (`LIST`/`STAT`/`SEND`/`RECV`), interactive `shell,v2` terminal, Android 11+ wireless pairing & QR code, and dual-source mDNS discovery.
- **Hybrid Dual-Track Mirroring & Control (`escrcpy-scrcpy`)**: Spawns official `scrcpy v5.0.1` for hardware-accelerated video/audio rendering alongside a direct Rust TCP control-only channel to `scrcpy-server v5.0.1` (all 23 control messages) for sub-5ms multi-device group control, transparent HUD game keymaps, and Gnirehtet reverse tethering.
- **Win32 & Cross-Platform Window Management (`escrcpy-platform`)**: PerMonitorV2 DPI awareness, `SetWinEventHook` floating bar tracking, optional `SetParent` embedded mirroring host, low-level game keymap input hooks, Win11 Mica/Acrylic materials, system tray, and desktop shortcuts.
- **Pure-Rust Automation & Cron (`escrcpy-automation`)**: `uiautomator` XML node selector, pure-Rust 2x-pyramid NCC template image matching (no OpenCV), magic variables, Cron scheduler, and concurrent batch runner.
- **Dual-Mode MCP Server & Copilot (`escrcpy-mcp`)**: Shared `ToolRegistry` with 3-tier fail-closed permissions (`ReadOnly`, `Interactive`, `FullControl`), `--mcp-stdio` JSON-RPC 2.0, local `127.0.0.1` HTTP/SSE server, and OpenAI / Anthropic / Ollama Copilot client.
- **Apple Liquid Glass UI (`escrcpy-app`)**: Two-layer HIG separation (opaque elevated content cards + WGSL blur & SDF rim-refraction functional chrome), Clear Glass floating control bar, Light/Dark themes, `en-US` / `zh-CN` i18n, and Reduce Motion / Reduce Transparency / Increase Contrast accessibility modes.
- **Portable & Installed Persistence (`escrcpy-config`)**: Create a `.portable` sentinel file beside the executable to store everything in `./data/`; otherwise persists to `%APPDATA%\escrcpy-rs\` (Windows), `$XDG_CONFIG_HOME/escrcpy-rs` (Linux), or `~/Library/Application Support/escrcpy-rs` (macOS).

## Workspace Architecture / 工作区架构

```text
crates/
├── escrcpy-config/       # Config schema, portable/installed paths, 3-state merge, JSON I/O, i18n
├── escrcpy-adb/          # Pure-Rust ADB TCP client, track-devices, sync:, shell:, pairing, mDNS
├── escrcpy-scrcpy/       # scrcpy v5.0.1 CLI builder, control-only TCP protocol, keymap, group control, Gnirehtet
├── escrcpy-platform/     # Win32 SetWinEventHook/SetParent/DPI/Mica/tray/hooks + Linux/macOS fallback
├── escrcpy-automation/   # Workflow runner, uiautomator XML, pure-Rust NCC matcher, Cron, batch runner
├── escrcpy-mcp/          # ToolRegistry, 3-tier permissions, MCP stdio + HTTP/SSE, Copilot client
└── escrcpy-app/          # Iced 0.14 multi-window daemon & WGSL Liquid Glass UI
```

## Build & Runtime Setup / 构建与运行

### 1. Fetch & Verify External Runtimes / 拉取并校验外部运行时

On Linux/macOS (development / testing):

```bash
./scripts/fetch-runtime.sh --verify-only   # Verify scripts/SHA256SUMS.runtime & cached archives
./scripts/fetch-runtime.sh                 # Download, SHA-256 verify, and extract into runtime/
```

On Windows (PowerShell):

```powershell
.\scripts\fetch-runtime.ps1
```

### 2. Build & Test / 编译与测试

```bash
cargo test --workspace
cargo check --workspace
cargo check --workspace --target x86_64-pc-windows-gnu
```

### 3. Run / 运行

```bash
cargo run -p escrcpy-app
# Or headless MCP stdio server:
cargo run -p escrcpy-app -- --mcp-stdio
```

## License

MIT License — see [LICENSE](LICENSE). Bundled `Inter` font is licensed under OFL-1.1. External runtimes (`scrcpy`, `gnirehtet`) retain their respective upstream licenses.
