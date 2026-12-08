use escrcpy_adb::DeviceState;
use escrcpy_config::SavedWindowBounds;
use escrcpy_platform::PlatformWindowHost;
use iced::alignment::Vertical;
use iced::mouse;
use iced::widget::{
    button, canvas, checkbox, column, container, pick_list, qr_code, row, scrollable, text,
    text_input,
};
use iced::{Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Theme};

use crate::state::{AppState, DeviceSubView, Message};
use crate::theme::{
    self, ApplePalette, FONT_MEDIUM, FONT_MONO, FONT_REGULAR, FONT_SEMIBOLD,
};
use crate::ui::{self, app_manager};

pub fn view<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let sub_bar = view_sub_bar(state, p);

    let body: Element<'a, Message> = match &state.device_subview {
        DeviceSubView::Overview => view_overview(state, p),
        DeviceSubView::GridLayout => view_grid_layout(state, p),
        DeviceSubView::AppManager(serial) => app_manager::view(state, p, serial),
        DeviceSubView::GroupControl => view_group_control(state, p),
    };

    column![sub_bar, body]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_sub_bar<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let active_serial = state
        .active_or_first_online_serial()
        .unwrap_or_else(|| "default".to_string());

    let is_overview = matches!(state.device_subview, DeviceSubView::Overview);
    let is_grid = matches!(state.device_subview, DeviceSubView::GridLayout);
    let is_apps = matches!(state.device_subview, DeviceSubView::AppManager(_));
    let is_group = matches!(state.device_subview, DeviceSubView::GroupControl);

    let track = container(
        row![
            button(text(state.t("devices.title")).font(FONT_MEDIUM).size(12))
                .padding(Padding::from([5, 12]))
                .style(theme::btn_segment(p, is_overview))
                .on_press(Message::SetDeviceSubView(DeviceSubView::Overview)),
            button(
                text(state.t("devices.grid_layout"))
                    .font(FONT_MEDIUM)
                    .size(12)
            )
            .padding(Padding::from([5, 12]))
            .style(theme::btn_segment(p, is_grid))
            .on_press(Message::SetDeviceSubView(DeviceSubView::GridLayout)),
            button(text(state.t("devices.apps")).font(FONT_MEDIUM).size(12))
                .padding(Padding::from([5, 12]))
                .style(theme::btn_segment(p, is_apps))
                .on_press(Message::OpenAppManager(active_serial)),
            button(
                text(state.t("devices.group_control"))
                    .font(FONT_MEDIUM)
                    .size(12)
            )
            .padding(Padding::from([5, 12]))
            .style(theme::btn_segment(p, is_group))
            .on_press(Message::SetDeviceSubView(DeviceSubView::GroupControl)),
        ]
        .spacing(4),
    )
    .padding(Padding::from(3))
    .style(theme::segmented_track_style(p));

    row![track, iced::widget::space::horizontal()]
        .align_y(Vertical::Center)
        .into()
}

fn view_overview<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    // 1. Wireless & Pairing & mDNS Card
    let wireless_card = view_wireless_card(state, p);

    // 2. Batch Operations Card
    let batch_card = view_batch_card(state, p);

    // 3. Connected Devices List
    let mut devices_col = column![].spacing(10);
    if state.devices.is_empty() {
        devices_col = devices_col.push(ui::card(
            p,
            column![
                text(state.t("devices.empty"))
                    .font(FONT_MEDIUM)
                    .size(13)
                    .color(p.secondary_label),
                ui::sublabel(
                    p,
                    "ADB endpoint: 127.0.0.1:5037 (smart reuse; live host:track-devices-l stream)",
                ),
            ]
            .spacing(6),
        ));
    } else {
        for dev in &state.devices {
            devices_col = devices_col.push(view_device_card(state, p, dev));
        }
    }

    let mut content_col = column![wireless_card, batch_card, devices_col].spacing(12);
    if !state.gnirehtet_active.is_empty() || !state.gnirehtet_logs.is_empty() {
        content_col = content_col.push(view_gnirehtet_card(state, p));
    }

    scrollable(content_col.padding(Padding {
        top: 0.0,
        right: 4.0,
        bottom: 24.0,
        left: 0.0,
    }))
    .height(Length::Fill)
    .style(theme::scrollable_style(p))
    .into()
}

