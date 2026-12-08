use escrcpy_config::{CloseBehavior, Locale, StorageMode, ThemeMode};
use iced::alignment::Vertical;
use iced::widget::{button, column, container, pick_list, row, scrollable, stack, text};
use iced::{Color, Element, Length, Padding};

use crate::glass::{self, LiquidGlassSpec};
use crate::state::{AppState, Message, NavTab};
use crate::theme::{
    self, ApplePalette, FONT_BOLD, FONT_MEDIUM, FONT_REGULAR, FONT_SEMIBOLD,
};
use crate::ui::{about, automation, copilot_mcp, devices, files, preferences, terminal};

pub fn view<'a>(state: &'a AppState) -> Element<'a, Message> {
    let p = state.palette();
    let sidebar = view_sidebar(state, p);
    let toolbar = view_toolbar(state, p);

    let main_content: Element<'a, Message> = match state.active_tab {
        NavTab::Devices => devices::view(state, p),
        NavTab::Preferences => preferences::view(state, p),
        NavTab::Files => files::view(state, p),
        NavTab::Terminal => terminal::view(state, p),
        NavTab::Automation => automation::view(state, p),
        NavTab::Copilot => copilot_mcp::view(state, p),
        NavTab::About => about::view(state, p),
    };

    let embedded_dock = view_embedded_dock(state, p);

    let body_area = if let Some(dock) = embedded_dock {
        row![
            container(main_content).width(Length::FillPortion(3)).height(Length::Fill),
            dock,
        ]
        .spacing(12)
        .height(Length::Fill)
        .into()
    } else {
        main_content
    };

    let content_column = column![
        toolbar,
        glass::scroll_edge_fade(p),
        container(body_area)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::from([4, 20])),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let base_layout = container(
        row![sidebar, content_column]
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(iced::Background::Color(p.grouped_ground)),
        text_color: Some(p.label),
        ..Default::default()
    });

    let mut layers: Vec<Element<'a, Message>> = vec![base_layout.into()];

    if let Some(toast) = &state.toast {
        let bg = if toast.is_error { p.red } else { p.card_surface };
        let fg = if toast.is_error {
            p.on_red
        } else {
            p.label
        };
        let close_btn: Element<'a, Message> = if toast.is_error {
            button(text("×").font(FONT_BOLD).size(13).color(fg))
                .padding(Padding::from([2, 8]))
                .style(theme::btn_destructive(p))
                .on_press(Message::ClearToast)
                .into()
        } else {
            button(text("×").font(FONT_BOLD).size(13).color(fg))
                .padding(Padding::from([2, 8]))
                .style(theme::btn_secondary(p))
                .on_press(Message::ClearToast)
                .into()
        };
        let banner = container(
            container(
                row![
                    text(&toast.text).font(FONT_MEDIUM).size(12).color(fg),
                    close_btn,
                ]
                .spacing(10)
                .align_y(Vertical::Center),
            )
            .padding(Padding::from([8, 14]))
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(bg)),
                border: iced::Border {
                    color: p.hairline,
                    width: 0.75,
                    radius: iced::border::Radius::from(999.0),
                },
                shadow: iced::Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.22),
                    offset: iced::Vector::new(0.0, 6.0),
                    blur_radius: 18.0,
                },
                ..Default::default()
            }),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Bottom)
        .padding(Padding::from(18));
        layers.push(banner.into());
    }

    if state.close_prompt_open {
        layers.push(view_close_prompt(state, p));
    }

    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_sidebar<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let nav_items: &[(NavTab, &str, &str)] = &[
        (NavTab::Devices, "◈", state.t("nav.devices")),
        (NavTab::Preferences, "⚙", state.t("nav.preferences")),
        (NavTab::Files, "◫", state.t("nav.files")),
        (NavTab::Terminal, "⌘", state.t("nav.terminal")),
        (NavTab::Automation, "⚡", state.t("nav.automation")),
        (NavTab::Copilot, "✦", state.t("nav.copilot")),
        (NavTab::About, "ⓘ", state.t("nav.about")),
    ];

    let mut nav_col = column![].spacing(4);
    for &(tab, icon, label) in nav_items {
        let selected = state.active_tab == tab;
        let icon_color = if selected { p.on_accent } else { p.accent };
        let text_color = if selected { p.on_accent } else { p.label };
        let row_btn = button(
            row![
                text(icon)
                    .font(FONT_SEMIBOLD)
                    .size(14)
                    .color(icon_color)
                    .width(Length::Fixed(20.0)),
                text(label).font(FONT_MEDIUM).size(13).color(text_color),
            ]
            .spacing(10)
            .align_y(Vertical::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([9, 12]))
        .style(theme::btn_sidebar_row(p, selected))
        .on_press(Message::SelectTab(tab));

        nav_col = nav_col.push(row_btn);
    }

    let mode_label = match state.store.paths.mode {
        StorageMode::Portable => state.t("common.portable_mode"),
        StorageMode::Installed => state.t("common.installed_mode"),
    };

    let online_count = state
        .devices
        .iter()
        .filter(|d| d.state == escrcpy_adb::DeviceState::Device)
        .count();

    let sidebar_inner = column![
        column![
            text(state.t("app.title"))
                .font(FONT_BOLD)
                .size(18)
                .color(p.label),
            text(state.t("app.subtitle"))
                .font(FONT_REGULAR)
                .size(11)
                .color(p.secondary_label),
        ]
        .spacing(2)
        .padding(Padding::from([18, 14])),
        scrollable(container(nav_col).padding(Padding::from([4, 10])))
            .height(Length::Fill)
            .style(theme::scrollable_style(p)),
        container(
            column![
                text(format!("{online_count} / {} online", state.devices.len()))
                    .font(FONT_SEMIBOLD)
                    .size(12)
                    .color(p.label),
                text(mode_label)
                    .font(FONT_REGULAR)
                    .size(11)
                    .color(p.secondary_label),
            ]
            .spacing(3),
        )
        .width(Length::Fill)
        .padding(Padding::from([12, 14])),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    glass::glass_panel(
        LiquidGlassSpec::sidebar(p, state.anim_time_sec),
        Length::Fixed(224.0),
        Length::Fill,
        sidebar_inner,
    )
}

fn view_toolbar<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let title = match state.active_tab {
        NavTab::Devices => state.t("nav.devices"),
        NavTab::Preferences => state.t("nav.preferences"),
        NavTab::Files => state.t("nav.files"),
        NavTab::Terminal => state.t("nav.terminal"),
        NavTab::Automation => state.t("nav.automation"),
        NavTab::Copilot => state.t("nav.copilot"),
        NavTab::About => state.t("nav.about"),
    };

    let serials: Vec<String> = state.devices.iter().map(|d| d.serial.clone()).collect();
    let device_picker = pick_list(
        serials,
        state.active_device_serial.clone(),
        Message::SelectActiveDevice,
    )
    .placeholder("No device")
    .padding(Padding::from([6, 10]))
    .text_size(12)
    .style(theme::pick_list_style(p));

    let lang_label = match state.locale() {
        Locale::ZhCn => "中文 / EN",
        Locale::EnUs => "EN / 中文",
    };
    let theme_label = match state.store.config.common.theme {
        ThemeMode::System => "Auto",
        ThemeMode::Light => "Light",
        ThemeMode::Dark => "Dark",
    };

    // Max 1 accented primary action per toolbar per Apple HIG
    let toolbar_inner = row![
        column![
            text(title).font(FONT_SEMIBOLD).size(16).color(p.label),
            text(&state.adb_stream_status)
                .font(FONT_REGULAR)
                .size(11)
                .color(p.secondary_label),
        ]
        .spacing(1)
        .width(Length::Fill),
        device_picker,
        button(text(lang_label).font(FONT_MEDIUM).size(12).color(p.label))
            .padding(Padding::from([6, 10]))
            .style(theme::btn_secondary(p))
            .on_press(Message::ToggleLocale),
        button(text(theme_label).font(FONT_MEDIUM).size(12).color(p.label))
            .padding(Padding::from([6, 10]))
            .style(theme::btn_secondary(p))
            .on_press(Message::CycleTheme),
        button(
            text(state.t("common.refresh"))
                .font(FONT_SEMIBOLD)
                .size(12)
                .color(p.on_accent),
        )
        .padding(Padding::from([6, 14]))
        .style(theme::btn_primary(p))
        .on_press(Message::RefreshDevices),
    ]
    .spacing(8)
    .padding(Padding::from([10, 18]))
    .align_y(Vertical::Center);

    glass::glass_panel(
        LiquidGlassSpec::regular(p, 0.0, state.anim_time_sec),
        Length::Fill,
        Length::Fixed(58.0),
        toolbar_inner,
    )
}

