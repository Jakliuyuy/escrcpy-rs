use iced::alignment::Vertical;
use iced::widget::{column, container, rich_text, row, scrollable, span, text, text_input};
use iced::{Color, Element, Length, Padding};

use crate::state::{AppState, Message};
use crate::theme::{self, ApplePalette, FONT_BOLD, FONT_MEDIUM, FONT_MONO};
use crate::ui;

pub fn view<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let target_serial = state
        .terminal_serial
        .clone()
        .or_else(|| state.active_or_first_online_serial())
        .unwrap_or_default();

    let header_card = ui::card(
        p,
        column![
            row![
                ui::section_header(p, state.t("terminal.title")),
                text(if state.terminal_connected {
                    format!("Connected ({})", state.terminal_serial.as_deref().unwrap_or(""))
                } else {
                    "Disconnected".to_string()
                })
                .font(FONT_MONO)
                .size(11)
                .color(if state.terminal_connected {
                    p.green
                } else {
                    p.secondary_label
                }),
                iced::widget::space::horizontal(),
                if state.terminal_connected {
                    ui::destructive_btn(p, "Disconnect", Some(Message::TerminalDisconnect))
                } else {
                    ui::primary_btn(
                        p,
                        "Connect Shell",
                        if target_serial.is_empty() {
                            None
                        } else {
                            Some(Message::TerminalConnect(target_serial))
                        },
                    )
                },
                ui::secondary_btn(p, state.t("terminal.clear"), Some(Message::TerminalClear)),
                ui::secondary_btn(
                    p,
                    state.t("terminal.copy"),
                    Some(Message::TerminalCopyAll),
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text("Snippets:")
                    .font(FONT_MEDIUM)
                    .size(11)
                    .color(p.secondary_label),
                ui::secondary_btn(
                    p,
                    "Android Ver",
                    Some(Message::TerminalSnippet(
                        "getprop ro.build.version.release".to_string()
                    )),
                ),
                ui::secondary_btn(
                    p,
                    "wm size",
                    Some(Message::TerminalSnippet("wm size".to_string())),
                ),
                ui::secondary_btn(
                    p,
                    "battery",
                    Some(Message::TerminalSnippet("dumpsys battery".to_string())),
                ),
                ui::secondary_btn(
                    p,
                    "ps -A",
                    Some(Message::TerminalSnippet("ps -A | head -n 40".to_string())),
                ),
                ui::secondary_btn(
                    p,
                    "logcat -t 30",
                    Some(Message::TerminalSnippet("logcat -d -t 30".to_string())),
                ),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        ]
        .spacing(10),
    );

    // Terminal output surface (dark charcoal console inside content card)
    let console_bg = if p.appearance.is_dark {
        crate::theme::hex(0x141519)
    } else {
        crate::theme::hex(0x181A20)
    };
    let default_fg = Color::from_rgb8(236, 238, 244);

    let mut lines_col = column![].spacing(2);
    for line in state.terminal_buffer.lines() {
        let spans: Vec<iced::widget::text::Span<'_, ()>> = line
            .spans
            .iter()
            .map(|s| {
                let mut sp = span(s.text.clone())
                    .color(s.fg.unwrap_or(default_fg))
                    .size(12);
                if s.bold {
                    sp = sp.font(FONT_BOLD);
                } else {
                    sp = sp.font(FONT_MONO);
                }
                sp
            })
            .collect();
        lines_col = lines_col.push(rich_text(spans));
    }
    if let Some(pending) = state.terminal_buffer.pending_line() {
        let spans: Vec<iced::widget::text::Span<'_, ()>> = pending
            .spans
            .iter()
            .map(|s| {
                span(s.text.clone())
                    .color(s.fg.unwrap_or(default_fg))
                    .font(FONT_MONO)
                    .size(12)
            })
            .collect();
        lines_col = lines_col.push(rich_text(spans));
    }

    let console_view = container(
        scrollable(container(lines_col).padding(Padding::from(12)).width(Length::Fill))
            .height(Length::Fill)
            .style(theme::scrollable_style(p)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(iced::Background::Color(console_bg)),
        border: iced::Border {
            color: p.hairline,
            width: 0.75,
            radius: iced::border::Radius::from(12.0),
        },
        ..Default::default()
    });

    let input_row = ui::card(
        p,
        row![
            text("$")
                .font(FONT_MONO)
                .size(13)
                .color(p.accent),
            text_input(
                "Enter ADB shell command (Enter to send, Up/Down for history)...",
                &state.terminal_input,
            )
            .on_input(Message::TerminalInputChanged)
            .on_submit(Message::TerminalSendLine)
            .padding(Padding::from([7, 10]))
            .font(FONT_MONO)
            .size(12)
            .style(theme::input_style(p))
            .width(Length::Fill),
            ui::secondary_btn(p, "↑", Some(Message::TerminalHistoryUp)),
            ui::secondary_btn(p, "↓", Some(Message::TerminalHistoryDown)),
            ui::primary_btn(
                p,
                state.t("terminal.send"),
                Some(Message::TerminalSendLine),
            ),
        ]
        .spacing(8)
        .align_y(Vertical::Center),
    );

    column![header_card, console_view, input_row]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