fn view_gnirehtet_card<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let mut active_row = row![
        ui::section_header(p, "Gnirehtet Reverse Tethering & VPN Logs"),
        iced::widget::space::horizontal(),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    let mut sorted_active: Vec<_> = state.gnirehtet_active.iter().cloned().collect();
    sorted_active.sort();
    for serial in sorted_active {
        active_row = active_row.push(ui::status_pill(
            p.green,
            Color::WHITE,
            "⇄",
            &serial,
        ));
        active_row = active_row.push(ui::secondary_btn(
            p,
            "Stop",
            Some(Message::GnirehtetStop(serial)),
        ));
    }
    active_row = active_row.push(ui::secondary_btn(
        p,
        "Clear Logs",
        Some(Message::GnirehtetClearLogs),
    ));

    let mut log_col = column![].spacing(2);
    if state.gnirehtet_logs.is_empty() {
        log_col = log_col.push(
            text("Waiting for Gnirehtet relay / VPN logs...")
                .font(FONT_MONO)
                .size(11)
                .color(p.secondary_label),
        );
    } else {
        for line in state.gnirehtet_logs.iter().rev().take(60).rev() {
            log_col = log_col.push(
                text(line)
                    .font(FONT_MONO)
                    .size(11)
                    .color(p.label),
            );
        }
    }

    ui::card(
        p,
        column![
            active_row,
            ui::sublabel(
                p,
                "Note: Accept the Android VPN connection prompt on-device the first time Gnirehtet starts.",
            ),
            ui::inset_card(
                p,
                scrollable(log_col)
                    .height(Length::Fixed(120.0))
                    .style(theme::scrollable_style(p)),
            ),
        ]
        .spacing(8),
    )
}