fn view_embedded_dock<'a>(
    state: &'a AppState,
    p: ApplePalette,
) -> Option<Element<'a, Message>> {
    let embedded: Vec<_> = state
        .active_mirrors
        .values()
        .filter(|m| m.is_embedded)
        .collect();
    if embedded.is_empty() {
        return None;
    }

    let mut col = column![
        text("Embedded Mirroring Host")
            .font(FONT_SEMIBOLD)
            .size(13)
            .color(p.label),
        text(if cfg!(windows) {
            "Win32 SetParent dock active"
        } else {
            "Side-by-side host mode (SetParent is Windows-only)"
        })
        .font(FONT_REGULAR)
        .size(11)
        .color(p.secondary_label),
    ]
    .spacing(8);

    for m in embedded {
        let s = m.serial.clone();
        col = col.push(
            container(
                column![
                    text(format!("{} (PID {})", m.serial, m.pid))
                        .font(FONT_MEDIUM)
                        .size(12)
                        .color(p.label),
                    row![
                        button(text(state.t("devices.pop_out")).font(FONT_MEDIUM).size(11))
                            .padding(Padding::from([4, 10]))
                            .style(theme::btn_secondary(p))
                            .on_press(Message::ToggleEmbedMirror(s.clone())),
                        button(
                            text(state.t("devices.stop_mirror"))
                                .font(FONT_SEMIBOLD)
                                .size(11)
                                .color(p.on_red),
                        )
                        .padding(Padding::from([4, 10]))
                        .style(theme::btn_destructive(p))
                        .on_press(Message::StopMirror(s)),
                    ]
                    .spacing(6),
                ]
                .spacing(6),
            )
            .padding(Padding::from(10))
            .width(Length::Fill)
            .style(theme::inset_group_style(p)),
        );
    }

    Some(
        container(col)
            .width(Length::FillPortion(2))
            .height(Length::Fill)
            .padding(Padding::from(14))
            .style(theme::card_style(p))
            .into(),
    )
}

