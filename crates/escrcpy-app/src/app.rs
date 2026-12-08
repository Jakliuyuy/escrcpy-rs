use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use escrcpy_adb::{AdbClient, DeviceState, PairingQrPayload, ShellOutputChunk};
use escrcpy_automation::{
    BatchRunner, Workflow, WorkflowEvent, WorkflowStep, dump_ui_hierarchy,
    match_template_base64, parse_batch_csv, parse_ui_hierarchy,
};
use escrcpy_config::{
    AppPaths, CloseBehavior, ConfigStore, CopilotProviderConfig, CopilotProviderKind, Locale,
    SavedWindowBounds, ThemeMode,
};
use escrcpy_mcp::{CopilotClient, CopilotStreamEvent, McpServer, ToolContext};
use escrcpy_platform::{
    AutoHideConfig, EdgeAutoHideController, HookDecision, HookFilter, LowLevelInputEvent,
    PlatformWindowHost, ShortcutSpec, TrayEvent, WindowBounds, WindowEvent,
};
use escrcpy_scrcpy::{
    AKEY_EVENT_ACTION_DOWN, AKEY_EVENT_ACTION_UP, AMOTION_EVENT_ACTION_DOWN,
    AMOTION_EVENT_ACTION_UP, COPY_KEY_NONE, ControlChannel, ControlMessage, FollowerDevice,
    KeymapNode, KeymapProfile, KeymapRuntime, ScrcpyCommandBuilder, ScrcpyProcess,
    build_scrcpy_env,
};
use iced::widget::qr_code;
use iced::{Color, Element, Point, Size, Subscription, Task, Theme, theme, window};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::layout_math::{
    add_macro_node, add_swipe_node, add_tap_node, clamp_window_bounds, compute_auto_grid,
    default_keymap_profile, iced_key_to_android_keycode, iced_key_to_vk, move_keymap_node,
    select_work_area_for_bounds, vk_display_name,
};
use crate::state::{
    ActiveMirror, AppState, CommonPatch, CopilotUiItem, DeviceSubView, FloatingBarState,
    KeymapNodeKind, KeymapOverlayState, Message, MirrorLaunchOk, NavTab, PendingToolConfirm,
    PrefsCategory, PrefsScope, ScrcpyPatch, StepDraftKind, TerminalCmd, TerminalEvent,
    TransferState, WindowRole,
};
use crate::ui;

pub fn boot() -> (AppState, Task<Message>) {
    let paths = AppPaths::resolve().expect("failed to resolve AppPaths");
    let store = ConfigStore::load(&paths).unwrap_or_else(|err| {
        tracing::warn!("ConfigStore load fallback to defaults: {err}");
        ConfigStore {
            paths: paths.clone(),
            config: Default::default(),
        }
    });

    let mut state = AppState::new(store, false);

    let (main_id, open_task) = window::open(window::Settings {
        size: Size::new(1240.0, 820.0),
        min_size: Some(Size::new(920.0, 620.0)),
        exit_on_close_request: false,
        transparent: false,
        ..Default::default()
    });
    state.main_window_id = Some(main_id);
    state.windows.insert(main_id, WindowRole::Main);

    let mut tasks = vec![
        open_task.map(Message::WindowOpened),
        iced::system::theme().map(Message::SystemThemeChanged),
        Task::perform(
            {
                let adb = Arc::clone(&state.adb);
                async move { adb.devices().await.map_err(|e| e.to_string()) }
            },
            |res| match res {
                Ok(list) => Message::AdbDevicesSnapshot(list),
                Err(e) => Message::AdbStreamError(e),
            },
        ),
    ];

    if state.store.config.common.mcp_http_enabled {
        tasks.push(Task::done(Message::ToggleMcpHttpServer(true)));
    }

    if state.store.config.common.auto_connect && !state.store.config.wireless_history.is_empty() {
        let adb = Arc::clone(&state.adb);
        let history = state.store.config.wireless_history.clone();
        tasks.push(Task::perform(
            async move {
                let mut connected = Vec::new();
                for addr in history {
                    let trimmed = addr.trim();
                    if !trimmed.is_empty() && adb.connect(trimmed).await.is_ok() {
                        connected.push(trimmed.to_string());
                    }
                }
                connected
            },
            Message::AutoConnectFinished,
        ));
    }

    (state, Task::batch(tasks))
}

pub fn title(state: &AppState, window_id: window::Id) -> String {
    match state.windows.get(&window_id) {
        Some(WindowRole::Main) | None => format!("escrcpy-rs v{}", env!("CARGO_PKG_VERSION")),
        Some(WindowRole::FloatingBar(s)) => format!("escrcpy-rs · Controls ({s})"),
        Some(WindowRole::KeymapOverlay(s)) => format!("escrcpy-rs · Keymap HUD ({s})"),
    }
}

pub fn theme(state: &AppState, _window_id: window::Id) -> Option<Theme> {
    Some(state.palette().iced_theme())
}

pub fn style(state: &AppState, _theme: &Theme) -> theme::Style {
    let p = state.palette();
    theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: p.label,
    }
}

pub fn view<'a>(state: &'a AppState, window_id: window::Id) -> Element<'a, Message> {
    let p = state.palette();
    match state.windows.get(&window_id) {
        Some(WindowRole::FloatingBar(serial)) => {
            if let Some(bar) = state.floating_bars.get(serial) {
                ui::floating_bar::view(state, bar, p)
            } else {
                iced::widget::space::horizontal().into()
            }
        }
        Some(WindowRole::KeymapOverlay(serial)) => {
            if let Some(ov) = state.keymap_overlays.get(serial) {
                ui::keymap_overlay::view(state, ov, p)
            } else {
                iced::widget::space::horizontal().into()
            }
        }
        Some(WindowRole::Main) | None => ui::main_window::view(state),
    }
}

pub fn subscription(state: &AppState) -> Subscription<Message> {
    let adb_key = (
        state.store.config.common.adb_host.clone(),
        state.store.config.common.adb_port,
        state.store.paths.resolve_adb_bin(
            state.store.config.common.adb_dir.as_deref(),
        ),
    );
    let adb_track = Subscription::run_with(adb_key, track_devices_stream);

    let tick_ms = if state.keymap_overlays.values().any(|o| !o.edit_mode) {
        16
    } else if state.terminal_connected
        || state.copilot_streaming
        || state
            .floating_bars
            .values()
            .any(|b| b.auto_hide.is_animating())
    {
        33
    } else {
        250
    };

    let mut subs = vec![
        adb_track,
        window::open_events().map(Message::WindowOpened),
        window::close_events().map(Message::WindowClosed),
        window::close_requests().map(Message::WindowCloseRequested),
        iced::system::theme_changes().map(Message::SystemThemeChanged),
        iced::time::every(Duration::from_millis(tick_ms)).map(Message::Tick),
        iced::event::listen_with(|event, _status, win_id| match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key, modifiers, ..
            }) => Some(Message::KeyPressed(win_id, key, modifiers)),
            iced::Event::Keyboard(iced::keyboard::Event::KeyReleased {
                key, modifiers, ..
            }) => Some(Message::KeyReleased(win_id, key, modifiers)),
            _ => None,
        }),
    ];

    // If Copilot streaming channel is active, listen? We drain via Tick or stream task below!
    let _ = &mut subs;
    Subscription::batch(subs)
}

