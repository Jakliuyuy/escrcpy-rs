pub mod about;
pub mod app_manager;
pub mod automation;
pub mod copilot_mcp;
pub mod devices;
pub mod files;
pub mod floating_bar;
pub mod keymap_overlay;
pub mod main_window;
pub mod preferences;
pub mod terminal;

use iced::alignment::Vertical;
use iced::widget::{button, column, container, row, text};
use iced::{Color, Element, Length, Padding};

use crate::state::Message;
use crate::theme::{
    self, ApplePalette, FONT_MEDIUM, FONT_REGULAR, FONT_SEMIBOLD,
};

pub fn section_header<'a>(p: ApplePalette, title: impl Into<String>) -> Element<'a, Message> {
    text(title.into())
        .font(FONT_SEMIBOLD)
        .size(14)
        .color(p.label)
        .into()
}

pub fn sublabel<'a>(p: ApplePalette, label: impl Into<String>) -> Element<'a, Message> {
    text(label.into())
        .font(FONT_REGULAR)
        .size(12)
        .color(p.secondary_label)
        .into()
}

pub fn card<'a>(
    p: ApplePalette,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .padding(Padding::from(16))
        .width(Length::Fill)
        .style(theme::card_style(p))
        .into()
}

pub fn inset_card<'a>(
    p: ApplePalette,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .padding(Padding::from(12))
        .width(Length::Fill)
        .style(theme::inset_group_style(p))
        .into()
}

pub fn hairline_h<'a>(p: ApplePalette) -> Element<'a, Message> {
    container(iced::widget::space::horizontal())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(theme::hairline_style(p))
        .into()
}

pub fn status_pill<'a>(
    color: Color,
    fg: Color,
    symbol: &str,
    label: &str,
) -> Element<'a, Message> {
    container(
        row![
            text(symbol.to_string()).font(FONT_SEMIBOLD).size(11).color(fg),
            text(label.to_string()).font(FONT_MEDIUM).size(11).color(fg),
        ]
        .spacing(4)
        .align_y(Vertical::Center),
    )
    .padding(Padding::from([3, 8]))
    .style(theme::badge_style(color, fg))
    .into()
}

pub fn primary_btn<'a>(
    p: ApplePalette,
    label: impl Into<String>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let mut b = button(
        text(label.into())
            .font(FONT_SEMIBOLD)
            .size(13)
            .color(p.on_accent),
    )
    .padding(Padding::from([7, 14]))
    .style(theme::btn_primary(p));
    if let Some(msg) = on_press {
        b = b.on_press(msg);
    }
    b.into()
}

pub fn secondary_btn<'a>(
    p: ApplePalette,
    label: impl Into<String>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let mut b = button(
        text(label.into())
            .font(FONT_MEDIUM)
            .size(12)
            .color(p.label),
    )
    .padding(Padding::from([6, 12]))
    .style(theme::btn_secondary(p));
    if let Some(msg) = on_press {
        b = b.on_press(msg);
    }
    b.into()
}

pub fn destructive_btn<'a>(
    p: ApplePalette,
    label: impl Into<String>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let mut b = button(
        text(label.into())
            .font(FONT_SEMIBOLD)
            .size(12)
            .color(Color::WHITE),
    )
    .padding(Padding::from([6, 12]))
    .style(theme::btn_destructive(p));
    if let Some(msg) = on_press {
        b = b.on_press(msg);
    }
    b.into()
}

/// Renders a 3-state (`Inherit` / `On` / `Off`) segmented toggle for per-device scrcpy overrides,
/// or a 2-state (`On` / `Off`) toggle when in global scope.
#[allow(clippy::too_many_arguments)]
pub fn tri_state_row<'a>(
    p: ApplePalette,
    label: &str,
    is_device_scope: bool,
    value: Option<bool>,
    inherit_label: &str,
    on_label: &str,
    off_label: &str,
    on_select: impl Fn(Option<bool>) -> Message + 'a,
) -> Element<'a, Message> {
    let mut segs = row![].spacing(3).align_y(Vertical::Center);
    if is_device_scope {
        segs = segs.push(
            button(text(inherit_label.to_string()).font(FONT_MEDIUM).size(11))
                .padding(Padding::from([4, 9]))
                .style(theme::btn_segment(p, value.is_none()))
                .on_press(on_select(None)),
        );
    }
    segs = segs.push(
        button(text(on_label.to_string()).font(FONT_MEDIUM).size(11))
            .padding(Padding::from([4, 9]))
            .style(theme::btn_segment(p, value == Some(true)))
            .on_press(on_select(Some(true))),
    );
    segs = segs.push(
        button(text(off_label.to_string()).font(FONT_MEDIUM).size(11))
            .padding(Padding::from([4, 9]))
            .style(theme::btn_segment(p, value == Some(false)))
            .on_press(on_select(Some(false))),
    );

    let track = container(segs)
        .padding(Padding::from(2))
        .style(theme::segmented_track_style(p));

    row![
        column![text(label.to_string()).font(FONT_REGULAR).size(13).color(p.label)]
            .width(Length::Fill),
        track,
    ]
    .spacing(12)
    .align_y(Vertical::Center)
    .into()
}
