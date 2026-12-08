use iced::alignment::Vertical;
use iced::widget::{button, column, container, mouse_area, row, text};
use iced::{Color, Element, Length, Padding};

use crate::glass::{self, LiquidGlassSpec};
use crate::state::{AppState, FloatingBarState, Message};
use crate::theme::{self, ApplePalette, FONT_MEDIUM, FONT_SEMIBOLD};

const PAGE_SIZE: usize = 7;

pub fn view<'a>(
    state: &'a AppState,
    bar: &'a FloatingBarState,
    p: ApplePalette,
) -> Element<'a, Message> {
    let layout = &state.store.config.common.control_bar_layout;
    let total_pages = layout.len().max(1).div_ceil(PAGE_SIZE);
    let page = bar.page.min(total_pages.saturating_sub(1));
    let start = page * PAGE_SIZE;
    let end = (start + PAGE_SIZE).min(layout.len());

    let serial = bar.serial.clone();

    let header = row![
        text(&bar.serial)
            .font(FONT_SEMIBOLD)
            .size(11)
            .color(Color::WHITE)
            .width(Length::Fill),
        button(
            text(if bar.pinned { "📌" } else { "📍" })
                .size(11)
                .color(Color::WHITE),
        )
        .padding(Padding::from([3, 6]))
        .style(theme::btn_clear_glass_chip(p, bar.pinned))
        .on_press(Message::FloatingTogglePin(serial.clone())),
        button(text("×").font(FONT_SEMIBOLD).size(12).color(Color::WHITE))
            .padding(Padding::from([2, 7]))
            .style(theme::btn_clear_glass_chip(p, false))
            .on_press(Message::ToggleFloatingBar(serial.clone())),
    ]
    .spacing(4)
    .align_y(Vertical::Center);

    let mut actions_col = column![].spacing(4);
    for (idx, id) in layout[start..end].iter().enumerate() {
        let abs_idx = start + idx;
        let (icon, i18n_key) = action_meta(id);
        let label = state.t(i18n_key);
        let is_selected_reorder = bar.reorder_selected == Some(abs_idx);

        let action_btn = button(
            row![
                text(icon)
                    .font(FONT_SEMIBOLD)
                    .size(12)
                    .color(Color::WHITE)
                    .width(Length::Fixed(16.0)),
                text(if label.is_empty() { id.as_str() } else { label })
                    .font(FONT_MEDIUM)
                    .size(11)
                    .color(Color::WHITE)
                    .width(Length::Fill),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([6, 10]))
        .style(theme::btn_clear_glass_chip(p, is_selected_reorder))
        .on_press(if bar.reorder_selected.is_some() {
            Message::FloatingReorderClick(serial.clone(), abs_idx)
        } else {
            Message::FloatingAction(serial.clone(), id.clone())
        });

        let swap_btn = button(
            text(if is_selected_reorder { "⇄" } else { "↕" })
                .size(11)
                .color(Color::from_rgba(1.0, 1.0, 1.0, 0.85)),
        )
        .padding(Padding::from([5, 6]))
        .style(theme::btn_clear_glass_chip(p, is_selected_reorder))
        .on_press(Message::FloatingReorderClick(serial.clone(), abs_idx));

        actions_col = actions_col.push(
            row![action_btn, swap_btn]
                .spacing(4)
                .align_y(Vertical::Center),
        );
    }

    let pager = row![
        button(text("‹").font(FONT_SEMIBOLD).size(13).color(Color::WHITE))
            .padding(Padding::from([4, 10]))
            .style(theme::btn_clear_glass_chip(p, false))
            .on_press(Message::FloatingPage(serial.clone(), -1)),
        text(format!("{}/{}", page + 1, total_pages))
            .font(FONT_MEDIUM)
            .size(11)
            .color(Color::WHITE),
        button(text("›").font(FONT_SEMIBOLD).size(13).color(Color::WHITE))
            .padding(Padding::from([4, 10]))
            .style(theme::btn_clear_glass_chip(p, false))
            .on_press(Message::FloatingPage(serial.clone(), 1)),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    let capsule_body = container(
        column![header, actions_col, iced::widget::space::vertical(), pager]
            .spacing(8)
            .padding(Padding::from(10))
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill);

    let glass_capsule = glass::glass_panel(
        LiquidGlassSpec::clear_capsule(p, 22.0, state.anim_time_sec),
        Length::Fill,
        Length::Fill,
        capsule_body,
    );

    mouse_area(glass_capsule)
        .on_enter(Message::FloatingPointerEntered(serial.clone()))
        .on_exit(Message::FloatingPointerLeft(serial))
        .into()
}

fn action_meta(id: &str) -> (&'static str, &'static str) {
    match id {
        "switch" => ("▢", "control.switch"),
        "home" => ("⌂", "control.home"),
        "back" => ("◁", "control.back"),
        "app" => ("⊞", "control.app"),
        "screen_off" => ("◐", "control.screen_off"),
        "notifications" => ("🔔", "control.notifications"),
        "power" => ("⏻", "control.power"),
        "rotation" => ("↻", "control.rotation"),
        "volume_up" => ("🔊", "control.volume_up"),
        "volume_down" => ("🔉", "control.volume_down"),
        "volume_mute" => ("🔇", "control.volume_mute"),
        "screenshot" => ("📷", "control.screenshot"),
        "reboot" => ("⟳", "control.reboot"),
        "install_apk" => ("📦", "control.install_apk"),
        "files" => ("📁", "control.files"),
        "terminal" => ("⌘", "control.terminal"),
        "gnirehtet" => ("⇄", "control.gnirehtet"),
        "group_control" => ("◈", "control.group_control"),
        "keymap" => ("🎮", "control.keymap"),
        _ => ("•", "control.home"),
    }
}