fn track_devices_stream(
    key: &(String, u16, Option<PathBuf>),
) -> iced::futures::stream::BoxStream<'static, Message> {
    let (host, port, bin) = (key.0.clone(), key.1, key.2.clone());
    Box::pin(iced::stream::channel(32, async move |mut output| {
        use iced::futures::SinkExt;
        let client = AdbClient::new(host, port, bin);
        loop {
            match client.track_devices().await {
                Ok(mut rx) => {
                    while let Some(list) = rx.recv().await {
                        if output.send(Message::AdbDevicesSnapshot(list)).await.is_err() {
                            return;
                        }
                    }
                    let _ = output
                        .send(Message::AdbStreamError(
                            "ADB track-devices stream ended; reconnecting...".to_string(),
                        ))
                        .await;
                }
                Err(e) => {
                    let _ = output.send(Message::AdbStreamError(e.to_string())).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }))
}

pub fn update(state: &mut AppState, message: Message) -> Task<Message> {
    match message {
        // === Lifecycle & Windowing ===
        Message::WindowOpened(id) => {
            window::raw_id::<Message>(id).map(move |raw| Message::WindowRawId(id, raw))
        }
        Message::WindowRawId(id, raw) => {
            let hwnd = raw as isize;
            match state.windows.get(&id).cloned() {
                Some(WindowRole::Main) => {
                    state.main_window_hwnd = Some(hwnd);
                    let mat = state.store.config.common.win11_material;
                    let dark = state.appearance().is_dark;
                    let _ = state.platform.apply_win11_material(hwnd, mat, dark);
                }
                Some(WindowRole::FloatingBar(serial)) => {
                    if let Some(bar) = state.floating_bars.get_mut(&serial) {
                        bar.hwnd = Some(hwnd);
                    }
                    let _ = state.platform.set_always_on_top(hwnd, true);
                }
                Some(WindowRole::KeymapOverlay(serial)) => {
                    let edit_mode = state
                        .keymap_overlays
                        .get(&serial)
                        .map(|o| o.edit_mode)
                        .unwrap_or(true);
                    if let Some(ov) = state.keymap_overlays.get_mut(&serial) {
                        ov.hwnd = Some(hwnd);
                    }
                    let _ = state.platform.set_always_on_top(hwnd, true);
                    let _ = state.platform.set_click_through(hwnd, !edit_mode);
                }
                None => {}
            }
            Task::none()
        }
        Message::WindowCloseRequested(id) => {
            match state.windows.get(&id).cloned() {
                Some(WindowRole::Main) => match state.store.config.common.close_behavior {
                    CloseBehavior::Ask => {
                        state.close_prompt_open = true;
                        Task::none()
                    }
                    CloseBehavior::MinimizeToTray => window::minimize(id, true),
                    CloseBehavior::Quit => Task::done(Message::QuitApp),
                },
                Some(WindowRole::FloatingBar(serial)) => {
                    state.floating_bars.remove(&serial);
                    state.windows.remove(&id);
                    window::close(id)
                }
                Some(WindowRole::KeymapOverlay(serial)) => {
                    close_keymap_overlay_state(state, &serial, id)
                }
                None => window::close(id),
            }
        }
        Message::WindowClosed(id) => {
            if let Some(role) = state.windows.remove(&id) {
                match role {
                    WindowRole::FloatingBar(s) => {
                        state.floating_bars.remove(&s);
                    }
                    WindowRole::KeymapOverlay(s) => {
                        if let Some(mut ov) = state.keymap_overlays.remove(&s) {
                            if let Some(mut hook) = ov.input_hook.take() {
                                hook.stop();
                            }
                            if let Some(rt) = ov.runtime.take() {
                                tokio::spawn(async move {
                                    let mut guard = rt.lock().await;
                                    let _ = guard.release_all().await;
                                });
                            }
                        }
                    }
                    WindowRole::Main => {
                        state.main_window_id = None;
                    }
                }
            }
            Task::none()
        }
        Message::ResolveCloseBehavior(behavior) => {
            state.close_prompt_open = false;
            let _ = state.store.update_and_save(|cfg| {
                cfg.common.close_behavior = behavior;
            });
            match behavior {
                CloseBehavior::MinimizeToTray => {
                    if let Some(id) = state.main_window_id {
                        window::minimize(id, true)
                    } else {
                        Task::none()
                    }
                }
                CloseBehavior::Quit | CloseBehavior::Ask => Task::done(Message::QuitApp),
            }
        }
        Message::DismissClosePrompt => {
            state.close_prompt_open = false;
            Task::none()
        }
        Message::QuitApp => {
            state.cron_scheduler.shutdown();
            if let Some(cancel) = state.mcp_http_cancel.take() {
                cancel.cancel();
            }
            if let Some(mut tray) = state.tray.take() {
                tray.shutdown();
            }
            for (_, mut ov) in state.keymap_overlays.drain() {
                if let Some(mut hook) = ov.input_hook.take() {
                    hook.stop();
                }
                if let Some(rt) = ov.runtime.take() {
                    tokio::spawn(async move {
                        let mut guard = rt.lock().await;
                        let _ = guard.release_all().await;
                    });
                }
            }
            let mirrors: Vec<_> = state.active_mirrors.drain().map(|(_, m)| m).collect();
            let gnirehtet = Arc::clone(&state.gnirehtet_manager);
            tokio::spawn(async move {
                for m in mirrors {
                    if let Some(ctrl) = m.control {
                        let _ = ctrl.close().await;
                    }
                    let mut proc_guard = m.process.lock().await;
                    let _ = proc_guard.terminate().await;
                }
                if let Some(mgr) = gnirehtet.lock().await.as_mut() {
                    let _ = mgr.stop_all().await;
                }
            });
            iced::exit()
        }
        Message::SystemThemeChanged(mode) => {
            state.system_dark = matches!(mode, iced::theme::Mode::Dark);
            if let Some(hwnd) = state.main_window_hwnd {
                let mat = state.store.config.common.win11_material;
                let dark = state.appearance().is_dark;
                let _ = state.platform.apply_win11_material(hwnd, mat, dark);
            }
            Task::none()
        }
        Message::Tick(now) => handle_tick(state, now),

        Message::KeyPressed(win_id, key, _mods) => {
            if let Some(WindowRole::Main) = state.windows.get(&win_id)
                && state.active_tab == NavTab::Terminal
            {
                match key {
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowUp) => {
                        return Task::done(Message::TerminalHistoryUp);
                    }
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowDown) => {
                        return Task::done(Message::TerminalHistoryDown);
                    }
                    _ => {}
                }
            }
            if let Some(WindowRole::KeymapOverlay(serial)) = state.windows.get(&win_id).cloned()
                && let Some(ov) = state.keymap_overlays.get(&serial)
                && !ov.edit_mode
                && let Some(vk) = iced_key_to_vk(&key)
                && let Some(rt) = ov.runtime.clone()
            {
                tokio::spawn(async move {
                    let mut guard = rt.lock().await;
                    let _ = guard.on_key_down(vk).await;
                });
            }
            let _ = iced_key_to_android_keycode(&key);
            Task::none()
        }
        Message::KeyReleased(win_id, key, _mods) => {
            if let Some(WindowRole::KeymapOverlay(serial)) = state.windows.get(&win_id).cloned()
                && let Some(ov) = state.keymap_overlays.get(&serial)
                && !ov.edit_mode
                && let Some(vk) = iced_key_to_vk(&key)
                && let Some(rt) = ov.runtime.clone()
            {
                tokio::spawn(async move {
                    let mut guard = rt.lock().await;
                    let _ = guard.on_key_up(vk).await;
                });
            }
            Task::none()
        }

        // === Navigation & Global Chrome ===
        Message::SelectTab(tab) => {
            state.active_tab = tab;
            if tab == NavTab::Files && state.files_entries.is_empty() {
                return Task::done(Message::FilesRefresh);
            }
            Task::none()
        }
        Message::ToggleLocale => {
            let next = match state.locale() {
                Locale::ZhCn => Locale::EnUs,
                Locale::EnUs => Locale::ZhCn,
            };
            let _ = state.store.update_and_save(|cfg| cfg.common.language = next);
            Task::none()
        }
        Message::CycleTheme => {
            let next = match state.store.config.common.theme {
                ThemeMode::System => ThemeMode::Light,
                ThemeMode::Light => ThemeMode::Dark,
                ThemeMode::Dark => ThemeMode::System,
            };
            let _ = state.store.update_and_save(|cfg| cfg.common.theme = next);
            if let Some(hwnd) = state.main_window_hwnd {
                let mat = state.store.config.common.win11_material;
                let dark = state.appearance().is_dark;
                let _ = state.platform.apply_win11_material(hwnd, mat, dark);
            }
            Task::none()
        }
        Message::ToggleReduceMotion(val) => {
            let _ = state
                .store
                .update_and_save(|cfg| cfg.common.accessibility.reduce_motion = val);
            for bar in state.floating_bars.values_mut() {
                bar.auto_hide.set_reduce_motion(val);
            }
            Task::none()
        }
        Message::ToggleReduceTransparency(val) => {
            let _ = state
                .store
                .update_and_save(|cfg| cfg.common.accessibility.reduce_transparency = val);
            Task::none()
        }
        Message::ToggleIncreaseContrast(val) => {
            let _ = state
                .store
                .update_and_save(|cfg| cfg.common.accessibility.increase_contrast = val);
            Task::none()
        }
        Message::SetWin11Material(mat) => {
            let _ = state
                .store
                .update_and_save(|cfg| cfg.common.win11_material = mat);
            if let Some(hwnd) = state.main_window_hwnd {
                let dark = state.appearance().is_dark;
                let _ = state.platform.apply_win11_material(hwnd, mat, dark);
            }
            Task::none()
        }
        Message::SelectActiveDevice(serial) => {
            state.active_device_serial = Some(serial.clone());
            if let DeviceSubView::AppManager(_) = state.device_subview {
                state.device_subview = DeviceSubView::AppManager(serial.clone());
                return Task::done(Message::RefreshApps(serial));
            }
            Task::none()
        }
        Message::ClearToast => {
            state.toast = None;
            Task::none()
        }

        // === Devices & Wireless ===
        Message::AdbDevicesSnapshot(list) => {
            let online_count = list.iter().filter(|d| d.state == DeviceState::Device).count();
            state.adb_stream_status = format!(
                "ADB {}:{} · {online_count}/{} online",
                state.store.config.common.adb_host,
                state.store.config.common.adb_port,
                list.len()
            );
            state.devices = list.clone();

            // Clear disconnected/offline serials so re-plugging can auto-mirror again,
            // while keeping still-connected serials so manual Stop Mirror isn't reopened.
            let online_set: std::collections::HashSet<&str> = list
                .iter()
                .filter(|d| d.state == DeviceState::Device)
                .map(|d| d.serial.as_str())
                .collect();
            state
                .auto_mirrored_serials
                .retain(|s| online_set.contains(s.as_str()));

            if state.active_device_serial.is_none()
                || !list
                    .iter()
                    .any(|d| Some(&d.serial) == state.active_device_serial.as_ref())
            {
                state.active_device_serial = state.active_or_first_online_serial();
            }

            let mut tasks = Vec::new();
            let auto_mirror = state.store.config.common.auto_mirror;
            let embedded = state.store.config.common.embedded_mirror;

            for dev in &list {
                if dev.state == DeviceState::Device {
                    if !state.device_details.contains_key(&dev.serial) {
                        let adb = Arc::clone(&state.adb);
                        let serial = dev.serial.clone();
                        let s_ret = serial.clone();
                        tasks.push(Task::perform(
                            async move { adb.device_details(&serial).await.map_err(|e| e.to_string()) },
                            move |res| Message::DeviceDetailsLoaded(s_ret, res),
                        ));
                    }
                    if auto_mirror
                        && !state.auto_mirrored_serials.contains(&dev.serial)
                        && !state.active_mirrors.contains_key(&dev.serial)
                    {
                        state.auto_mirrored_serials.insert(dev.serial.clone());
                        tasks.push(Task::done(Message::StartMirror {
                            serial: dev.serial.clone(),
                            embedded,
                        }));
                    }
                }
            }
            Task::batch(tasks)
        }
        Message::AdbStreamError(err) => {
            state.adb_stream_status = format!("ADB: {err}");
            Task::none()
        }
        Message::RefreshDevices => {
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move { adb.devices().await.map_err(|e| e.to_string()) },
                |res| match res {
                    Ok(list) => Message::AdbDevicesSnapshot(list),
                    Err(e) => Message::AdbStreamError(e),
                },
            )
        }
        Message::DeviceDetailsLoaded(serial, res) => {
            if let Ok(det) = res {
                state.device_details.insert(serial, det);
            }
            Task::none()
        }
        Message::ToggleSelectDevice(serial, checked) => {
            if checked {
                state.selected_devices.insert(serial);
            } else {
                state.selected_devices.remove(&serial);
            }
            Task::none()
        }
        Message::SelectAllDevices(checked) => {
            state.selected_devices.clear();
            if checked {
                for d in &state.devices {
                    state.selected_devices.insert(d.serial.clone());
                }
            }
            Task::none()
        }
        Message::WifiAddrChanged(v) => {
            state.wifi_addr_input = v;
            Task::none()
        }
        Message::ConnectWifi => {
            let addr = state.wifi_addr_input.trim().to_string();
            if addr.is_empty() {
                state.set_toast("Enter IP:Port to connect", true);
                return Task::none();
            }
            let _ = state.store.update_and_save(|cfg| {
                if !cfg.wireless_history.contains(&addr) {
                    cfg.wireless_history.insert(0, addr.clone());
                    cfg.wireless_history.truncate(12);
                }
            });
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move { adb.connect(&addr).await.map_err(|e| e.to_string()) },
                Message::WifiConnectFinished,
            )
        }
        Message::ConnectMdnsCandidate(endpoint) => {
            state.wifi_addr_input = endpoint;
            Task::done(Message::ConnectWifi)
        }
        Message::WifiConnectFinished(res) => {
            match res {
                Ok(msg) => state.set_toast(msg, false),
                Err(e) => state.set_toast(format!("Wi-Fi connect failed: {e}"), true),
            }
            Task::done(Message::RefreshDevices)
        }
        Message::AutoConnectFinished(connected) => {
            if !connected.is_empty() {
                state.set_toast(
                    format!("Auto-connected {} wireless device(s)", connected.len()),
                    false,
                );
                return Task::done(Message::RefreshDevices);
            }
            Task::none()
        }
        Message::DisconnectWifi(serial) => {
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move { adb.disconnect(Some(&serial)).await.map_err(|e| e.to_string()) },
                Message::WifiConnectFinished,
            )
        }
        Message::EnableTcpip(serial) => {
            let adb = Arc::clone(&state.adb);
            let s_ret = serial.clone();
            Task::perform(
                async move { adb.tcpip(&serial, 5555).await.map_err(|e| e.to_string()) },
                move |res| Message::TcpipFinished(s_ret.clone(), res),
            )
        }
        Message::TcpipFinished(serial, res) => {
            match res {
                Ok(()) => state.set_toast(format!("Enabled TCP/IP 5555 on {serial}"), false),
                Err(e) => state.set_toast(format!("tcpip failed on {serial}: {e}"), true),
            }
            Task::none()
        }
        Message::PairAddrChanged(v) => {
            state.pair_addr_input = v;
            Task::none()
        }
        Message::PairCodeChanged(v) => {
            state.pair_code_input = v;
            Task::none()
        }
        Message::PairWireless => {
            let addr = state.pair_addr_input.trim().to_string();
            let code = state.pair_code_input.trim().to_string();
            if addr.is_empty() || code.is_empty() {
                state.set_toast("Enter pairing IP:Port and pairing code", true);
                return Task::none();
            }
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move { adb.pair(&addr, &code).await.map_err(|e| e.to_string()) },
                Message::PairFinished,
            )
        }
        Message::PairFinished(res) => {
            match res {
                Ok(msg) => state.set_toast(format!("Paired: {msg}"), false),
                Err(e) => state.set_toast(format!("Pairing failed: {e}"), true),
            }
            Task::none()
        }
        Message::GeneratePairingQr => {
            let payload = PairingQrPayload::generate(8);
            if let Ok(qr_data) = qr_code::Data::new(payload.payload_text.as_bytes()) {
                state.pairing_qr = Some((payload, qr_data));
            }
            Task::none()
        }
        Message::ScanMdns => {
            state.mdns_scanning = true;
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    adb.discover_mdns(Duration::from_millis(1200))
                        .await
                        .map_err(|e| e.to_string())
                },
                Message::MdnsScanFinished,
            )
        }
        Message::MdnsScanFinished(res) => {
            state.mdns_scanning = false;
            match res {
                Ok(list) => {
                    state.set_toast(format!("mDNS scan found {} endpoint(s)", list.len()), false);
                    state.mdns_candidates = list;
                }
                Err(e) => state.set_toast(format!("mDNS scan error: {e}"), true),
            }
            Task::none()
        }
        Message::RemarkDraftChanged(serial, val) => {
            state.remark_drafts.insert(serial, val);
            Task::none()
        }
        Message::SaveRemark(serial) => {
            let val = state.remark_drafts.get(&serial).cloned().unwrap_or_default();
            let _ = state.store.update_and_save(|cfg| {
                let entry = cfg.devices.entry(serial.clone()).or_default();
                entry.remark = if val.trim().is_empty() {
                    None
                } else {
                    Some(val.trim().to_string())
                };
            });
            state.set_toast("Saved device remark", false);
            Task::none()
        }
        Message::SetDeviceSubView(sub) => {
            if matches!(sub, DeviceSubView::GridLayout) && state.grid_bounds.is_empty() {
                state.device_subview = sub;
                return Task::done(Message::AutoArrangeGrid);
            }
            state.device_subview = sub;
            Task::none()
        }

        // === Mirroring & Floating Bar & Embedded ===
        Message::StartMirror { serial, embedded } => start_mirror_task(state, serial, embedded),
        Message::MirrorStarted(res) => match res {
            Ok(ok) => {
                let serial = ok.serial.clone();
                let pid = ok.pid;
                let watch_handle = state
                    .platform
                    .watch_process_window(pid, state.mirror_event_tx.clone())
                    .ok();
                let mut embedded_handle = None;
                let mut is_embedded = false;
                if ok.embedded
                    && let Some(parent_hwnd) = state.main_window_hwnd
                {
                    if let Ok(h) = state.platform.embed_window(
                        pid,
                        parent_hwnd,
                        WindowBounds::new(600, 80, 400, 720),
                    ) {
                        embedded_handle = Some(h);
                        is_embedded = true;
                    } else {
                        is_embedded = true; // side-by-side host panel on non-Windows
                    }
                }
                state.active_mirrors.insert(
                    serial.clone(),
                    ActiveMirror {
                        serial: serial.clone(),
                        pid,
                        process: ok.process,
                        control: None,
                        watch_handle,
                        embedded_handle,
                        is_embedded,
                        last_bounds: None,
                        dpi: 96,
                        scrcpy_logs: Vec::new(),
                    },
                );
                let mut tasks = vec![connect_control_channel_task(state, serial.clone())];
                if state.store.config.common.float_control
                    && !state.floating_bars.contains_key(&serial)
                {
                    tasks.push(Task::done(Message::ToggleFloatingBar(serial)));
                }
                Task::batch(tasks)
            }
            Err(e) => {
                state.set_toast(format!("Failed to start scrcpy: {e}"), true);
                Task::none()
            }
        },
        Message::StopMirror(serial) => {
            if let Some(mut m) = state.active_mirrors.remove(&serial) {
                if let Some(mut wh) = m.watch_handle.take() {
                    wh.stop();
                }
                if let Some(eh) = m.embedded_handle.take() {
                    let _ = eh.pop_out(None);
                }
                let ctrl = m.control.take();
                let proc = m.process;
                tokio::spawn(async move {
                    if let Some(c) = ctrl {
                        let _ = c.close().await;
                    }
                    let mut guard = proc.lock().await;
                    let _ = guard.terminate().await;
                });
                state.set_toast(format!("Stopped mirror for {serial}"), false);
            }
            Task::none()
        }
        Message::ToggleEmbedMirror(serial) => {
            if let Some(m) = state.active_mirrors.get_mut(&serial) {
                if m.is_embedded {
                    if let Some(eh) = m.embedded_handle.take() {
                        let _ = eh.pop_out(Some(WindowBounds::new(120, 120, 420, 780)));
                    }
                    m.is_embedded = false;
                } else {
                    if let Some(parent_hwnd) = state.main_window_hwnd
                        && let Ok(eh) = state.platform.embed_window(
                            m.pid,
                            parent_hwnd,
                            WindowBounds::new(600, 80, 400, 720),
                        )
                    {
                        m.embedded_handle = Some(eh);
                    }
                    m.is_embedded = true;
                }
            }
            Task::none()
        }
        Message::ControlChannelConnected(serial, res) => match res {
            Ok(handle) => {
                if let Some(m) = state.active_mirrors.get_mut(&serial) {
                    m.control = Some(handle.clone());
                }
                if state.group_followers.contains(&serial) {
                    let (w, h) = state
                        .device_details
                        .get(&serial)
                        .map(|d| (d.screen_width.max(1), d.screen_height.max(1)))
                        .unwrap_or((720, 1280));
                    let gc = Arc::clone(&state.group_controller);
                    let s = serial.clone();
                    tokio::spawn(async move {
                        gc.lock().await.upsert_follower(FollowerDevice {
                            serial: s,
                            channel: handle,
                            width: w,
                            height: h,
                            rotation: 0,
                        });
                    });
                }
                Task::none()
            }
            Err(e) => {
                tracing::debug!("control channel skipped/failed for {serial}: {e}");
                Task::none()
            }
        },
        Message::ToggleFloatingBar(serial) => {
            if let Some(bar) = state.floating_bars.remove(&serial) {
                state.windows.remove(&bar.window_id);
                return window::close(bar.window_id);
            }
            let (id, open_task) = window::open(window::Settings {
                size: Size::new(186.0, 390.0),
                decorations: false,
                transparent: true,
                resizable: false,
                level: window::Level::AlwaysOnTop,
                exit_on_close_request: false,
                ..Default::default()
            });
            let mut auto_hide = EdgeAutoHideController::new(AutoHideConfig {
                reduce_motion: state.store.config.common.accessibility.reduce_motion,
                ..Default::default()
            });
            auto_hide.set_enabled(state.store.config.common.edge_hidden, Instant::now());
            state.windows.insert(id, WindowRole::FloatingBar(serial.clone()));
            state.floating_bars.insert(
                serial.clone(),
                FloatingBarState {
                    window_id: id,
                    serial,
                    hwnd: None,
                    page: 0,
                    auto_hide,
                    pinned: false,
                    reorder_selected: None,
                    docked_bounds: WindowBounds::new(40, 160, 186, 390),
                    last_applied_bounds: None,
                    pointer_inside: false,
                },
            );
            open_task.map(Message::WindowOpened)
        }
        Message::FloatingAction(serial, action) => handle_floating_action(state, serial, action),
        Message::FloatingPage(serial, delta) => {
            let total_pages = state
                .store
                .config
                .common
                .control_bar_layout
                .len()
                .max(1)
                .div_ceil(7);
            if let Some(bar) = state.floating_bars.get_mut(&serial) {
                let next = (bar.page as isize + delta).rem_euclid(total_pages as isize) as usize;
                bar.page = next;
            }
            Task::none()
        }
        Message::FloatingTogglePin(serial) => {
            if let Some(bar) = state.floating_bars.get_mut(&serial) {
                bar.pinned = !bar.pinned;
                bar.auto_hide.set_pinned(bar.pinned, Instant::now());
            }
            Task::none()
        }
        Message::FloatingReorderClick(serial, idx) => {
            let Some(bar) = state.floating_bars.get_mut(&serial) else {
                return Task::none();
            };
            if let Some(first) = bar.reorder_selected.take() {
                if first != idx {
                    let _ = state.store.update_and_save(|cfg| {
                        let len = cfg.common.control_bar_layout.len();
                        if first < len && idx < len {
                            cfg.common.control_bar_layout.swap(first, idx);
                        }
                    });
                }
            } else {
                bar.reorder_selected = Some(idx);
            }
            Task::none()
        }
        Message::FloatingPointerEntered(serial) => {
            if let Some(bar) = state.floating_bars.get_mut(&serial) {
                bar.pointer_inside = true;
                bar.auto_hide.on_pointer_enter(Instant::now());
            }
            Task::none()
        }
        Message::FloatingPointerLeft(serial) => {
            if let Some(bar) = state.floating_bars.get_mut(&serial) {
                bar.pointer_inside = false;
                bar.auto_hide.on_pointer_leave(Instant::now());
            }
            Task::none()
        }
        Message::ScreenshotDevice(serial) => {
            let adb = Arc::clone(&state.adb);
            let save_dir = state
                .store
                .config
                .common
                .save_dir
                .clone()
                .unwrap_or_else(|| state.store.paths.data_dir.join("screenshots"));
            let s_ret = serial.clone();
            Task::perform(
                async move {
                    tokio::fs::create_dir_all(&save_dir)
                        .await
                        .map_err(|e| e.to_string())?;
                    let png = adb.screencap_png(&serial).await.map_err(|e| e.to_string())?;
                    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
                    let safe: String = serial
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    let dest = save_dir.join(format!("screenshot_{safe}_{ts}.png"));
                    tokio::fs::write(&dest, &png)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(dest)
                },
                move |res| Message::ScreenshotFinished(s_ret.clone(), res),
            )
        }
        Message::ScreenshotFinished(serial, res) => {
            match res {
                Ok(path) => {
                    state.set_toast(format!("Screenshot ({serial}): {}", path.display()), false)
                }
                Err(e) => state.set_toast(format!("Screenshot failed ({serial}): {e}"), true),
            }
            Task::none()
        }
        Message::PlatformWindowEvents(events) => handle_platform_window_events(state, events),

        // === Batch & Grid Layout ===
        Message::SetGridCols(c) => {
            state.grid_cols = c.max(1);
            Task::none()
        }
        Message::SetGridRows(r) => {
            state.grid_rows = r.max(1);
            Task::none()
        }
        Message::AutoArrangeGrid => {
            let serials: Vec<String> = state.devices.iter().map(|d| d.serial.clone()).collect();
            let aspects: HashMap<String, (u32, u32)> = state
                .device_details
                .iter()
                .map(|(k, d)| (k.clone(), (d.screen_width, d.screen_height)))
                .collect();
            let work_area = state
                .platform
                .work_areas()
                .into_iter()
                .next()
                .unwrap_or_else(|| WindowBounds::new(0, 0, 1920, 1080));
            state.grid_bounds =
                compute_auto_grid(&serials, state.grid_cols, state.grid_rows, work_area, &aspects);
            Task::none()
        }
        Message::MoveGridItem(serial, x, y) => {
            let work_area = state
                .platform
                .work_areas()
                .into_iter()
                .next()
                .unwrap_or_else(|| WindowBounds::new(0, 0, 1920, 1080));
            if let Some(b) = state.grid_bounds.get_mut(&serial) {
                *b = clamp_window_bounds(
                    SavedWindowBounds {
                        x,
                        y,
                        width: b.width,
                        height: b.height,
                    },
                    work_area,
                );
            }
            Task::none()
        }
        Message::ResizeGridItem(serial, width, height) => {
            let work_area = state
                .platform
                .work_areas()
                .into_iter()
                .next()
                .unwrap_or_else(|| WindowBounds::new(0, 0, 1920, 1080));
            if let Some(b) = state.grid_bounds.get_mut(&serial) {
                *b = clamp_window_bounds(
                    SavedWindowBounds {
                        x: b.x,
                        y: b.y,
                        width,
                        height,
                    },
                    work_area,
                );
            }
            Task::none()
        }
        Message::ApplyGridToScrcpyConfig => {
            let grid = state.grid_bounds.clone();
            match state.store.update_and_save(|cfg| {
                for (serial, b) in grid {
                    let entry = cfg.device_scrcpy.entry(serial).or_default();
                    entry.window_x = Some(b.x);
                    entry.window_y = Some(b.y);
                    entry.window_width = Some(b.width);
                    entry.window_height = Some(b.height);
                }
            }) {
                Ok(()) => state.set_toast("Applied grid bounds to per-device scrcpy config", false),
                Err(e) => state.set_toast(format!("Failed to save grid bounds: {e}"), true),
            }
            Task::none()
        }
        Message::GridPresetNameChanged(v) => {
            state.grid_preset_name = v;
            Task::none()
        }
        Message::SaveGridPreset => {
            let name = state.grid_preset_name.trim().to_string();
            if name.is_empty() {
                return Task::none();
            }
            let preset = escrcpy_config::GridLayoutPreset {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.clone(),
                cols: state.grid_cols,
                rows: state.grid_rows,
                device_windows: state.grid_bounds.clone(),
            };
            let _ = state.store.update_and_save(|cfg| {
                cfg.grid_layouts.retain(|p| p.name != name);
                cfg.grid_layouts.push(preset);
            });
            state.set_toast(format!("Saved preset '{name}'"), false);
            Task::none()
        }
        Message::LoadGridPreset(name) => {
            if let Some(preset) = state
                .store
                .config
                .grid_layouts
                .iter()
                .find(|p| p.name == name)
                .cloned()
            {
                state.grid_cols = preset.cols;
                state.grid_rows = preset.rows;
                state.grid_bounds = preset.device_windows;
                state.grid_preset_name = preset.name;
            }
            Task::none()
        }
        Message::BatchApkPathChanged(v) => {
            state.batch_apk_path = v;
            Task::none()
        }
        Message::BatchPushLocalChanged(v) => {
            state.batch_push_local = v;
            Task::none()
        }
        Message::BatchPushRemoteChanged(v) => {
            state.batch_push_remote = v;
            Task::none()
        }
        Message::RunBatchMirror => {
            let targets: Vec<String> = state.selected_devices.iter().cloned().collect();
            let tasks: Vec<Task<Message>> = targets
                .into_iter()
                .map(|serial| {
                    Task::done(Message::StartMirror {
                        serial,
                        embedded: false,
                    })
                })
                .collect();
            Task::batch(tasks)
        }
        Message::RunBatchScreenshot => {
            let targets: Vec<String> = state.selected_devices.iter().cloned().collect();
            let tasks: Vec<Task<Message>> = targets
                .into_iter()
                .map(|serial| Task::done(Message::ScreenshotDevice(serial)))
                .collect();
            Task::batch(tasks)
        }
        Message::RunBatchInstallApk => {
            let path = PathBuf::from(state.batch_apk_path.trim());
            let targets: Vec<String> = state.selected_devices.iter().cloned().collect();
            if targets.is_empty() || !path.is_file() {
                state.set_toast("Select devices and a valid APK path", true);
                return Task::none();
            }
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    let mut ok = 0usize;
                    let mut err = 0usize;
                    for s in targets {
                        match adb.install_apk(&s, &path).await {
                            Ok(()) => ok += 1,
                            Err(_) => err += 1,
                        }
                    }
                    format!("Batch install complete: {ok} succeeded, {err} failed")
                },
                Message::BatchOpFinished,
            )
        }
        Message::RunBatchPushFile => {
            let local = PathBuf::from(state.batch_push_local.trim());
            let remote_dir = state.batch_push_remote.trim().trim_end_matches('/').to_string();
            let targets: Vec<String> = state.selected_devices.iter().cloned().collect();
            if targets.is_empty() || !local.is_file() {
                state.set_toast("Select devices and a valid local file", true);
                return Task::none();
            }
            let fname = local
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file.bin")
                .to_string();
            let remote = format!("{remote_dir}/{fname}");
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    let mut ok = 0usize;
                    let mut err = 0usize;
                    for s in targets {
                        match adb
                            .sync_push(&s, &local, &remote, 0o100644, None, CancellationToken::new())
                            .await
                        {
                            Ok(_) => ok += 1,
                            Err(_) => err += 1,
                        }
                    }
                    format!("Batch push complete: {ok} succeeded, {err} failed")
                },
                Message::BatchOpFinished,
            )
        }
        Message::BatchOpFinished(summary) => {
            state.set_toast(summary, false);
            Task::none()
        }

        // === Group Control ===
        Message::SetGroupMaster(master) => {
            state.group_master = master.clone();
            if let Some(m) = master {
                state.group_followers.remove(&m);
                let (mw, mh) = state
                    .device_details
                    .get(&m)
                    .map(|d| (d.screen_width.max(1), d.screen_height.max(1)))
                    .unwrap_or((720, 1280));
                let gc = Arc::clone(&state.group_controller);
                tokio::spawn(async move {
                    gc.lock().await.set_master_size(mw, mh);
                });
            }
            Task::none()
        }
        Message::ToggleGroupFollower(serial, enabled) => {
            if enabled {
                state.group_followers.insert(serial.clone());
                if let Some(chan) = state
                    .active_mirrors
                    .get(&serial)
                    .and_then(|m| m.control.clone())
                {
                    let (w, h) = state
                        .device_details
                        .get(&serial)
                        .map(|d| (d.screen_width.max(1), d.screen_height.max(1)))
                        .unwrap_or((720, 1280));
                    let gc = Arc::clone(&state.group_controller);
                    tokio::spawn(async move {
                        gc.lock().await.upsert_follower(FollowerDevice {
                            serial,
                            channel: chan,
                            width: w,
                            height: h,
                            rotation: 0,
                        });
                    });
                    Task::none()
                } else {
                    connect_control_channel_task(state, serial)
                }
            } else {
                state.group_followers.remove(&serial);
                let gc = Arc::clone(&state.group_controller);
                tokio::spawn(async move {
                    gc.lock().await.remove_follower(&serial);
                });
                Task::none()
            }
        }
        Message::GroupBroadcastKey(keycode) => {
            let gc = Arc::clone(&state.group_controller);
            tokio::spawn(async move {
                let guard = gc.lock().await;
                guard.broadcast_key(AKEY_EVENT_ACTION_DOWN, keycode, 0, 0).await;
                guard.broadcast_key(AKEY_EVENT_ACTION_UP, keycode, 0, 0).await;
            });
            Task::none()
        }
        Message::GroupClipboardDraftChanged(v) => {
            state.group_clipboard_draft = v;
            Task::none()
        }
        Message::GroupBroadcastClipboard => {
            let text = state.group_clipboard_draft.clone();
            let gc = Arc::clone(&state.group_controller);
            tokio::spawn(async move {
                gc.lock().await.broadcast_clipboard(&text, true).await;
            });
            Task::none()
        }
        Message::GroupTextDraftChanged(v) => {
            state.group_text_draft = v;
            Task::none()
        }
        Message::GroupBroadcastText => {
            let text = state.group_text_draft.clone();
            let channels: Vec<escrcpy_scrcpy::ControlChannelHandle> = state
                .group_followers
                .iter()
                .filter_map(|s| state.active_mirrors.get(s)?.control.clone())
                .collect();
            tokio::spawn(async move {
                for ch in channels {
                    let _ = ch.send(ControlMessage::InjectText { text: text.clone() }).await;
                }
            });
            Task::none()
        }
        Message::GroupTouchTest(x, y) => {
            let gc = Arc::clone(&state.group_controller);
            tokio::spawn(async move {
                let guard = gc.lock().await;
                let _ = guard
                    .broadcast_touch(AMOTION_EVENT_ACTION_DOWN, 99, x, y, 1.0)
                    .await;
                let _ = guard
                    .broadcast_touch(AMOTION_EVENT_ACTION_UP, 99, x, y, 0.0)
                    .await;
            });
            Task::none()
        }

        // === App Manager & Shortcuts ===
        Message::OpenAppManager(serial) => {
            state.active_device_serial = Some(serial.clone());
            state.device_subview = DeviceSubView::AppManager(serial.clone());
            Task::done(Message::RefreshApps(serial))
        }
        Message::AppsIncludeSystemChanged(v) => {
            state.apps_include_system = v;
            if let DeviceSubView::AppManager(s) = &state.device_subview {
                return Task::done(Message::RefreshApps(s.clone()));
            }
            Task::none()
        }
        Message::AppsSearchChanged(v) => {
            state.apps_search = v;
            Task::none()
        }
        Message::RefreshApps(serial) => {
            state.apps_loading = true;
            let include_sys = state.apps_include_system;
            let adb = Arc::clone(&state.adb);
            let s_ret = serial.clone();
            Task::perform(
                async move {
                    adb.list_packages(&serial, include_sys)
                        .await
                        .map_err(|e| e.to_string())
                },
                move |res| Message::AppsLoaded(s_ret.clone(), res),
            )
        }
        Message::AppsLoaded(_serial, res) => {
            state.apps_loading = false;
            match res {
                Ok(apps) => state.apps_list = apps,
                Err(e) => state.set_toast(format!("Failed to load packages: {e}"), true),
            }
            Task::none()
        }
        Message::ToggleSelectApp(pkg) => {
            if !state.apps_selected.remove(&pkg) {
                state.apps_selected.insert(pkg);
            }
            Task::none()
        }
        Message::SelectAllApps(checked) => {
            if checked {
                let filter = state.apps_search.trim().to_ascii_lowercase();
                for app in &state.apps_list {
                    if filter.is_empty() || app.package_name.to_ascii_lowercase().contains(&filter) {
                        state.apps_selected.insert(app.package_name.clone());
                    }
                }
            } else {
                state.apps_selected.clear();
            }
            Task::none()
        }
        Message::BatchUninstallApps(serial) => {
            let pkgs: Vec<String> = state.apps_selected.iter().cloned().collect();
            if pkgs.is_empty() {
                return Task::none();
            }
            state.apps_selected.clear();
            let adb = Arc::clone(&state.adb);
            let s_ret = serial.clone();
            let s_refresh = serial.clone();
            Task::perform(
                async move {
                    let mut ok = 0usize;
                    let mut err = 0usize;
                    for pkg in pkgs {
                        match adb.uninstall_package(&serial, &pkg).await {
                            Ok(()) => ok += 1,
                            Err(_) => err += 1,
                        }
                    }
                    format!("Batch uninstall: {ok} succeeded, {err} failed")
                },
                move |msg| Message::ApkOpFinished(format!("{s_ret}: {msg}")),
            )
            .chain(Task::done(Message::RefreshApps(s_refresh)))
        }
        Message::BatchForceStopApps(serial) => {
            let pkgs: Vec<String> = state.apps_selected.iter().cloned().collect();
            if pkgs.is_empty() {
                return Task::none();
            }
            let adb = Arc::clone(&state.adb);
            let s_ret = serial.clone();
            Task::perform(
                async move {
                    let mut ok = 0usize;
                    let mut err = 0usize;
                    for pkg in pkgs {
                        match adb.force_stop_package(&serial, &pkg).await {
                            Ok(()) => ok += 1,
                            Err(_) => err += 1,
                        }
                    }
                    format!("{s_ret}: Force-stopped {ok} app(s), {err} failed")
                },
                Message::ApkOpFinished,
            )
        }
        Message::BatchExtractApks(serial) => {
            let pkgs: Vec<String> = state.apps_selected.iter().cloned().collect();
            if pkgs.is_empty() {
                return Task::none();
            }
            let dest_dir = PathBuf::from(state.apk_extract_dir.trim());
            let adb = Arc::clone(&state.adb);
            let s_ret = serial.clone();
            Task::perform(
                async move {
                    let mut ok = 0usize;
                    let mut err = 0usize;
                    for pkg in pkgs {
                        let dest = dest_dir.join(format!("{pkg}.apk"));
                        match adb.extract_apk(&serial, &pkg, &dest).await {
                            Ok(()) => ok += 1,
                            Err(_) => err += 1,
                        }
                    }
                    format!("{s_ret}: Extracted {ok} APK(s), {err} failed")
                },
                Message::ApkOpFinished,
            )
        }
        Message::ApkInstallPathChanged(v) => {
            state.apk_install_path = v;
            Task::none()
        }
        Message::InstallApk(serial) => {
            let path = PathBuf::from(state.apk_install_path.trim());
            if !path.is_file() {
                state.set_toast("Provide a valid local APK file path", true);
                return Task::none();
            }
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    match adb.install_apk(&serial, &path).await {
                        Ok(()) => format!("Installed {}", path.display()),
                        Err(e) => format!("Install failed: {e}"),
                    }
                },
                Message::ApkOpFinished,
            )
        }
        Message::UninstallApp(serial, pkg) => {
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    match adb.uninstall_package(&serial, &pkg).await {
                        Ok(()) => format!("Uninstalled {pkg}"),
                        Err(e) => format!("Uninstall failed: {e}"),
                    }
                },
                Message::ApkOpFinished,
            )
        }
        Message::ForceStopApp(serial, pkg) => {
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    match adb.force_stop_package(&serial, &pkg).await {
                        Ok(()) => format!("Force-stopped {pkg}"),
                        Err(e) => format!("Force-stop failed: {e}"),
                    }
                },
                Message::ApkOpFinished,
            )
        }
        Message::ApkExtractDirChanged(v) => {
            state.apk_extract_dir = v;
            Task::none()
        }
        Message::ExtractApk(serial, pkg) => {
            let dest_dir = PathBuf::from(state.apk_extract_dir.trim());
            let dest = dest_dir.join(format!("{pkg}.apk"));
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    match adb.extract_apk(&serial, &pkg, &dest).await {
                        Ok(()) => format!("Extracted {pkg} to {}", dest.display()),
                        Err(e) => format!("Extract failed: {e}"),
                    }
                },
                Message::ApkOpFinished,
            )
        }
        Message::ApkOpFinished(msg) => {
            let is_err = msg.contains("failed");
            state.set_toast(msg, is_err);
            Task::none()
        }
        Message::VdSizeChanged(v) => {
            state.vd_size_input = v;
            Task::none()
        }
        Message::LaunchAppVirtualDisplay(serial, pkg) => {
            let mut prefs = state.store.effective_scrcpy(Some(&serial));
            prefs.new_display = Some(state.vd_size_input.trim().to_string());
            prefs.start_app = Some(pkg);
            spawn_scrcpy_with_prefs(state, serial, prefs, false)
        }
        Message::ShortcutNameChanged(v) => {
            state.shortcut_name_input = v;
            Task::none()
        }
        Message::CreateAppShortcut(serial, pkg) => {
            let scrcpy_bin = state
                .store
                .paths
                .resolve_scrcpy_bin(state.store.config.common.scrcpy_dir.as_deref())
                .unwrap_or_else(|| PathBuf::from("scrcpy"));
            let name = if state.shortcut_name_input.trim().is_empty() {
                format!("{pkg} ({serial})")
            } else {
                state.shortcut_name_input.trim().to_string()
            };
            let args = format!(
                "-s {serial} --new-display={} --start-app={pkg}",
                state.vd_size_input.trim()
            );
            let spec = ShortcutSpec::new(name, scrcpy_bin, args, None);
            match escrcpy_platform::create_desktop_shortcut(&spec) {
                Ok(p) => state.set_toast(format!("Shortcut created: {}", p.display()), false),
                Err(e) => state.set_toast(format!("Shortcut creation failed: {e}"), true),
            }
            Task::none()
        }

        // === Keymap Overlay ===
        Message::ToggleKeymapOverlay(serial) => {
            if let Some(ov) = state.keymap_overlays.get(&serial) {
                let id = ov.window_id;
                return close_keymap_overlay_state(state, &serial, id);
            }
            let profile_path = state
                .store
                .paths
                .keymaps_dir
                .join(format!("{serial}.json"));
            let profile = if profile_path.is_file() {
                std::fs::read_to_string(&profile_path)
                    .ok()
                    .and_then(|s| KeymapProfile::from_json_str(&s).ok())
                    .unwrap_or_else(|| default_keymap_profile(&serial))
            } else {
                default_keymap_profile(&serial)
            };
            let (id, open_task) = window::open(window::Settings {
                size: Size::new(420.0, 760.0),
                decorations: false,
                transparent: true,
                level: window::Level::AlwaysOnTop,
                exit_on_close_request: false,
                ..Default::default()
            });
            state
                .windows
                .insert(id, WindowRole::KeymapOverlay(serial.clone()));
            state.keymap_overlays.insert(
                serial.clone(),
                KeymapOverlayState {
                    window_id: id,
                    serial,
                    hwnd: None,
                    edit_mode: true,
                    profile,
                    selected_node: None,
                    dragging_node: None,
                    runtime: None,
                    input_hook: None,
                    profile_path_input: profile_path.to_string_lossy().into_owned(),
                    keybind_vk_input: String::new(),
                    node_label_input: String::new(),
                },
            );
            open_task.map(Message::WindowOpened)
        }
        Message::KeymapToggleEditMode(serial) => toggle_keymap_edit_mode(state, &serial),
        Message::KeymapAddNode(serial, kind) => {
            if let Some(ov) = state.keymap_overlays.get_mut(&serial) {
                match kind {
                    KeymapNodeKind::Tap => {
                        add_tap_node(&mut ov.profile, 0x46, "Action", 0.5, 0.5);
                    }
                    KeymapNodeKind::JoystickWasd => {
                        ov.profile.nodes.push(KeymapNode::JoystickWasd {
                            id: format!("wasd-{}", ov.profile.nodes.len() + 1),
                            up: 0x57,
                            down: 0x53,
                            left: 0x41,
                            right: 0x44,
                            cx: 0.20,
                            cy: 0.72,
                            radius: 0.12,
                        });
                    }
                    KeymapNodeKind::Swipe => {
                        add_swipe_node(&mut ov.profile, 0x51, 0.4, 0.6, 0.4, 0.3, 180);
                    }
                    KeymapNodeKind::CameraLook => {
                        ov.profile.nodes.push(KeymapNode::CameraLook {
                            id: format!("aim-{}", ov.profile.nodes.len() + 1),
                            toggle_key: 0xC0,
                            cx: 0.55,
                            cy: 0.45,
                            sensitivity: 1.0,
                        });
                    }
                    KeymapNodeKind::Macro => {
                        add_macro_node(&mut ov.profile, 0x45);
                    }
                }
                ov.selected_node = Some(ov.profile.nodes.len().saturating_sub(1));
            }
            Task::none()
        }
        Message::KeymapSelectNode(serial, idx) => {
            if let Some(ov) = state.keymap_overlays.get_mut(&serial) {
                ov.selected_node = idx;
                if let Some(i) = idx
                    && let Some(node) = ov.profile.nodes.get(i)
                {
                    let vk = match node {
                        KeymapNode::Tap { key_code, .. }
                        | KeymapNode::Swipe { key_code, .. }
                        | KeymapNode::Macro { key_code, .. } => *key_code,
                        KeymapNode::CameraLook { toggle_key, .. } => *toggle_key,
                        KeymapNode::JoystickWasd { up, .. } => *up,
                    };
                    ov.keybind_vk_input = vk_display_name(vk);
                }
            }
            Task::none()
        }
        Message::KeymapMoveNode(serial, idx, nx, ny) => {
            if let Some(ov) = state.keymap_overlays.get_mut(&serial) {
                move_keymap_node(&mut ov.profile, idx, nx, ny);
            }
            Task::none()
        }
        Message::KeymapDeleteSelected(serial) => {
            if let Some(ov) = state.keymap_overlays.get_mut(&serial)
                && let Some(idx) = ov.selected_node.take()
                && idx < ov.profile.nodes.len()
            {
                ov.profile.nodes.remove(idx);
            }
            Task::none()
        }
        Message::KeymapProfilePathChanged(serial, v) => {
            if let Some(ov) = state.keymap_overlays.get_mut(&serial) {
                ov.profile_path_input = v;
            }
            Task::none()
        }
        Message::KeymapKeybindInputChanged(serial, v) => {
            if let Some(ov) = state.keymap_overlays.get_mut(&serial) {
                ov.keybind_vk_input = v;
            }
            Task::none()
        }
        Message::KeymapNodeLabelInputChanged(serial, v) => {
            if let Some(ov) = state.keymap_overlays.get_mut(&serial) {
                ov.node_label_input = v;
            }
            Task::none()
        }
        Message::KeymapApplyNodeEdit(serial) => {
            if let Some(ov) = state.keymap_overlays.get_mut(&serial)
                && let Some(idx) = ov.selected_node
                && let Some(vk) = parse_vk_input(&ov.keybind_vk_input)
                && let Some(node) = ov.profile.nodes.get_mut(idx)
            {
                match node {
                    KeymapNode::Tap { key_code, .. }
                    | KeymapNode::Swipe { key_code, .. }
                    | KeymapNode::Macro { key_code, .. } => *key_code = vk,
                    KeymapNode::CameraLook { toggle_key, .. } => *toggle_key = vk,
                    KeymapNode::JoystickWasd { up, .. } => *up = vk,
                }
            }
            Task::none()
        }
        Message::KeymapSaveProfile(serial) => {
            if let Some(ov) = state.keymap_overlays.get(&serial) {
                let path = PathBuf::from(ov.profile_path_input.trim());
                let profile = ov.profile.clone();
                tokio::spawn(async move {
                    let _ = profile.save_json(&path).await;
                });
                state.set_toast("Saved keymap profile", false);
            }
            Task::none()
        }
        Message::KeymapLoadProfile(serial) => {
            if let Some(ov) = state.keymap_overlays.get(&serial) {
                let path = PathBuf::from(ov.profile_path_input.trim());
                let s_ret = serial.clone();
                return Task::perform(
                    async move { KeymapProfile::load_json(&path).await.map_err(|e| e.to_string()) },
                    move |res| Message::KeymapProfileLoaded(s_ret.clone(), res),
                );
            }
            Task::none()
        }
        Message::KeymapProfileLoaded(serial, res) => {
            match res {
                Ok(prof) => {
                    if let Some(ov) = state.keymap_overlays.get_mut(&serial) {
                        ov.profile = prof;
                    }
                    state.set_toast("Loaded keymap profile", false);
                }
                Err(e) => state.set_toast(format!("Load keymap failed: {e}"), true),
            }
            Task::none()
        }

        // === Preferences ===
        Message::SelectPrefsCategory(cat) => {
            state.prefs_category = cat;
            if cat == PrefsCategory::RawJson {
                state.raw_json_draft = state.store.to_pretty_json().unwrap_or_default();
            }
            Task::none()
        }
        Message::SetPrefsScope(scope) => {
            state.prefs_scope = scope;
            Task::none()
        }
        Message::UpdateCommonSetting(patch) => {
            let mut rebuild_adb = false;
            let res = state.store.update_and_save(|cfg| {
                apply_common_patch(&mut cfg.common, patch, &mut rebuild_adb);
            });
            if let Err(e) = res {
                state.set_toast(format!("Validation error: {e}"), true);
            } else if rebuild_adb {
                state.rebuild_adb_client();
            }
            Task::none()
        }
        Message::UpdateScrcpyPref(patch) => {
            let scope = state.prefs_scope.clone();
            let res = state.store.update_and_save(|cfg| match &scope {
                PrefsScope::Global => apply_scrcpy_patch(&mut cfg.global_scrcpy, patch),
                PrefsScope::Device(serial) => {
                    let entry = cfg.device_scrcpy.entry(serial.clone()).or_default();
                    apply_scrcpy_patch(entry, patch);
                }
            });
            if let Err(e) = res {
                state.set_toast(format!("Failed to save preference: {e}"), true);
            }
            Task::none()
        }
        Message::RawJsonChanged(v) => {
            state.raw_json_draft = v;
            Task::none()
        }
        Message::ApplyRawJson => {
            match state.store.apply_raw_json(&state.raw_json_draft) {
                Ok(()) => {
                    state.rebuild_adb_client();
                    state.set_toast("Applied and saved raw JSON config", false);
                }
                Err(e) => state.set_toast(format!("Invalid config JSON: {e}"), true),
            }
            Task::none()
        }
        Message::ImportExportPathChanged(v) => {
            state.import_export_path = v;
            Task::none()
        }
        Message::ExportConfigJson => {
            let p = PathBuf::from(state.import_export_path.trim());
            match state.store.export_json(&p) {
                Ok(()) => state.set_toast(format!("Exported config to {}", p.display()), false),
                Err(e) => state.set_toast(format!("Export failed: {e}"), true),
            }
            Task::none()
        }
        Message::ImportConfigJson => {
            let p = PathBuf::from(state.import_export_path.trim());
            match state.store.import_json(&p) {
                Ok(()) => {
                    state.raw_json_draft = state.store.to_pretty_json().unwrap_or_default();
                    state.rebuild_adb_client();
                    state.set_toast(format!("Imported config from {}", p.display()), false);
                }
                Err(e) => state.set_toast(format!("Import failed: {e}"), true),
            }
            Task::none()
        }
        Message::ResetConfigScope(scope) => {
            state.store.reset_scope(scope);
            let _ = state.store.save();
            state.raw_json_draft = state.store.to_pretty_json().unwrap_or_default();
            state.rebuild_adb_client();
            state.set_toast("Configuration scope reset to defaults", false);
            Task::none()
        }
        Message::RestartAdbServer => {
            state.adb_restart_busy = true;
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move { adb.restart_server().await.map_err(|e| e.to_string()) },
                Message::AdbRestartFinished,
            )
        }
        Message::AdbRestartFinished(res) => {
            state.adb_restart_busy = false;
            match res {
                Ok(()) => state.set_toast("ADB server restarted", false),
                Err(e) => state.set_toast(format!("ADB restart failed: {e}"), true),
            }
            Task::done(Message::RefreshDevices)
        }

        // === File Manager (`sync:`) ===
        Message::FilesPathChanged(v) => {
            state.files_path = v;
            Task::none()
        }
        Message::FilesSearchChanged(v) => {
            state.files_search = v;
            Task::none()
        }
        Message::FilesNavigate(path) => {
            state.files_path = path;
            Task::done(Message::FilesRefresh)
        }
        Message::FilesNavigateUp => {
            let trimmed = state.files_path.trim_end_matches('/');
            let parent = match trimmed.rsplit_once('/') {
                Some(("", _)) | None => "/".to_string(),
                Some((p, _)) => p.to_string(),
            };
            state.files_path = parent;
            Task::done(Message::FilesRefresh)
        }
        Message::FilesRefresh => {
            let Some(serial) = state.active_or_first_online_serial() else {
                state.set_toast("No online device selected", true);
                return Task::none();
            };
            state.files_loading = true;
            let remote_dir = state.files_path.clone();
            let adb = Arc::clone(&state.adb);
            let r_ret = remote_dir.clone();
            Task::perform(
                async move {
                    adb.sync_list(&serial, &remote_dir)
                        .await
                        .map_err(|e| e.to_string())
                },
                move |res| Message::FilesListed(r_ret.clone(), res),
            )
        }
        Message::FilesListed(_dir, res) => {
            state.files_loading = false;
            match res {
                Ok(entries) => state.files_entries = entries,
                Err(e) => state.set_toast(format!("sync_list failed: {e}"), true),
            }
            Task::none()
        }
        Message::FilesLocalUploadChanged(v) => {
            state.files_local_upload = v;
            Task::none()
        }
        Message::FilesLocalDownloadDirChanged(v) => {
            state.files_local_download_dir = v;
            Task::none()
        }
        Message::FilesUpload => {
            let Some(serial) = state.active_or_first_online_serial() else {
                return Task::none();
            };
            let local = PathBuf::from(state.files_local_upload.trim());
            if !local.is_file() {
                state.set_toast("Choose an existing local file path to upload", true);
                return Task::none();
            }
            let fname = local
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("upload.bin");
            let base = state.files_path.trim_end_matches('/');
            let remote = format!("{base}/{fname}");
            let cancel = CancellationToken::new();
            state.files_transfer = Some(TransferState {
                label: format!("Uploading {fname} -> {remote}"),
                progress: None,
                cancel: cancel.clone(),
            });
            let adb = Arc::clone(&state.adb);
            Task::run(
                iced::stream::channel(32, async move |mut output| {
                    use iced::futures::SinkExt;
                    let (prog_tx, mut prog_rx) = mpsc::channel(32);
                    let remote_done = remote.clone();
                    let push_fut =
                        adb.sync_push(&serial, &local, &remote, 0o100644, Some(prog_tx), cancel);
                    tokio::pin!(push_fut);
                    let mut done_res = None;
                    loop {
                        tokio::select! {
                            maybe_pr = prog_rx.recv() => {
                                match maybe_pr {
                                    Some(pr) => {
                                        let _ = output.send(Message::FilesTransferProgress(pr)).await;
                                    }
                                    None => {
                                        if done_res.is_some() {
                                            break;
                                        }
                                    }
                                }
                            }
                            res = &mut push_fut, if done_res.is_none() => {
                                done_res = Some(res);
                                // Drain any buffered progress updates then finish
                                while let Ok(pr) = prog_rx.try_recv() {
                                    let _ = output.send(Message::FilesTransferProgress(pr)).await;
                                }
                                break;
                            }
                        }
                    }
                    let final_res = done_res
                        .unwrap_or(Ok(0))
                        .map(|n| format!("Uploaded {n} bytes to {remote_done}"))
                        .map_err(|e| e.to_string());
                    let _ = output.send(Message::FilesTransferFinished(final_res)).await;
                }),
                |msg| msg,
            )
        }
        Message::FilesDownload(remote_path) => {
            let Some(serial) = state.active_or_first_online_serial() else {
                return Task::none();
            };
            let fname = remote_path.rsplit('/').next().unwrap_or("download.bin");
            let local = PathBuf::from(state.files_local_download_dir.trim()).join(fname);
            let cancel = CancellationToken::new();
            state.files_transfer = Some(TransferState {
                label: format!("Downloading {remote_path} -> {}", local.display()),
                progress: None,
                cancel: cancel.clone(),
            });
            let adb = Arc::clone(&state.adb);
            Task::run(
                iced::stream::channel(32, async move |mut output| {
                    use iced::futures::SinkExt;
                    let (prog_tx, mut prog_rx) = mpsc::channel(32);
                    let local_done = local.clone();
                    let pull_fut =
                        adb.sync_pull(&serial, &remote_path, &local, Some(prog_tx), cancel);
                    tokio::pin!(pull_fut);
                    let mut done_res = None;
                    loop {
                        tokio::select! {
                            maybe_pr = prog_rx.recv() => {
                                match maybe_pr {
                                    Some(pr) => {
                                        let _ = output.send(Message::FilesTransferProgress(pr)).await;
                                    }
                                    None => {
                                        if done_res.is_some() {
                                            break;
                                        }
                                    }
                                }
                            }
                            res = &mut pull_fut, if done_res.is_none() => {
                                done_res = Some(res);
                                while let Ok(pr) = prog_rx.try_recv() {
                                    let _ = output.send(Message::FilesTransferProgress(pr)).await;
                                }
                                break;
                            }
                        }
                    }
                    let final_res = done_res
                        .unwrap_or(Ok(0))
                        .map(|n| format!("Downloaded {n} bytes to {}", local_done.display()))
                        .map_err(|e| e.to_string());
                    let _ = output.send(Message::FilesTransferFinished(final_res)).await;
                }),
                |msg| msg,
            )
        }
        Message::FilesTransferProgress(pr) => {
            if let Some(xfer) = &mut state.files_transfer {
                xfer.progress = Some(pr);
            }
            Task::none()
        }
        Message::FilesCancelTransfer => {
            if let Some(xfer) = &state.files_transfer {
                xfer.cancel.cancel();
            }
            Task::none()
        }
        Message::FilesTransferFinished(res) => {
            state.files_transfer = None;
            match res {
                Ok(msg) => {
                    state.set_toast(msg, false);
                    return Task::done(Message::FilesRefresh);
                }
                Err(e) => state.set_toast(format!("Transfer failed: {e}"), true),
            }
            Task::none()
        }
        Message::FilesMkdirNameChanged(v) => {
            state.files_mkdir_name = v;
            Task::none()
        }
        Message::FilesMkdir => {
            let Some(serial) = state.active_or_first_online_serial() else {
                return Task::none();
            };
            let name = state.files_mkdir_name.trim().to_string();
            if name.is_empty() {
                return Task::none();
            }
            let target = format!("{}/{}", state.files_path.trim_end_matches('/'), name);
            state.files_mkdir_name.clear();
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    adb.sync_mkdir(&serial, &target)
                        .await
                        .map(|_| format!("Created {target}"))
                        .map_err(|e| e.to_string())
                },
                Message::FilesOpFinished,
            )
        }
        Message::FilesRenameFromChanged(v) => {
            state.files_rename_from = v.clone();
            if state.files_rename_to.is_empty() {
                state.files_rename_to = v;
            }
            Task::none()
        }
        Message::FilesRenameToChanged(v) => {
            state.files_rename_to = v;
            Task::none()
        }
        Message::FilesRenameOrMove => {
            let Some(serial) = state.active_or_first_online_serial() else {
                return Task::none();
            };
            let from = state.files_rename_from.trim().to_string();
            let to = state.files_rename_to.trim().to_string();
            if from.is_empty() || to.is_empty() {
                return Task::none();
            }
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    adb.sync_rename(&serial, &from, &to)
                        .await
                        .map(|_| format!("Moved {from} -> {to}"))
                        .map_err(|e| e.to_string())
                },
                Message::FilesOpFinished,
            )
        }
        Message::FilesDelete(remote_path, recursive) => {
            let Some(serial) = state.active_or_first_online_serial() else {
                return Task::none();
            };
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    adb.sync_remove(&serial, &remote_path, recursive)
                        .await
                        .map(|_| format!("Deleted {remote_path}"))
                        .map_err(|e| e.to_string())
                },
                Message::FilesOpFinished,
            )
        }
        Message::FilesOpFinished(res) => {
            match res {
                Ok(msg) => {
                    state.set_toast(msg, false);
                    return Task::done(Message::FilesRefresh);
                }
                Err(e) => state.set_toast(format!("File operation failed: {e}"), true),
            }
            Task::none()
        }

        // === Terminal ===
        Message::TerminalConnect(serial) => start_terminal_session(state, serial),
        Message::TerminalDisconnect => {
            if let Some(tx) = state.terminal_tx.take() {
                let _ = tx.send(TerminalCmd::Close);
            }
            state.terminal_connected = false;
            state
                .terminal_buffer
                .push_system_line("\x1b[33m[session closed]\x1b[0m");
            Task::none()
        }
        Message::TerminalStreamEvent(ev) => {
            match ev {
                TerminalEvent::Connected(serial, tx, is_v2) => {
                    state.terminal_serial = Some(serial.clone());
                    state.terminal_tx = Some(tx);
                    state.terminal_connected = true;
                    state.terminal_buffer.push_system_line(&format!(
                        "\x1b[32m[connected to {serial} ({})]\x1b[0m",
                        if is_v2 { "shell,v2" } else { "shell v1" }
                    ));
                }
                TerminalEvent::Chunk(bytes) => {
                    state.terminal_pending_bytes.extend_from_slice(&bytes);
                }
                TerminalEvent::Exited(code) => {
                    state.terminal_connected = false;
                    state.terminal_tx = None;
                    state.terminal_buffer.push_system_line(&format!(
                        "\x1b[33m[shell exited: {:?}]\x1b[0m",
                        code
                    ));
                }
                TerminalEvent::Error(e) => {
                    state.terminal_connected = false;
                    state.terminal_tx = None;
                    state
                        .terminal_buffer
                        .push_system_line(&format!("\x1b[31m[error: {e}]\x1b[0m"));
                }
            }
            Task::none()
        }
        Message::TerminalInputChanged(v) => {
            state.terminal_input = v;
            Task::none()
        }
        Message::TerminalSendLine => {
            let line = state.terminal_input.clone();
            if !line.trim().is_empty() {
                state.terminal_history.push(line.clone());
            }
            state.terminal_history_idx = None;
            state.terminal_input.clear();
            if let Some(tx) = &state.terminal_tx {
                let mut data = line.into_bytes();
                data.push(b'\n');
                let _ = tx.send(TerminalCmd::Write(data));
            } else {
                state.set_toast("Terminal not connected; click Connect Shell first", true);
            }
            Task::none()
        }
        Message::TerminalHistoryUp => {
            if state.terminal_history.is_empty() {
                return Task::none();
            }
            let next = match state.terminal_history_idx {
                None => state.terminal_history.len() - 1,
                Some(i) => i.saturating_sub(1),
            };
            state.terminal_history_idx = Some(next);
            state.terminal_input = state.terminal_history[next].clone();
            Task::none()
        }
        Message::TerminalHistoryDown => {
            if let Some(i) = state.terminal_history_idx {
                if i + 1 < state.terminal_history.len() {
                    state.terminal_history_idx = Some(i + 1);
                    state.terminal_input = state.terminal_history[i + 1].clone();
                } else {
                    state.terminal_history_idx = None;
                    state.terminal_input.clear();
                }
            }
            Task::none()
        }
        Message::TerminalSnippet(cmd) => {
            state.terminal_input = cmd;
            Task::done(Message::TerminalSendLine)
        }
        Message::TerminalClear => {
            state.terminal_buffer.clear();
            state.terminal_pending_bytes.clear();
            Task::none()
        }
        Message::TerminalCopyAll => {
            let text = state.terminal_buffer.export_plain_text();
            iced::clipboard::write(text)
        }

        // === Gnirehtet ===
        Message::GnirehtetStart(serial) => {
            let mgr = Arc::clone(&state.gnirehtet_manager);
            let adb = Arc::clone(&state.adb);
            let force_reinstall = state.store.config.common.gnirehtet_fix;
            let extra = state.store.config.common.gnirehtet_append.clone();
            let s_ret = serial.clone();
            Task::perform(
                async move {
                    let mut guard = mgr.lock().await;
                    let Some(m) = guard.as_mut() else {
                        return Err("gnirehtet binary/APK not found in runtime/".to_string());
                    };
                    m.start_device(&adb, &serial, force_reinstall, &extra)
                        .await
                        .map_err(|e| e.to_string())
                },
                move |res| Message::GnirehtetFinished(s_ret.clone(), res),
            )
        }
        Message::GnirehtetStop(serial) => {
            let mgr = Arc::clone(&state.gnirehtet_manager);
            let s_ret = serial.clone();
            Task::perform(
                async move {
                    let mut guard = mgr.lock().await;
                    if let Some(m) = guard.as_mut() {
                        m.stop_device(&serial).await.map_err(|e| e.to_string())
                    } else {
                        Ok(())
                    }
                },
                move |res| {
                    Message::GnirehtetFinished(s_ret.clone(), res.map(|_| ()))
                },
            )
        }
        Message::GnirehtetFinished(serial, res) => {
            match res {
                Ok(()) => {
                    if !state.gnirehtet_active.remove(&serial) {
                        state.gnirehtet_active.insert(serial.clone());
                    }
                    state.set_toast(format!("Gnirehtet updated for {serial}"), false);
                }
                Err(e) => state.set_toast(format!("Gnirehtet error ({serial}): {e}"), true),
            }
            Task::none()
        }
        Message::GnirehtetToggleFix(v) => {
            let _ = state.store.update_and_save(|cfg| cfg.common.gnirehtet_fix = v);
            Task::none()
        }
        Message::GnirehtetClearLogs => {
            state.gnirehtet_logs.clear();
            Task::none()
        }

        // === Automation & Cron ===
        Message::SelectWorkflow(idx) => {
            if idx < state.workflows.len() {
                state.active_workflow_idx = idx;
            }
            Task::none()
        }
        Message::NewWorkflow => {
            let n = state.workflows.len() + 1;
            state.workflows.push(Workflow::new(
                format!("wf-{n}"),
                format!("Workflow {n}"),
            ));
            state.active_workflow_idx = state.workflows.len() - 1;
            Task::none()
        }
        Message::DeleteWorkflow(idx) => {
            if state.workflows.len() > 1 && idx < state.workflows.len() {
                state.workflows.remove(idx);
                state.active_workflow_idx = state.active_workflow_idx.min(state.workflows.len() - 1);
            }
            Task::none()
        }
        Message::WorkflowNameChanged(v) => {
            if let Some(wf) = state.workflows.get_mut(state.active_workflow_idx) {
                wf.name = v;
            }
            Task::none()
        }
        Message::StepDraftKindChanged(k) => {
            state.step_draft_kind = k;
            Task::none()
        }
        Message::StepDraftXChanged(v) => {
            state.step_draft_x = v;
            Task::none()
        }
        Message::StepDraftYChanged(v) => {
            state.step_draft_y = v;
            Task::none()
        }
        Message::StepDraftX2Changed(v) => {
            state.step_draft_x2 = v;
            Task::none()
        }
        Message::StepDraftY2Changed(v) => {
            state.step_draft_y2 = v;
            Task::none()
        }
        Message::StepDraftArgChanged(v) => {
            state.step_draft_arg = v;
            Task::none()
        }
        Message::StepDraftWaitChanged(v) => {
            state.step_draft_wait_ms = v;
            Task::none()
        }
        Message::AddWorkflowStep => {
            let step = match state.step_draft_kind {
                StepDraftKind::Tap => WorkflowStep::Tap {
                    x: state.step_draft_x.clone(),
                    y: state.step_draft_y.clone(),
                },
                StepDraftKind::Swipe => WorkflowStep::Swipe {
                    x1: state.step_draft_x.clone(),
                    y1: state.step_draft_y.clone(),
                    x2: state.step_draft_x2.clone(),
                    y2: state.step_draft_y2.clone(),
                    duration_ms: state.step_draft_wait_ms.trim().parse().unwrap_or(300),
                },
                StepDraftKind::Wait => WorkflowStep::Wait {
                    ms: state.step_draft_wait_ms.trim().parse().unwrap_or(500),
                },
                StepDraftKind::Shell => WorkflowStep::Shell {
                    command: state.step_draft_arg.clone(),
                },
                StepDraftKind::TextInput => WorkflowStep::TextInput {
                    text: state.step_draft_arg.clone(),
                },
                StepDraftKind::Keycode => WorkflowStep::Keycode {
                    keycode: state.step_draft_arg.trim().parse().unwrap_or(3),
                },
                StepDraftKind::LaunchApp => WorkflowStep::LaunchApp {
                    package: state.step_draft_arg.clone(),
                    force_stop: false,
                },
                StepDraftKind::Screenshot => WorkflowStep::Screenshot {
                    save_dir: state.store.config.common.save_dir.clone(),
                },
            };
            if let Some(wf) = state.workflows.get_mut(state.active_workflow_idx) {
                wf.steps.push(step);
            }
            Task::none()
        }
        Message::RemoveWorkflowStep(idx) => {
            if let Some(wf) = state.workflows.get_mut(state.active_workflow_idx)
                && idx < wf.steps.len()
            {
                wf.steps.remove(idx);
            }
            Task::none()
        }
        Message::BatchCsvChanged(v) => {
            state.batch_csv_text = v;
            Task::none()
        }
        Message::CronExprChanged(v) => {
            state.cron_expr_input = v;
            Task::none()
        }
        Message::RegisterCronJob => {
            let Some(mut wf) = state.workflows.get(state.active_workflow_idx).cloned() else {
                return Task::none();
            };
            wf.cron = Some(state.cron_expr_input.trim().to_string());
            let targets = build_batch_targets(state);
            match state.cron_scheduler.register(
                wf,
                targets,
                Arc::clone(&state.adb),
                state.store.config.common.concurrency_limit,
                state.automation_event_tx.clone(),
            ) {
                Ok(()) => state.set_toast("Cron schedule registered", false),
                Err(e) => state.set_toast(format!("Invalid cron: {e}"), true),
            }
            Task::none()
        }
        Message::UnregisterCronJob(id) => {
            state.cron_scheduler.unregister(&id);
            Task::none()
        }
        Message::DumpUiHierarchy => {
            let Some(serial) = state.active_or_first_online_serial() else {
                state.set_toast("No online device selected", true);
                return Task::none();
            };
            state.ui_dump_loading = true;
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    let xml = dump_ui_hierarchy(&adb, &serial)
                        .await
                        .map_err(|e| e.to_string())?;
                    parse_ui_hierarchy(&xml).map_err(|e| e.to_string())
                },
                Message::UiHierarchyLoaded,
            )
        }
        Message::UiHierarchyLoaded(res) => {
            state.ui_dump_loading = false;
            match res {
                Ok(nodes) => {
                    state.set_toast(format!("Loaded {} UI nodes", nodes.len()), false);
                    state.ui_nodes = nodes;
                }
                Err(e) => state.set_toast(format!("UI dump failed: {e}"), true),
            }
            Task::none()
        }
        Message::PickUiNode(node) => {
            let (cx, cy) = node.center();
            state.step_draft_kind = StepDraftKind::Tap;
            state.step_draft_x = cx.to_string();
            state.step_draft_y = cy.to_string();
            state.set_toast(format!("Picked UI node center ({cx}, {cy})"), false);
            Task::none()
        }
        Message::TemplateB64Changed(v) => {
            state.template_b64_input = v;
            Task::none()
        }
        Message::TemplateThresholdChanged(v) => {
            state.template_threshold_input = v;
            Task::none()
        }
        Message::TemplateRoiChanged(v) => {
            state.template_roi_input = v;
            Task::none()
        }
        Message::TestTemplateMatch => {
            let Some(serial) = state.active_or_first_online_serial() else {
                state.set_toast("No online device selected", true);
                return Task::none();
            };
            let b64 = state.template_b64_input.trim().to_string();
            let threshold = state
                .template_threshold_input
                .trim()
                .parse::<f32>()
                .unwrap_or(0.85);
            let roi = parse_roi(&state.template_roi_input);
            let adb = Arc::clone(&state.adb);
            Task::perform(
                async move {
                    let png = adb.screencap_png(&serial).await.map_err(|e| e.to_string())?;
                    let res = match_template_base64(&png, &b64, roi, threshold)
                        .map_err(|e| e.to_string())?;
                    Ok(match res {
                        Some(m) => format!(
                            "Matched at ({}, {}) {}x{} score={:.4}",
                            m.x, m.y, m.width, m.height, m.score
                        ),
                        None => "No match above threshold".to_string(),
                    })
                },
                Message::TemplateMatchFinished,
            )
        }
        Message::TemplateMatchFinished(res) => {
            match res {
                Ok(msg) => state.template_match_result = Some(msg),
                Err(e) => state.template_match_result = Some(format!("Error: {e}")),
            }
            Task::none()
        }
        Message::RunAutomationWorkflow => {
            let Some(wf) = state.workflows.get(state.active_workflow_idx).cloned() else {
                return Task::none();
            };
            let targets = build_batch_targets(state);
            if targets.is_empty() {
                state.set_toast("No target devices or CSV rows to run", true);
                return Task::none();
            }
            let cancel = CancellationToken::new();
            let control = escrcpy_automation::ExecutionControl::new(cancel);
            state.automation_control = Some(control.clone());
            state.automation_running = true;
            let adb = Arc::clone(&state.adb);
            let limit = state.store.config.common.concurrency_limit;
            let tx = state.automation_event_tx.clone();
            Task::perform(
                async move {
                    BatchRunner::run_with_control(adb, wf, targets, limit, control, tx).await;
                },
                |_| Message::AutomationFinished,
            )
        }
        Message::TogglePauseAutomation => {
            if let Some(ctrl) = &state.automation_control {
                if ctrl.is_paused() {
                    ctrl.resume();
                } else {
                    ctrl.pause();
                }
            }
            Task::none()
        }
        Message::AbortAutomation => {
            if let Some(ctrl) = &state.automation_control {
                ctrl.cancel();
            }
            Task::none()
        }
        Message::AutomationEvents(evs) => {
            for ev in evs {
                let line = match ev {
                    WorkflowEvent::Started {
                        serial,
                        workflow_id,
                    } => format!("[{serial}] started {workflow_id}"),
                    WorkflowEvent::StepProgress {
                        serial,
                        step_index,
                        message,
                    } => format!("[{serial}] step #{}: {message}", step_index + 1),
                    WorkflowEvent::Finished {
                        serial,
                        workflow_id,
                        ok,
                        error,
                    } => format!(
                        "[{serial}] finished {workflow_id}: ok={ok} {}",
                        error.unwrap_or_default()
                    ),
                };
                state.automation_logs.push(line);
                if state.automation_logs.len() > 500 {
                    state.automation_logs.remove(0);
                }
            }
            Task::none()
        }
        Message::AutomationFinished => {
            state.automation_running = false;
            state.automation_control = None;
            Task::none()
        }
        Message::WorkflowJsonPathChanged(v) => {
            state.workflow_json_path = v;
            Task::none()
        }
        Message::ExportWorkflowJson => {
            if let Some(wf) = state.workflows.get(state.active_workflow_idx) {
                let path = PathBuf::from(state.workflow_json_path.trim());
                match wf.save_to_file(&path) {
                    Ok(()) => {
                        state.set_toast(format!("Saved workflow to {}", path.display()), false)
                    }
                    Err(e) => state.set_toast(format!("Export workflow failed: {e}"), true),
                }
            }
            Task::none()
        }
        Message::ImportWorkflowJson => {
            let path = PathBuf::from(state.workflow_json_path.trim());
            match Workflow::load_from_file(&path) {
                Ok(wf) => {
                    state.workflows.push(wf);
                    state.active_workflow_idx = state.workflows.len() - 1;
                    state.set_toast("Imported workflow JSON", false);
                }
                Err(e) => state.set_toast(format!("Import workflow failed: {e}"), true),
            }
            Task::none()
        }

        // === Copilot & MCP ===
        Message::CopilotInputChanged(v) => {
            state.copilot_input = v;
            Task::none()
        }
        Message::CopilotSend => start_copilot_turn(state),
        Message::CopilotStop => {
            if let Some(c) = state.copilot_cancel.take() {
                c.cancel();
            }
            state.copilot_streaming = false;
            Task::none()
        }
        Message::CopilotStreamBatch(evs) => {
            for ev in evs {
                match ev {
                    CopilotStreamEvent::DeltaText(t) => state.copilot_stream_buf.push_str(&t),
                    CopilotStreamEvent::ToolCalling { name, args } => {
                        state.copilot_messages.push(CopilotUiItem {
                            role: "tool".to_string(),
                            title: format!("Tool Call: {name}"),
                            body: serde_json::to_string_pretty(&args).unwrap_or_default(),
                            is_error: false,
                        });
                    }
                    CopilotStreamEvent::ToolFinished { name, ok, summary } => {
                        state.copilot_messages.push(CopilotUiItem {
                            role: "tool".to_string(),
                            title: format!("Tool Result: {name}"),
                            body: summary,
                            is_error: !ok,
                        });
                    }
                    CopilotStreamEvent::Done => {
                        if !state.copilot_stream_buf.is_empty() {
                            let body = std::mem::take(&mut state.copilot_stream_buf);
                            state.copilot_messages.push(CopilotUiItem {
                                role: "assistant".to_string(),
                                title: "Copilot".to_string(),
                                body,
                                is_error: false,
                            });
                        }
                    }
                    CopilotStreamEvent::Error(err) => {
                        state.copilot_messages.push(CopilotUiItem {
                            role: "assistant".to_string(),
                            title: "Copilot Error".to_string(),
                            body: err,
                            is_error: true,
                        });
                    }
                }
            }
            Task::none()
        }
        Message::CopilotTurnDone(res) => {
            state.copilot_streaming = false;
            state.copilot_cancel = None;
            state.copilot_pending_confirm = None;
            if !state.copilot_stream_buf.is_empty() {
                let body = std::mem::take(&mut state.copilot_stream_buf);
                state.copilot_messages.push(CopilotUiItem {
                    role: "assistant".to_string(),
                    title: "Copilot".to_string(),
                    body,
                    is_error: false,
                });
            }
            match res {
                Ok(hist) => state.copilot_history = hist,
                Err(e) => state.set_toast(format!("Copilot failed: {e}"), true),
            }
            Task::none()
        }
        Message::CopilotConfirmPrompt(pending) => {
            state.copilot_pending_confirm = Some(pending);
            Task::none()
        }
        Message::CopilotRespondConfirm(allowed) => {
            if let Some(pending) = state.copilot_pending_confirm.take()
                && let Ok(mut guard) = pending.responder.lock()
                && let Some(tx) = guard.take()
            {
                let _ = tx.send(allowed);
            }
            Task::none()
        }
        Message::CopilotClearChat => {
            state.copilot_messages.clear();
            state.copilot_stream_buf.clear();
            state.copilot_history.truncate(1);
            Task::none()
        }
        Message::SetMcpPermissionTier(tier) => {
            let _ = state
                .store
                .update_and_save(|cfg| cfg.common.mcp_permission = tier);
            Task::none()
        }
        Message::SetMcpHttpPort(port_str) => {
            state.mcp_http_port_draft = port_str.clone();
            if let Ok(port) = port_str.trim().parse::<u16>()
                && port > 0
            {
                let _ = state
                    .store
                    .update_and_save(|cfg| cfg.common.mcp_http_port = port);
            }
            Task::none()
        }
        Message::ToggleMcpHttpServer(enable) => {
            if !enable {
                if let Some(c) = state.mcp_http_cancel.take() {
                    c.cancel();
                }
                state.mcp_http_running = false;
                let _ = state
                    .store
                    .update_and_save(|cfg| cfg.common.mcp_http_enabled = false);
                return Task::none();
            }
            if state.mcp_http_running {
                return Task::none();
            }
            let shutdown = CancellationToken::new();
            state.mcp_http_cancel = Some(shutdown.clone());
            state.mcp_http_running = true;
            let port = state.store.config.common.mcp_http_port;
            let tier = state.store.config.common.mcp_permission;
            let adb = Arc::clone(&state.adb);
            let _ = state
                .store
                .update_and_save(|cfg| cfg.common.mcp_http_enabled = true);
            let ctx = Arc::new(ToolContext {
                adb,
                permission_tier: tier,
                headless: true,
                confirm_prompt: None,
                cancel: shutdown.clone(),
            });
            tokio::spawn(async move {
                if let Err(e) = McpServer::serve_http(ctx, port, shutdown).await {
                    tracing::error!("MCP HTTP/SSE server error: {e}");
                }
            });
            state.set_toast(format!("MCP HTTP/SSE listening on 127.0.0.1:{port}"), false);
            Task::none()
        }
        Message::SelectCopilotProvider(name) => {
            let _ = state.store.update_and_save(|cfg| {
                if let Some(found) = cfg
                    .common
                    .copilot_providers
                    .iter()
                    .find(|p| p.name == name)
                {
                    cfg.common.active_copilot_provider = Some(found.id.clone());
                }
            });
            Task::none()
        }
        Message::CopilotNewProviderNameChanged(v) => {
            state.copilot_new_name = v;
            Task::none()
        }
        Message::CopilotNewProviderKindChanged(k) => {
            state.copilot_new_kind = k;
            state.copilot_new_url = match k {
                CopilotProviderKind::OpenAi => "https://api.openai.com/v1".to_string(),
                CopilotProviderKind::Anthropic => "https://api.anthropic.com".to_string(),
                CopilotProviderKind::Ollama => "http://127.0.0.1:11434".to_string(),
            };
            state.copilot_new_model = match k {
                CopilotProviderKind::OpenAi => "gpt-4o-mini".to_string(),
                CopilotProviderKind::Anthropic => "claude-3-5-sonnet-20241022".to_string(),
                CopilotProviderKind::Ollama => "llama3.1".to_string(),
            };
            Task::none()
        }
        Message::CopilotNewProviderUrlChanged(v) => {
            state.copilot_new_url = v;
            Task::none()
        }
        Message::CopilotNewProviderKeyChanged(v) => {
            state.copilot_new_key = v;
            Task::none()
        }
        Message::CopilotNewProviderModelChanged(v) => {
            state.copilot_new_model = v;
            Task::none()
        }
        Message::SaveCopilotProvider => {
            let id = uuid::Uuid::new_v4().to_string();
            let cfg_item = CopilotProviderConfig {
                id: id.clone(),
                name: state.copilot_new_name.trim().to_string(),
                kind: state.copilot_new_kind,
                base_url: state.copilot_new_url.trim().to_string(),
                api_key: state.copilot_new_key.trim().to_string(),
                model: state.copilot_new_model.trim().to_string(),
            };
            if cfg_item.name.is_empty() || cfg_item.model.is_empty() {
                state.set_toast("Provider name and model are required", true);
                return Task::none();
            }
            let _ = state.store.update_and_save(|cfg| {
                cfg.common.copilot_providers.retain(|p| p.name != cfg_item.name);
                cfg.common.copilot_providers.push(cfg_item);
                cfg.common.active_copilot_provider = Some(id);
            });
            state.set_toast("Saved Copilot provider", false);
            Task::none()
        }
        Message::DeleteCopilotProvider(id) => {
            let _ = state.store.update_and_save(|cfg| {
                cfg.common.copilot_providers.retain(|p| p.id != id);
                if cfg.common.active_copilot_provider.as_deref() == Some(&id) {
                    cfg.common.active_copilot_provider =
                        cfg.common.copilot_providers.first().map(|p| p.id.clone());
                }
            });
            Task::none()
        }
    }
}