fn view_close_prompt<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let dialog = container(
        column![
            text("Close escrcpy-rs?")
                .font(FONT_BOLD)
                .size(16)
                .color(p.label),
            text("Choose whether closing the workbench minimizes to the system tray or quits all active mirrors.")
                .font(FONT_REGULAR)
                .size(13)
                .color(p.secondary_label),
            row![
                button(text(state.t("common.cancel")).font(FONT_MEDIUM).size(12))
                    .padding(Padding::from([7, 14]))
                    .style(theme::btn_secondary(p))
                    .on_press(Message::DismissClosePrompt),
                button(text("Minimize to Tray").font(FONT_MEDIUM).size(12))
                    .padding(Padding::from([7, 14]))
                    .style(theme::btn_secondary(p))
                    .on_press(Message::ResolveCloseBehavior(CloseBehavior::MinimizeToTray)),
                button(
                    text("Quit")
                        .font(FONT_SEMIBOLD)
                        .size(12)
                        .color(p.on_red),
                )
                .padding(Padding::from([7, 14]))
                .style(theme::btn_destructive(p))
                .on_press(Message::ResolveCloseBehavior(CloseBehavior::Quit)),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .max_width(420),
    )
    .padding(Padding::from(20))
    .style(theme::modal_card_style(p));

    container(dialog)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Center)
        .style(|_| container::Style {
            background: Some(iced::Background::Color(Color::from_rgba(
                0.0, 0.0, 0.0, 0.42,
            ))),
            ..Default::default()
        })
        .into()
}