fn view_wireless_card<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let connect_row = row![
        text_input(state.t("devices.wifi_ip_port"), &state.wifi_addr_input)
            .on_input(Message::WifiAddrChanged)
            .on_submit(Message::ConnectWifi)
            .padding(Padding::from([7, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::FillPortion(2)),
        ui::primary_btn(
            p,
            state.t("devices.wifi_connect"),
            Some(Message::ConnectWifi)
        ),
        ui::secondary_btn(
            p,
            if state.mdns_scanning {
                "Scanning..."
            } else {
                state.t("devices.mdns_scan")
            },
            if state.mdns_scanning {
                None
            } else {
                Some(Message::ScanMdns)
            },
        ),
        ui::secondary_btn(
            p,
            state.t("devices.pair_qr"),
            Some(Message::GeneratePairingQr)
        ),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    let pair_row = row![
        text_input("Pairing IP:Port (Android 11+)", &state.pair_addr_input)
            .on_input(Message::PairAddrChanged)
            .padding(Padding::from([7, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::FillPortion(2)),
        text_input(state.t("devices.pair_code"), &state.pair_code_input)
            .on_input(Message::PairCodeChanged)
            .on_submit(Message::PairWireless)
            .padding(Padding::from([7, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::FillPortion(1)),
        ui::secondary_btn(p, state.t("devices.pair"), Some(Message::PairWireless)),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    let mut content = column![
        ui::section_header(p, "Wireless ADB, Pairing & mDNS Discovery"),
        connect_row,
        pair_row,
    ]
    .spacing(10);

    if let Some((payload, qr_data)) = &state.pairing_qr {
        content = content.push(ui::inset_card(
            p,
            row![
                container(qr_code(qr_data).total_size(116))
                    .padding(Padding::from(6))
                    .style(|_| container::Style {
                        background: Some(iced::Background::Color(Color::WHITE)),
                        border: iced::Border {
                            radius: iced::border::Radius::from(8.0),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                column![
                    text("Android 11+ Wireless Debugging QR")
                        .font(FONT_SEMIBOLD)
                        .size(13)
                        .color(p.label),
                    text(format!("Service: {}", payload.service_name))
                        .font(FONT_MONO)
                        .size(11)
                        .color(p.secondary_label),
                    text(format!("Password: {}", payload.password))
                        .font(FONT_MONO)
                        .size(12)
                        .color(p.accent),
                    text(&payload.payload_text)
                        .font(FONT_MONO)
                        .size(10)
                        .color(p.tertiary_label),
                ]
                .spacing(4),
            ]
            .spacing(14)
            .align_y(Vertical::Center),
        ));
    }

    if !state.mdns_candidates.is_empty() {
        let mut mdns_list = column![].spacing(4);
        for cand in &state.mdns_candidates {
            let endpoint = format!("{}:{}", cand.address, cand.port);
            let reach_tag = if cand.reachable { "reachable" } else { "idle" };
            mdns_list = mdns_list.push(
                row![
                    text(format!(
                        "{} ({}) · {} [{}]",
                        cand.name, endpoint, cand.service_type, reach_tag
                    ))
                    .font(FONT_MONO)
                    .size(11)
                    .color(p.label)
                    .width(Length::Fill),
                    ui::secondary_btn(
                        p,
                        "Connect",
                        Some(Message::ConnectMdnsCandidate(endpoint)),
                    ),
                ]
                .spacing(8)
                .align_y(Vertical::Center),
            );
        }
        content = content.push(ui::inset_card(p, mdns_list));
    }

    if !state.store.config.wireless_history.is_empty() {
        let mut hist_row = row![
            text("History:")
                .font(FONT_MEDIUM)
                .size(11)
                .color(p.secondary_label)
        ]
        .spacing(6)
        .align_y(Vertical::Center);
        for ep in state.store.config.wireless_history.iter().take(5) {
            hist_row = hist_row.push(ui::secondary_btn(
                p,
                ep.clone(),
                Some(Message::ConnectMdnsCandidate(ep.clone())),
            ));
        }
        content = content.push(hist_row);
    }

    ui::card(p, content)
}

fn view_batch_card<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let all_checked = !state.devices.is_empty()
        && state
            .devices
            .iter()
            .all(|d| state.selected_devices.contains(&d.serial));

    let row1 = row![
        checkbox(all_checked)
            .label(format!("Select All ({} selected)", state.selected_devices.len()))
            .on_toggle(Message::SelectAllDevices)
            .size(16)
            .text_size(12),
        iced::widget::space::horizontal(),
        ui::secondary_btn(p, "Batch Mirror", Some(Message::RunBatchMirror)),
        ui::secondary_btn(p, "Batch Screenshot", Some(Message::RunBatchScreenshot)),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    let row2 = row![
        text_input("APK path for batch install...", &state.batch_apk_path)
            .on_input(Message::BatchApkPathChanged)
            .padding(Padding::from([6, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::FillPortion(2)),
        ui::secondary_btn(p, "Batch Install APK", Some(Message::RunBatchInstallApk)),
        text_input("Local file to push...", &state.batch_push_local)
            .on_input(Message::BatchPushLocalChanged)
            .padding(Padding::from([6, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::FillPortion(2)),
        text_input("Remote dir", &state.batch_push_remote)
            .on_input(Message::BatchPushRemoteChanged)
            .padding(Padding::from([6, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::FillPortion(1)),
        ui::secondary_btn(p, "Batch Push", Some(Message::RunBatchPushFile)),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    ui::card(
        p,
        column![
            ui::section_header(p, state.t("devices.batch_ops")),
            row1,
            row2,
        ]
        .spacing(8),
    )
}

fn view_device_card<'a>(
    state: &'a AppState,
    p: ApplePalette,
    dev: &'a escrcpy_adb::AdbDeviceSummary,
) -> Element<'a, Message> {
    let serial = dev.serial.clone();
    let is_online = dev.state == DeviceState::Device;
    let is_checked = state.selected_devices.contains(&serial);
    let is_mirroring = state.active_mirrors.contains_key(&serial);
    let is_gnirehtet = state.gnirehtet_active.contains(&serial);

    let (badge_bg, badge_fg, sym, state_txt) = match dev.state {
        DeviceState::Device => (p.green, Color::WHITE, "✓", state.t("devices.state.device")),
        DeviceState::Offline => (p.red, p.on_red, "✕", state.t("devices.state.offline")),
        DeviceState::Unauthorized => (
            p.yellow,
            p.on_yellow,
            "!",
            state.t("devices.state.unauthorized"),
        ),
        DeviceState::Bootloader => (p.indigo, Color::WHITE, "◆", state.t("devices.state.bootloader")),
        DeviceState::Recovery => (p.orange, Color::WHITE, "▲", state.t("devices.state.recovery")),
        DeviceState::Unknown => (p.tertiary_label, Color::WHITE, "?", state.t("devices.state.unknown")),
    };

    let remark = state
        .remark_drafts
        .get(&serial)
        .cloned()
        .or_else(|| {
            state
                .store
                .config
                .devices
                .get(&serial)
                .and_then(|m| m.remark.clone())
        })
        .unwrap_or_default();

    let details_line = if let Some(det) = state.device_details.get(&serial) {
        let batt = det
            .battery_level
            .map(|b| {
                if det.battery_charging {
                    format!("{b}% ⚡")
                } else {
                    format!("{b}%")
                }
            })
            .unwrap_or_else(|| "—".to_string());
        let ip = det.ip_address.as_deref().unwrap_or("—");
        format!(
            "{} {} · Android {} (SDK {}) · {}x{} · Battery {} · IP {}",
            det.manufacturer,
            det.model,
            det.android_version,
            det.sdk_version,
            det.screen_width,
            det.screen_height,
            batt,
            ip
        )
    } else {
        format!(
            "Model: {} · Product: {}",
            dev.model.as_deref().unwrap_or("Unknown"),
            dev.product.as_deref().unwrap_or("—")
        )
    };

    let header = row![
        checkbox(is_checked)
            .on_toggle({
                let s = serial.clone();
                move |b| Message::ToggleSelectDevice(s.clone(), b)
            })
            .size(16),
        column![
            row![
                text(&dev.serial).font(FONT_SEMIBOLD).size(14).color(p.label),
                ui::status_pill(badge_bg, badge_fg, sym, state_txt),
                if dev.is_wifi {
                    ui::status_pill(p.fill_subtle, p.label, "≈", "Wi-Fi")
                } else {
                    ui::status_pill(p.fill_subtle, p.label, "⌁", "USB")
                },
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            text(details_line)
                .font(FONT_REGULAR)
                .size(12)
                .color(p.secondary_label),
        ]
        .spacing(3)
        .width(Length::Fill),
        text_input(state.t("devices.remark"), &remark)
            .on_input({
                let s = serial.clone();
                move |v| Message::RemarkDraftChanged(s.clone(), v)
            })
            .on_submit(Message::SaveRemark(serial.clone()))
            .padding(Padding::from([5, 8]))
            .size(11)
            .style(theme::input_style(p))
            .width(Length::Fixed(130.0)),
    ]
    .spacing(10)
    .align_y(Vertical::Center);

    let mirror_btn: Element<'a, Message> = if is_mirroring {
        ui::destructive_btn(
            p,
            state.t("devices.stop_mirror"),
            Some(Message::StopMirror(serial.clone())),
        )
    } else {
        ui::primary_btn(
            p,
            state.t("devices.mirror"),
            if is_online {
                Some(Message::StartMirror {
                    serial: serial.clone(),
                    embedded: state.store.config.common.embedded_mirror,
                })
            } else {
                None
            },
        )
    };

    let mut actions = row![
        mirror_btn,
        ui::secondary_btn(
            p,
            state.t("devices.mirror_embedded"),
            if is_online {
                Some(Message::StartMirror {
                    serial: serial.clone(),
                    embedded: true,
                })
            } else {
                None
            },
        ),
        ui::secondary_btn(
            p,
            state.t("control.screenshot"),
            if is_online {
                Some(Message::ScreenshotDevice(serial.clone()))
            } else {
                None
            },
        ),
        ui::secondary_btn(
            p,
            state.t("control.files"),
            Some(Message::FloatingAction(serial.clone(), "files".to_string())),
        ),
        ui::secondary_btn(
            p,
            state.t("control.terminal"),
            Some(Message::FloatingAction(
                serial.clone(),
                "terminal".to_string()
            )),
        ),
        ui::secondary_btn(
            p,
            state.t("devices.apps"),
            Some(Message::OpenAppManager(serial.clone())),
        ),
        ui::secondary_btn(
            p,
            if is_gnirehtet {
                "Stop Gnirehtet"
            } else {
                state.t("control.gnirehtet")
            },
            if is_online {
                Some(if is_gnirehtet {
                    Message::GnirehtetStop(serial.clone())
                } else {
                    Message::GnirehtetStart(serial.clone())
                })
            } else {
                None
            },
        ),
        ui::secondary_btn(
            p,
            "Floating Bar",
            Some(Message::ToggleFloatingBar(serial.clone())),
        ),
        ui::secondary_btn(
            p,
            state.t("control.keymap"),
            Some(Message::ToggleKeymapOverlay(serial.clone())),
        ),
    ]
    .spacing(6)
    .align_y(Vertical::Center);

    if !dev.is_wifi && is_online {
        actions = actions.push(ui::secondary_btn(
            p,
            state.t("devices.tcpip"),
            Some(Message::EnableTcpip(serial.clone())),
        ));
    } else if dev.is_wifi {
        actions = actions.push(ui::secondary_btn(
            p,
            state.t("devices.disconnect"),
            Some(Message::DisconnectWifi(serial.clone())),
        ));
    }

    ui::card(p, column![header, ui::hairline_h(p), actions].spacing(10))
}

fn view_grid_layout<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let work_area = state
        .platform
        .work_areas()
        .into_iter()
        .next()
        .unwrap_or_else(|| escrcpy_platform::WindowBounds::new(0, 0, 1920, 1080));

    let controls = ui::card(
        p,
        column![
            row![
                ui::section_header(p, "Visual Multi-Device Grid Layout"),
                iced::widget::space::horizontal(),
                text(format!(
                    "Monitor Work Area: {}x{} ({}, {})",
                    work_area.width, work_area.height, work_area.x, work_area.y
                ))
                .font(FONT_MONO)
                .size(11)
                .color(p.secondary_label),
            ]
            .align_y(Vertical::Center),
            row![
                text(format!("Cols: {}", state.grid_cols))
                    .font(FONT_MEDIUM)
                    .size(12),
                ui::secondary_btn(
                    p,
                    "-",
                    Some(Message::SetGridCols(state.grid_cols.saturating_sub(1).max(1))),
                ),
                ui::secondary_btn(p, "+", Some(Message::SetGridCols((state.grid_cols + 1).min(8)))),
                text(format!("Rows: {}", state.grid_rows))
                    .font(FONT_MEDIUM)
                    .size(12),
                ui::secondary_btn(
                    p,
                    "-",
                    Some(Message::SetGridRows(state.grid_rows.saturating_sub(1).max(1))),
                ),
                ui::secondary_btn(p, "+", Some(Message::SetGridRows((state.grid_rows + 1).min(8)))),
                ui::secondary_btn(p, "Auto-Grid", Some(Message::AutoArrangeGrid)),
                ui::primary_btn(
                    p,
                    "Apply --window-x/y/w/h",
                    Some(Message::ApplyGridToScrcpyConfig),
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text_input("Preset name", &state.grid_preset_name)
                    .on_input(Message::GridPresetNameChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::Fixed(180.0)),
                ui::secondary_btn(p, "Save Preset", Some(Message::SaveGridPreset)),
                pick_list(
                    state
                        .store
                        .config
                        .grid_layouts
                        .iter()
                        .map(|g| g.name.clone())
                        .collect::<Vec<_>>(),
                    None::<String>,
                    Message::LoadGridPreset,
                )
                .placeholder("Load preset...")
                .padding(Padding::from([6, 10]))
                .text_size(12)
                .style(theme::pick_list_style(p)),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ]
        .spacing(10),
    );

    let canvas_widget = ui::card(
        p,
        container(
            canvas(GridCanvasProgram {
                palette: p,
                work_area,
                bounds_map: state.grid_bounds.clone(),
            })
            .width(Length::Fill)
            .height(Length::Fixed(420.0)),
        )
        .width(Length::Fill),
    );

    column![controls, canvas_widget]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[derive(Debug, Default)]
struct GridCanvasDrag {
    active_serial: Option<String>,
    resizing: bool,
    start_cursor: Point,
    start_bounds: SavedWindowBounds,
}

struct GridCanvasProgram {
    palette: ApplePalette,
    work_area: escrcpy_platform::WindowBounds,
    bounds_map: std::collections::HashMap<String, SavedWindowBounds>,
}

impl canvas::Program<Message> for GridCanvasProgram {
    type State = GridCanvasDrag;

    fn update(
        &self,
        drag: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let Some(pos) = cursor.position_in(bounds) else {
            if matches!(event, canvas::Event::Mouse(mouse::Event::ButtonReleased(_))) {
                drag.active_serial = None;
            }
            return None;
        };

        let sx = bounds.width.max(1.0) / self.work_area.width.max(1) as f32;
        let sy = bounds.height.max(1.0) / self.work_area.height.max(1) as f32;
        let scale = sx.min(sy);

        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                for (serial, b) in &self.bounds_map {
                    let rx = (b.x - self.work_area.x) as f32 * scale;
                    let ry = (b.y - self.work_area.y) as f32 * scale;
                    let rw = b.width as f32 * scale;
                    let rh = b.height as f32 * scale;
                    let rect = Rectangle::new(Point::new(rx, ry), Size::new(rw, rh));
                    if rect.contains(pos) {
                        let corner = Rectangle::new(
                            Point::new(rx + rw - 16.0, ry + rh - 16.0),
                            Size::new(16.0, 16.0),
                        );
                        drag.active_serial = Some(serial.clone());
                        drag.resizing = corner.contains(pos);
                        drag.start_cursor = pos;
                        drag.start_bounds = *b;
                        return Some(canvas::Action::capture());
                    }
                }
                None
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let serial = drag.active_serial.clone()?;
                let dx_px = ((pos.x - drag.start_cursor.x) / scale).round() as i32;
                let dy_px = ((pos.y - drag.start_cursor.y) / scale).round() as i32;
                if drag.resizing {
                    let nw = (drag.start_bounds.width as i32 + dx_px).max(160) as u32;
                    let nh = (drag.start_bounds.height as i32 + dy_px).max(200) as u32;
                    Some(canvas::Action::publish(Message::ResizeGridItem(
                        serial, nw, nh,
                    )))
                } else {
                    let nx = drag.start_bounds.x + dx_px;
                    let ny = drag.start_bounds.y + dy_px;
                    Some(canvas::Action::publish(Message::MoveGridItem(
                        serial, nx, ny,
                    )))
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                drag.active_serial = None;
                None
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _drag: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let p = self.palette;

        let sx = bounds.width.max(1.0) / self.work_area.width.max(1) as f32;
        let sy = bounds.height.max(1.0) / self.work_area.height.max(1) as f32;
        let scale = sx.min(sy);
        let area_w = self.work_area.width as f32 * scale;
        let area_h = self.work_area.height as f32 * scale;

        let bg_rect = canvas::Path::rectangle(Point::ORIGIN, Size::new(area_w, area_h));
        frame.fill(&bg_rect, p.secondary_surface);
        frame.stroke(
            &bg_rect,
            canvas::Stroke::default().with_color(p.hairline).with_width(1.0),
        );

        let mut keys: Vec<_> = self.bounds_map.keys().cloned().collect();
        keys.sort();
        for serial in keys {
            if let Some(b) = self.bounds_map.get(&serial) {
                let rx = (b.x - self.work_area.x) as f32 * scale;
                let ry = (b.y - self.work_area.y) as f32 * scale;
                let rw = (b.width as f32 * scale).max(24.0);
                let rh = (b.height as f32 * scale).max(24.0);

                let tile = canvas::Path::rounded_rectangle(
                    Point::new(rx, ry),
                    Size::new(rw, rh),
                    8.0.into(),
                );
                frame.fill(
                    &tile,
                    Color {
                        a: 0.22,
                        ..p.accent
                    },
                );
                frame.stroke(
                    &tile,
                    canvas::Stroke::default().with_color(p.accent).with_width(1.5),
                );

                // Resize handle indicator in bottom-right corner
                let handle = canvas::Path::circle(Point::new(rx + rw - 7.0, ry + rh - 7.0), 4.0);
                frame.fill(&handle, p.accent);

                frame.fill_text(canvas::Text {
                    content: format!("{serial}\n{}x{} @ ({},{})", b.width, b.height, b.x, b.y),
                    position: Point::new(rx + 8.0, ry + 8.0),
                    color: p.label,
                    size: 11.0.into(),
                    ..Default::default()
                });
            }
        }

        vec![frame.into_geometry()]
    }
}

fn view_group_control<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let online: Vec<_> = state
        .devices
        .iter()
        .filter(|d| d.state == DeviceState::Device)
        .map(|d| d.serial.clone())
        .collect();

    let master_picker = pick_list(
        online.clone(),
        state.group_master.clone(),
        |s| Message::SetGroupMaster(Some(s)),
    )
    .placeholder("Select master device...")
    .padding(Padding::from([6, 10]))
    .text_size(12)
    .style(theme::pick_list_style(p));

    let mut followers_col = column![].spacing(6);
    for serial in &online {
        if state.group_master.as_deref() == Some(serial.as_str()) {
            continue;
        }
        let checked = state.group_followers.contains(serial);
        let has_chan = state
            .active_mirrors
            .get(serial)
            .and_then(|m| m.control.as_ref())
            .is_some();
        let s = serial.clone();
        followers_col = followers_col.push(
            row![
                checkbox(checked)
                    .label(serial.clone())
                    .on_toggle(move |b| Message::ToggleGroupFollower(s.clone(), b))
                    .size(16)
                    .text_size(12),
                iced::widget::space::horizontal(),
                text(if has_chan {
                    "scrcpy-server control-only connected"
                } else {
                    "will connect control-only on select"
                })
                .font(FONT_MONO)
                .size(11)
                .color(if has_chan { p.green } else { p.secondary_label }),
            ]
            .align_y(Vertical::Center),
        );
    }

    let setup_card = ui::card(
        p,
        column![
            ui::section_header(p, "Group Control Topology (sub-5ms scrcpy-server control-only fanout)"),
            row![
                text(state.t("devices.group_master"))
                    .font(FONT_MEDIUM)
                    .size(12)
                    .color(p.label),
                master_picker,
                ui::secondary_btn(p, "Clear Master", Some(Message::SetGroupMaster(None))),
            ]
            .spacing(10)
            .align_y(Vertical::Center),
            ui::hairline_h(p),
            text(format!(
                "{} ({} selected):",
                state.t("devices.group_follower"),
                state.group_followers.len()
            ))
            .font(FONT_MEDIUM)
            .size(12)
            .color(p.secondary_label),
            followers_col,
        ]
        .spacing(10),
    );

    let broadcast_card = ui::card(
        p,
        column![
            ui::section_header(p, "Broadcast Actions to All Followers"),
            row![
                ui::secondary_btn(p, "Home (3)", Some(Message::GroupBroadcastKey(3))),
                ui::secondary_btn(p, "Back (4)", Some(Message::GroupBroadcastKey(4))),
                ui::secondary_btn(p, "App Switch (187)", Some(Message::GroupBroadcastKey(187))),
                ui::secondary_btn(p, "Power (26)", Some(Message::GroupBroadcastKey(26))),
                ui::secondary_btn(p, "Vol + (24)", Some(Message::GroupBroadcastKey(24))),
                ui::secondary_btn(p, "Vol - (25)", Some(Message::GroupBroadcastKey(25))),
                ui::primary_btn(
                    p,
                    "Normalized Center Tap",
                    Some(Message::GroupTouchTest(360, 640)),
                ),
            ]
            .spacing(6),
            row![
                text_input("Clipboard text to broadcast...", &state.group_clipboard_draft)
                    .on_input(Message::GroupClipboardDraftChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::Fill),
                ui::secondary_btn(
                    p,
                    "Sync & Paste Clipboard",
                    Some(Message::GroupBroadcastClipboard),
                ),
            ]
            .spacing(8),
            row![
                text_input("ASCII/UTF-8 text to inject...", &state.group_text_draft)
                    .on_input(Message::GroupTextDraftChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::Fill),
                ui::secondary_btn(p, "Inject Text", Some(Message::GroupBroadcastText)),
            ]
            .spacing(8),
        ]
        .spacing(10),
    );

    scrollable(column![setup_card, broadcast_card].spacing(12))
        .height(Length::Fill)
        .style(theme::scrollable_style(p))
        .into()
}