fn handle_tick(state: &mut AppState, now: Instant) -> Task<Message> {
    state.anim_time_sec = state.started_at.elapsed().as_secs_f32();

    // Expire toast after 4.5s
    if let Some(toast) = &state.toast
        && now.saturating_duration_since(toast.created_at) >= Duration::from_secs(4)
    {
        state.toast = None;
    }

    // 30fps terminal chunk batching
    if !state.terminal_pending_bytes.is_empty() {
        let bytes = std::mem::take(&mut state.terminal_pending_bytes);
        state.terminal_buffer.push_chunk(&bytes);
    }

    let mut tasks = Vec::new();

    // Drain terminal stream events
    if let Ok(mut guard) = state.terminal_event_rx.lock()
        && let Some(rx) = guard.as_mut()
    {
        while let Ok(ev) = rx.try_recv() {
            tasks.push(Task::done(Message::TerminalStreamEvent(ev)));
        }
    }

    // Drain platform window events (Win32 SetWinEventHook)
    let mut win_events = Vec::new();
    if let Ok(mut guard) = state.mirror_event_rx.lock()
        && let Some(rx) = guard.as_mut()
    {
        while let Ok(ev) = rx.try_recv() {
            win_events.push(ev);
        }
    }
    if !win_events.is_empty() {
        tasks.push(Task::done(Message::PlatformWindowEvents(win_events)));
    }

    // Drain automation events
    let mut auto_events = Vec::new();
    if let Ok(mut guard) = state.automation_event_rx.lock()
        && let Some(rx) = guard.as_mut()
    {
        while let Ok(ev) = rx.try_recv() {
            auto_events.push(ev);
        }
    }
    if !auto_events.is_empty() {
        tasks.push(Task::done(Message::AutomationEvents(auto_events)));
    }

    // Drain copilot stream events
    let mut copilot_evs = Vec::new();
    if let Ok(mut guard) = state.copilot_stream_rx.lock()
        && let Some(rx) = guard.as_mut()
    {
        while let Ok(ev) = rx.try_recv() {
            copilot_evs.push(ev);
        }
    }
    if !copilot_evs.is_empty() {
        tasks.push(Task::done(Message::CopilotStreamBatch(copilot_evs)));
    }

    // Drain copilot confirm prompts
    if let Ok(mut guard) = state.copilot_confirm_rx.lock()
        && let Some(rx) = guard.as_mut()
        && let Ok(pending) = rx.try_recv()
    {
        tasks.push(Task::done(Message::CopilotConfirmPrompt(pending)));
    }

    // Drain Gnirehtet broadcast logs (bounded to 300 lines)
    if let Some(rx) = state.gnirehtet_log_rx.as_mut() {
        loop {
            match rx.try_recv() {
                Ok(line) => {
                    state.gnirehtet_logs.push(line);
                    if state.gnirehtet_logs.len() > 300 {
                        let excess = state.gnirehtet_logs.len() - 300;
                        state.gnirehtet_logs.drain(0..excess);
                    }
                }
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    }

    // EdgeAutoHideController ticks for floating control bars (multi-monitor aware)
    let work_areas = state.platform.work_areas();
    for bar in state.floating_bars.values_mut() {
        let target_bounds = state
            .active_mirrors
            .get(&bar.serial)
            .and_then(|m| m.last_bounds)
            .or(Some(bar.docked_bounds));
        let work_area = select_work_area_for_bounds(&work_areas, target_bounds);
        let next = bar.auto_hide.compute_bounds(bar.docked_bounds, work_area, now);
        if bar.last_applied_bounds != Some(next) {
            bar.last_applied_bounds = Some(next);
            let dpi = state
                .active_mirrors
                .get(&bar.serial)
                .map(|m| m.dpi)
                .unwrap_or(96);
            let (lx, ly, _, _) = next.to_logical(dpi);
            tasks.push(window::move_to(bar.window_id, Point::new(lx, ly)));
        }
    }

    // 60Hz joystick tick for active KeymapOverlay Play mode
    for ov in state.keymap_overlays.values() {
        if !ov.edit_mode
            && let Some(rt) = ov.runtime.clone()
        {
            tokio::spawn(async move {
                let mut guard = rt.lock().await;
                let _ = guard.tick_joystick().await;
            });
        }
    }

    // Tray & Hotkey events
    if let Some(tray) = &state.tray {
        while let Some(ev) = tray.try_recv_event() {
            match ev {
                TrayEvent::MenuAction(ref id) if id == "quit" => {
                    tasks.push(Task::done(Message::QuitApp));
                }
                TrayEvent::Activate | TrayEvent::DoubleClick | TrayEvent::MenuAction(_) => {
                    if let Some(id) = state.main_window_id {
                        tasks.push(window::minimize(id, false));
                        tasks.push(window::gain_focus(id));
                    }
                }
            }
        }
    }
    if let Some(hk) = &state.hotkeys {
        while let Some(_ev) = hk.try_recv_event() {
            if let Some(id) = state.main_window_id {
                tasks.push(window::gain_focus(id));
            }
        }
    }

    if tasks.is_empty() {
        Task::none()
    } else {
        Task::batch(tasks)
    }
}

fn handle_platform_window_events(state: &mut AppState, events: Vec<WindowEvent>) -> Task<Message> {
    let mut tasks = Vec::new();
    let work_areas = state.platform.work_areas();

    for ev in events {
        match ev {
            WindowEvent::MovedOrResized { pid, bounds, dpi } => {
                let work_area = select_work_area_for_bounds(&work_areas, Some(bounds));
                let Some(serial) = state
                    .active_mirrors
                    .values()
                    .find(|m| m.pid == pid)
                    .map(|m| m.serial.clone())
                else {
                    continue;
                };
                if let Some(m) = state.active_mirrors.get_mut(&serial) {
                    m.last_bounds = Some(bounds);
                    m.dpi = dpi;
                }
                if let Some(bar) = state.floating_bars.get_mut(&serial) {
                    let bar_w = bar.docked_bounds.width;
                    let bar_h = bar.docked_bounds.height;
                    let docked_x = if bounds.right() + (bar_w as i32) + 8 <= work_area.right() {
                        bounds.right() + 6
                    } else {
                        (bounds.x - (bar_w as i32) - 6).max(work_area.x)
                    };
                    let docked = WindowBounds::new(docked_x, bounds.y, bar_w, bar_h)
                        .clamp_to_work_area(work_area);
                    bar.docked_bounds = docked;
                    bar.auto_hide
                        .update_dock_from_bounds(docked, work_area, Instant::now());
                    let (lx, ly, _, _) = docked.to_logical(dpi);
                    tasks.push(window::move_to(bar.window_id, Point::new(lx, ly)));
                }
                if let Some(ov) = state.keymap_overlays.get(&serial) {
                    let (lx, ly, lw, lh) = bounds.to_logical(dpi);
                    tasks.push(window::move_to(ov.window_id, Point::new(lx, ly)));
                    tasks.push(window::resize(
                        ov.window_id,
                        Size::new(lw.max(200.0), lh.max(300.0)),
                    ));
                    if let Some(rt) = ov.runtime.clone() {
                        tokio::spawn(async move {
                            rt.lock()
                                .await
                                .set_screen_size(bounds.width as u16, bounds.height as u16);
                        });
                    }
                }
            }
            WindowEvent::ForegroundChanged { .. } => {}
            WindowEvent::Closed { pid } => {
                if let Some(serial) = state
                    .active_mirrors
                    .values()
                    .find(|m| m.pid == pid)
                    .map(|m| m.serial.clone())
                {
                    tasks.push(Task::done(Message::StopMirror(serial)));
                }
            }
        }
    }

    if tasks.is_empty() {
        Task::none()
    } else {
        Task::batch(tasks)
    }
}

fn start_mirror_task(state: &AppState, serial: String, embedded: bool) -> Task<Message> {
    let mut prefs = state.store.effective_scrcpy(Some(&serial));
    if embedded {
        prefs.window_borderless = Some(true);
    }
    spawn_scrcpy_with_prefs(state, serial, prefs, embedded)
}

fn spawn_scrcpy_with_prefs(
    state: &AppState,
    serial: String,
    prefs: escrcpy_config::ScrcpyPreferences,
    embedded: bool,
) -> Task<Message> {
    let Some(scrcpy_bin) = state
        .store
        .paths
        .resolve_scrcpy_bin(state.store.config.common.scrcpy_dir.as_deref())
    else {
        return Task::done(Message::MirrorStarted(Err(
            "scrcpy binary not found (check Preferences or runtime/)".to_string(),
        )));
    };
    let adb_bin = state
        .store
        .paths
        .resolve_adb_bin(state.store.config.common.adb_dir.as_deref());
    let server_jar = state
        .store
        .paths
        .resolve_scrcpy_server(state.store.config.common.scrcpy_dir.as_deref());
    let env_vars = build_scrcpy_env(
        adb_bin.as_deref(),
        server_jar.as_deref(),
        &state.store.config.common.environment_variables,
    );
    let args = ScrcpyCommandBuilder::build_args(
        Some(&serial),
        &prefs,
        &state.store.config.common.scrcpy_append,
    );

    Task::perform(
        async move {
            let proc = ScrcpyProcess::spawn_for_serial(serial.clone(), &scrcpy_bin, &args, &env_vars)
                .await
                .map_err(|e| e.to_string())?;
            let pid = proc.pid;
            Ok(MirrorLaunchOk {
                serial,
                pid,
                process: Arc::new(tokio::sync::Mutex::new(proc)),
                embedded,
            })
        },
        Message::MirrorStarted,
    )
}

fn connect_control_channel_task(state: &AppState, serial: String) -> Task<Message> {
    let Some(server_jar) = state
        .store
        .paths
        .resolve_scrcpy_server(state.store.config.common.scrcpy_dir.as_deref())
    else {
        return Task::none();
    };
    let display_id = state
        .store
        .effective_scrcpy(Some(&serial))
        .display_id
        .unwrap_or(0);
    let adb = Arc::clone(&state.adb);
    let s_ret = serial.clone();
    Task::perform(
        async move {
            ControlChannel::connect_control_only(&adb, &serial, &server_jar, display_id)
                .await
                .map_err(|e| e.to_string())
        },
        move |res| Message::ControlChannelConnected(s_ret.clone(), res),
    )
}

fn handle_floating_action(state: &mut AppState, serial: String, action: String) -> Task<Message> {
    match action.as_str() {
        "files" => {
            state.active_device_serial = Some(serial);
            state.active_tab = NavTab::Files;
            if let Some(id) = state.main_window_id {
                return Task::batch([window::gain_focus(id), Task::done(Message::FilesRefresh)]);
            }
            return Task::done(Message::FilesRefresh);
        }
        "terminal" => {
            state.active_device_serial = Some(serial.clone());
            state.active_tab = NavTab::Terminal;
            let mut tasks = vec![Task::done(Message::TerminalConnect(serial))];
            if let Some(id) = state.main_window_id {
                tasks.push(window::gain_focus(id));
            }
            return Task::batch(tasks);
        }
        "app" => {
            return Task::done(Message::OpenAppManager(serial));
        }
        "install_apk" => {
            return Task::done(Message::OpenAppManager(serial));
        }
        "screenshot" => return Task::done(Message::ScreenshotDevice(serial)),
        "gnirehtet" => {
            if state.gnirehtet_active.contains(&serial) {
                return Task::done(Message::GnirehtetStop(serial));
            } else {
                return Task::done(Message::GnirehtetStart(serial));
            }
        }
        "group_control" => {
            state.active_tab = NavTab::Devices;
            state.device_subview = DeviceSubView::GroupControl;
            return Task::none();
        }
        "keymap" => return Task::done(Message::ToggleKeymapOverlay(serial)),
        _ => {}
    }

    // Dispatch via ControlChannel if connected, else fallback to ADB keyevent
    let ctrl = state
        .active_mirrors
        .get(&serial)
        .and_then(|m| m.control.clone());
    let adb = Arc::clone(&state.adb);
    tokio::spawn(async move {
        if let Some(ch) = ctrl {
            let msg = match action.as_str() {
                "switch" => Some(ControlMessage::InjectKeycode {
                    action: AKEY_EVENT_ACTION_DOWN,
                    keycode: 187,
                    repeat: 0,
                    meta_state: 0,
                }),
                "home" => Some(ControlMessage::InjectKeycode {
                    action: AKEY_EVENT_ACTION_DOWN,
                    keycode: 3,
                    repeat: 0,
                    meta_state: 0,
                }),
                "back" => Some(ControlMessage::BackOrScreenOn {
                    action: AKEY_EVENT_ACTION_DOWN,
                }),
                "screen_off" => Some(ControlMessage::SetDisplayPower { on: false }),
                "notifications" => Some(ControlMessage::ExpandNotificationPanel),
                "power" => Some(ControlMessage::InjectKeycode {
                    action: AKEY_EVENT_ACTION_DOWN,
                    keycode: 26,
                    repeat: 0,
                    meta_state: 0,
                }),
                "rotation" => Some(ControlMessage::RotateDevice),
                "volume_up" => Some(ControlMessage::InjectKeycode {
                    action: AKEY_EVENT_ACTION_DOWN,
                    keycode: 24,
                    repeat: 0,
                    meta_state: 0,
                }),
                "volume_down" => Some(ControlMessage::InjectKeycode {
                    action: AKEY_EVENT_ACTION_DOWN,
                    keycode: 25,
                    repeat: 0,
                    meta_state: 0,
                }),
                "volume_mute" => Some(ControlMessage::InjectKeycode {
                    action: AKEY_EVENT_ACTION_DOWN,
                    keycode: 164,
                    repeat: 0,
                    meta_state: 0,
                }),
                _ => None,
            };
            if let Some(m) = msg {
                let _ = ch.send(m.clone()).await;
                if let ControlMessage::InjectKeycode { keycode, .. } = m {
                    let _ = ch
                        .send(ControlMessage::InjectKeycode {
                            action: AKEY_EVENT_ACTION_UP,
                            keycode,
                            repeat: 0,
                            meta_state: 0,
                        })
                        .await;
                } else if let ControlMessage::BackOrScreenOn { .. } = m {
                    let _ = ch
                        .send(ControlMessage::BackOrScreenOn {
                            action: AKEY_EVENT_ACTION_UP,
                        })
                        .await;
                }
                let _ = ch
                    .send(ControlMessage::GetClipboard {
                        copy_key: COPY_KEY_NONE,
                    })
                    .await;
                return;
            }
        }

        let cmd = match action.as_str() {
            "switch" => Some("input keyevent 187"),
            "home" => Some("input keyevent 3"),
            "back" => Some("input keyevent 4"),
            "power" => Some("input keyevent 26"),
            "volume_up" => Some("input keyevent 24"),
            "volume_down" => Some("input keyevent 25"),
            "volume_mute" => Some("input keyevent 164"),
            "notifications" => Some("cmd statusbar expand-notifications"),
            "reboot" => Some("reboot"),
            _ => None,
        };
        if let Some(c) = cmd {
            let _ = adb.shell_exec(&serial, c).await;
        }
    });

    Task::none()
}

fn toggle_keymap_edit_mode(state: &mut AppState, serial: &str) -> Task<Message> {
    let Some(ov) = state.keymap_overlays.get_mut(serial) else {
        return Task::none();
    };
    let next_edit = !ov.edit_mode;
    ov.edit_mode = next_edit;
    let win_id = ov.window_id;
    let hwnd = ov.hwnd.unwrap_or(0);

    if next_edit {
        // Switching back to Edit Mode: remove hook + release_all() touches + disable passthrough
        if let Some(mut hook) = ov.input_hook.take() {
            hook.stop();
        }
        if let Some(rt) = ov.runtime.take() {
            tokio::spawn(async move {
                let mut guard = rt.lock().await;
                let _ = guard.release_all().await;
            });
        }
        let _ = state.platform.set_click_through(hwnd, false);
        return window::disable_mouse_passthrough(win_id);
    }

    // Switching to Play Mode: enable click-through + attach KeymapRuntime + install_input_hook
    let _ = state.platform.set_click_through(hwnd, true);

    let Some(ctrl) = state
        .active_mirrors
        .get(serial)
        .and_then(|m| m.control.clone())
    else {
        state.set_toast(
            "Start mirror (with control channel) for live Play Mode injection",
            true,
        );
        return window::enable_mouse_passthrough(win_id);
    };

    let (w, h) = state
        .device_details
        .get(serial)
        .map(|d| (d.screen_width.max(1) as u16, d.screen_height.max(1) as u16))
        .unwrap_or((720, 1280));
    let runtime = Arc::new(tokio::sync::Mutex::new(KeymapRuntime::new(
        ov.profile.clone(),
        w,
        h,
        ctrl,
    )));
    ov.runtime = Some(Arc::clone(&runtime));

    let mut watched_vks = Vec::new();
    let mut capture_mouse = false;
    for node in &ov.profile.nodes {
        match node {
            KeymapNode::Tap { key_code, .. }
            | KeymapNode::Swipe { key_code, .. }
            | KeymapNode::Macro { key_code, .. } => watched_vks.push(*key_code),
            KeymapNode::JoystickWasd {
                up,
                down,
                left,
                right,
                ..
            } => watched_vks.extend([*up, *down, *left, *right]),
            KeymapNode::CameraLook { toggle_key, .. } => {
                watched_vks.push(*toggle_key);
                capture_mouse = true;
            }
        }
    }

    let target_pid = state
        .active_mirrors
        .get(serial)
        .map(|m| m.pid)
        .unwrap_or(0);
    let rt_handle = tokio::runtime::Handle::current();
    let rt_cb = Arc::clone(&runtime);
    if let Ok(hook) = state.platform.install_input_hook(
        target_pid,
        hwnd,
        HookFilter {
            watched_vks: watched_vks.clone(),
            capture_mouse_look: capture_mouse,
        },
        Arc::new(move |ev| {
            let rt = Arc::clone(&rt_cb);
            let consumed = match &ev {
                LowLevelInputEvent::KeyDown { vk_code, .. }
                | LowLevelInputEvent::KeyUp { vk_code, .. } => watched_vks.contains(vk_code),
                LowLevelInputEvent::MouseMoveDelta { .. } => capture_mouse,
                LowLevelInputEvent::MouseButton { .. } => false,
            };
            if consumed {
                rt_handle.spawn(async move {
                    let mut guard = rt.lock().await;
                    match ev {
                        LowLevelInputEvent::KeyDown { vk_code, .. } => {
                            let _ = guard.on_key_down(vk_code).await;
                        }
                        LowLevelInputEvent::KeyUp { vk_code, .. } => {
                            let _ = guard.on_key_up(vk_code).await;
                        }
                        LowLevelInputEvent::MouseMoveDelta { dx, dy } => {
                            let _ = guard.on_mouse_delta(dx, dy).await;
                        }
                        LowLevelInputEvent::MouseButton { .. } => {}
                    }
                });
                HookDecision::Consume
            } else {
                HookDecision::PassThrough
            }
        }),
    ) {
        ov.input_hook = Some(hook);
    }

    window::enable_mouse_passthrough(win_id)
}

fn close_keymap_overlay_state(
    state: &mut AppState,
    serial: &str,
    win_id: window::Id,
) -> Task<Message> {
    if let Some(mut ov) = state.keymap_overlays.remove(serial) {
        if let Some(mut hook) = ov.input_hook.take() {
            hook.stop();
        }
        if let Some(rt) = ov.runtime.take() {
            tokio::spawn(async move {
                let mut guard = rt.lock().await;
                let _ = guard.release_all().await;
            });
        }
    }
    state.windows.remove(&win_id);
    window::close(win_id)
}

fn start_terminal_session(state: &mut AppState, serial: String) -> Task<Message> {
    if let Some(tx) = state.terminal_tx.take() {
        let _ = tx.send(TerminalCmd::Close);
    }
    let adb = Arc::clone(&state.adb);
    let ev_tx = state.terminal_event_tx.clone();
    tokio::spawn(async move {
        match adb.shell_interactive(&serial, None).await {
            Ok(mut session) => {
                let is_v2 = session.is_v2;
                let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<TerminalCmd>();
                let _ = ev_tx.send(TerminalEvent::Connected(serial, cmd_tx, is_v2));

                loop {
                    tokio::select! {
                        Some(cmd) = cmd_rx.recv() => {
                            match cmd {
                                TerminalCmd::Write(bytes) => {
                                    if let Err(e) = session.write_bytes(&bytes).await {
                                        let _ = ev_tx.send(TerminalEvent::Error(e.to_string()));
                                        break;
                                    }
                                }
                                TerminalCmd::Resize(c, r) => {
                                    let _ = session.resize(c, r).await;
                                }
                                TerminalCmd::Close => {
                                    let _ = session.close_stdin().await;
                                    break;
                                }
                            }
                        }
                        chunk = session.read_chunk() => {
                            match chunk {
                                Ok(Some(ShellOutputChunk::Stdout(b)))
                                | Ok(Some(ShellOutputChunk::Stderr(b))) => {
                                    let _ = ev_tx.send(TerminalEvent::Chunk(b));
                                }
                                Ok(Some(ShellOutputChunk::Exit(code))) => {
                                    let _ = ev_tx.send(TerminalEvent::Exited(Some(code)));
                                    break;
                                }
                                Ok(None) => {
                                    let _ = ev_tx.send(TerminalEvent::Exited(None));
                                    break;
                                }
                                Err(e) => {
                                    let _ = ev_tx.send(TerminalEvent::Error(e.to_string()));
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            Err(e) => {
                let _ = ev_tx.send(TerminalEvent::Error(e.to_string()));
            }
        }
    });
    Task::none()
}

fn start_copilot_turn(state: &mut AppState) -> Task<Message> {
    let prompt = state.copilot_input.trim().to_string();
    if prompt.is_empty() || state.copilot_streaming {
        return Task::none();
    }
    let Some(provider) = state.active_copilot_provider() else {
        state.set_toast("Configure and save a Copilot provider first", true);
        return Task::none();
    };

    state.copilot_input.clear();
    state.copilot_stream_buf.clear();
    state.copilot_streaming = true;
    state.copilot_messages.push(CopilotUiItem {
        role: "user".to_string(),
        title: "You".to_string(),
        body: prompt.clone(),
        is_error: false,
    });
    state
        .copilot_history
        .push(escrcpy_mcp::CopilotMessage::user(prompt));

    let cancel = CancellationToken::new();
    state.copilot_cancel = Some(cancel.clone());
    let confirm_tx = state.copilot_confirm_tx.clone();
    let confirm_fn: escrcpy_mcp::ConfirmFn = Arc::new(move |tool_name, args| {
        let (tx, rx) = oneshot::channel();
        let _ = confirm_tx.send(PendingToolConfirm {
            tool_name,
            args_pretty: serde_json::to_string_pretty(&args).unwrap_or_default(),
            responder: Arc::new(Mutex::new(Some(tx))),
        });
        rx
    });

    let ctx = Arc::new(ToolContext {
        adb: Arc::clone(&state.adb),
        permission_tier: state.store.config.common.mcp_permission,
        headless: false,
        confirm_prompt: Some(confirm_fn),
        cancel,
    });
    let history = state.copilot_history.clone();
    let stream_tx = state.copilot_stream_tx.clone();

    Task::perform(
        async move {
            let client = CopilotClient::new();
            client
                .run_turn(&provider, history, ctx, stream_tx)
                .await
                .map_err(|e| e.to_string())
        },
        Message::CopilotTurnDone,
    )
}

fn build_batch_targets(state: &AppState) -> Vec<escrcpy_automation::BatchVariableRow> {
    if let Ok(rows) = parse_batch_csv(&state.batch_csv_text)
        && !rows.is_empty()
    {
        return rows;
    }
    let mut serials: Vec<String> = state.selected_devices.iter().cloned().collect();
    if serials.is_empty()
        && let Some(s) = state.active_or_first_online_serial()
    {
        serials.push(s);
    }
    serials
        .into_iter()
        .map(|s| escrcpy_automation::BatchVariableRow {
            device_serial: s,
            vars: HashMap::new(),
        })
        .collect()
}

fn parse_roi(raw: &str) -> Option<(u32, u32, u32, u32)> {
    let nums: Vec<u32> = raw
        .split(',')
        .filter_map(|p| p.trim().parse::<u32>().ok())
        .collect();
    if nums.len() == 4 {
        Some((nums[0], nums[1], nums[2], nums[3]))
    } else {
        None
    }
}

fn parse_vk_input(raw: &str) -> Option<u32> {
    let t = raw.trim();
    if let Some(hex_str) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u32::from_str_radix(hex_str, 16).ok();
    }
    if t.eq_ignore_ascii_case("space") {
        return Some(0x20);
    }
    if t.len() == 1 {
        let ch = t.chars().next()?.to_ascii_uppercase();
        if ch.is_ascii_alphanumeric() {
            return Some(ch as u32);
        }
    }
    t.parse::<u32>().ok()
}

fn opt_path_from_str(s: String) -> Option<PathBuf> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(PathBuf::from(t))
    }
}

fn apply_common_patch(
    c: &mut escrcpy_config::CommonSettings,
    patch: CommonPatch,
    rebuild_adb: &mut bool,
) {
    match patch {
        CommonPatch::AdbHost(v) => {
            c.adb_host = v;
            *rebuild_adb = true;
        }
        CommonPatch::AdbPort(v) => {
            c.adb_port = v;
            *rebuild_adb = true;
        }
        CommonPatch::AdbDir(v) => {
            c.adb_dir = opt_path_from_str(v);
            *rebuild_adb = true;
        }
        CommonPatch::ScrcpyDir(v) => c.scrcpy_dir = opt_path_from_str(v),
        CommonPatch::GnirehtetDir(v) => c.gnirehtet_dir = opt_path_from_str(v),
        CommonPatch::SaveDir(v) => c.save_dir = opt_path_from_str(v),
        CommonPatch::ConcurrencyLimit(v) => c.concurrency_limit = v,
        CommonPatch::ScrcpyAppend(v) => c.scrcpy_append = v,
        CommonPatch::GnirehtetAppend(v) => c.gnirehtet_append = v,
        CommonPatch::EnvVars(v) => c.environment_variables = v,
        CommonPatch::AutoConnect(v) => c.auto_connect = v,
        CommonPatch::AutoMirror(v) => c.auto_mirror = v,
        CommonPatch::FloatControl(v) => c.float_control = v,
        CommonPatch::EdgeHidden(v) => c.edge_hidden = v,
        CommonPatch::EmbeddedMirror(v) => c.embedded_mirror = v,
        CommonPatch::CloseBehavior(v) => c.close_behavior = v,
        CommonPatch::ThemeMode(v) => c.theme = v,
        CommonPatch::Locale(v) => c.language = v,
        CommonPatch::Debug(v) => c.debug = v,
    }
}

fn apply_scrcpy_patch(p: &mut escrcpy_config::ScrcpyPreferences, patch: ScrcpyPatch) {
    match patch {
        ScrcpyPatch::NoVideo(v) => p.no_video = v,
        ScrcpyPatch::VideoSource(v) => p.video_source = v,
        ScrcpyPatch::MaxSize(v) => p.max_size = v,
        ScrcpyPatch::VideoBitRate(v) => p.video_bit_rate = v,
        ScrcpyPatch::MaxFps(v) => p.max_fps = v,
        ScrcpyPatch::VideoCodec(v) => p.video_codec = v,
        ScrcpyPatch::Hwdec(v) => p.hwdec = v,
        ScrcpyPatch::DisplayOrientation(v) => p.display_orientation = v,
        ScrcpyPatch::Crop(v) => p.crop = v,
        ScrcpyPatch::DisplayId(v) => p.display_id = v,
        ScrcpyPatch::RenderFit(v) => p.render_fit = v,
        ScrcpyPatch::NoMipmaps(v) => p.no_mipmaps = v,
        ScrcpyPatch::NoAudio(v) => p.no_audio = v,
        ScrcpyPatch::AudioDup(v) => p.audio_dup = v,
        ScrcpyPatch::AudioSource(v) => p.audio_source = v,
        ScrcpyPatch::AudioCodec(v) => p.audio_codec = v,
        ScrcpyPatch::AudioBitRate(v) => p.audio_bit_rate = v,
        ScrcpyPatch::RequireAudio(v) => p.require_audio = v,
        ScrcpyPatch::WindowTitle(v) => p.window_title = v,
        ScrcpyPatch::WindowX(v) => p.window_x = v,
        ScrcpyPatch::WindowY(v) => p.window_y = v,
        ScrcpyPatch::WindowWidth(v) => p.window_width = v,
        ScrcpyPatch::WindowHeight(v) => p.window_height = v,
        ScrcpyPatch::WindowBorderless(v) => p.window_borderless = v,
        ScrcpyPatch::Fullscreen(v) => p.fullscreen = v,
        ScrcpyPatch::AlwaysOnTop(v) => p.always_on_top = v,
        ScrcpyPatch::DisableScreensaver(v) => p.disable_screensaver = v,
        ScrcpyPatch::NoWindow(v) => p.no_window = v,
        ScrcpyPatch::StayAwake(v) => p.stay_awake = v,
        ScrcpyPatch::TurnScreenOff(v) => p.turn_screen_off = v,
        ScrcpyPatch::PowerOffOnClose(v) => p.power_off_on_close = v,
        ScrcpyPatch::NoPowerOn(v) => p.no_power_on = v,
        ScrcpyPatch::ShowTouches(v) => p.show_touches = v,
        ScrcpyPatch::NoCleanup(v) => p.no_cleanup = v,
        ScrcpyPatch::NoClipboardAutosync(v) => p.no_clipboard_autosync = v,
        ScrcpyPatch::PushTarget(v) => p.push_target = v,
        ScrcpyPatch::NoControl(v) => p.no_control = v,
        ScrcpyPatch::Keyboard(v) => p.keyboard = v,
        ScrcpyPatch::Mouse(v) => p.mouse = v,
        ScrcpyPatch::PreferText(v) => p.prefer_text = v,
        ScrcpyPatch::RawKeyEvents(v) => p.raw_key_events = v,
        ScrcpyPatch::LegacyPaste(v) => p.legacy_paste = v,
        ScrcpyPatch::Gamepad(v) => p.gamepad = v,
        ScrcpyPatch::Otg(v) => p.otg = v,
        ScrcpyPatch::RecordPath(v) => p.record = v.map(PathBuf::from),
        ScrcpyPatch::RecordFormat(v) => p.record_format = v,
        ScrcpyPatch::TimeLimit(v) => p.time_limit = v,
        ScrcpyPatch::NoVideoPlayback(v) => p.no_video_playback = v,
        ScrcpyPatch::NoAudioPlayback(v) => p.no_audio_playback = v,
        ScrcpyPatch::CameraId(v) => p.camera_id = v,
        ScrcpyPatch::CameraFacing(v) => p.camera_facing = v,
        ScrcpyPatch::CameraSize(v) => p.camera_size = v,
        ScrcpyPatch::CameraFps(v) => p.camera_fps = v,
        ScrcpyPatch::CameraTorch(v) => p.camera_torch = v,
        ScrcpyPatch::NewDisplay(v) => p.new_display = v,
        ScrcpyPatch::StartApp(v) => p.start_app = v,
        ScrcpyPatch::DisplayImePolicy(v) => p.display_ime_policy = v,
        ScrcpyPatch::FlexDisplay(v) => p.flex_display = v,
        ScrcpyPatch::NoVdDestroyContent(v) => p.no_vd_destroy_content = v,
        ScrcpyPatch::NoVdSystemDecorations(v) => p.no_vd_system_decorations = v,
    }
}
