use escrcpy_config::{CopilotProviderKind, McpPermissionTier};
use iced::alignment::Vertical;
use iced::widget::{button, column, container, pick_list, row, scrollable, text, text_input};
use iced::{Color, Element, Length, Padding};

use crate::state::{AppState, Message};
use crate::theme::{self, ApplePalette, FONT_BOLD, FONT_MEDIUM, FONT_MONO, FONT_REGULAR, FONT_SEMIBOLD};
use crate::ui;

pub fn view<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let mcp_card = view_mcp_panel(state, p);
    let provider_card = view_provider_panel(state, p);
    let chat_card = view_chat_panel(state, p);

    let mut content = column![mcp_card, provider_card, chat_card]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(pending) = &state.copilot_pending_confirm {
        let modal = ui::card(
            p,
            column![
                text(format!("Approve Tool Execution: {}", pending.tool_name))
                    .font(FONT_BOLD)
                    .size(14)
                    .color(p.orange),
                text("This tool exceeds the current permission tier and requires explicit confirmation:")
                    .font(FONT_REGULAR)
                    .size(12)
                    .color(p.secondary_label),
                ui::inset_card(
                    p,
                    text(&pending.args_pretty)
                        .font(FONT_MONO)
                        .size(11)
                        .color(p.label),
                ),
                row![
                    ui::secondary_btn(
                        p,
                        "Deny",
                        Some(Message::CopilotRespondConfirm(false)),
                    ),
                    ui::primary_btn(
                        p,
                        "Approve & Execute",
                        Some(Message::CopilotRespondConfirm(true)),
                    ),
                ]
                .spacing(8),
            ]
            .spacing(8),
        );
        content = column![modal, content]
            .spacing(10)
            .width(Length::Fill)
            .height(Length::Fill);
    }

    content.into()
}

fn view_mcp_panel<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let tier = state.store.config.common.mcp_permission;
    let tier_track = container(
        row![
            button(
                text(state.t("copilot.permission.readonly"))
                    .font(FONT_MEDIUM)
                    .size(11)
            )
            .padding(Padding::from([4, 10]))
            .style(theme::btn_segment(p, tier == McpPermissionTier::ReadOnly))
            .on_press(Message::SetMcpPermissionTier(McpPermissionTier::ReadOnly)),
            button(
                text(state.t("copilot.permission.interactive"))
                    .font(FONT_MEDIUM)
                    .size(11)
            )
            .padding(Padding::from([4, 10]))
            .style(theme::btn_segment(p, tier == McpPermissionTier::Interactive))
            .on_press(Message::SetMcpPermissionTier(McpPermissionTier::Interactive)),
            button(
                text(state.t("copilot.permission.full"))
                    .font(FONT_MEDIUM)
                    .size(11)
            )
            .padding(Padding::from([4, 10]))
            .style(theme::btn_segment(p, tier == McpPermissionTier::FullControl))
            .on_press(Message::SetMcpPermissionTier(McpPermissionTier::FullControl)),
        ]
        .spacing(4),
    )
    .padding(Padding::from(2))
    .style(theme::segmented_track_style(p));

    let http_status = if state.mcp_http_running {
        format!(
            "Listening on http://127.0.0.1:{} (SSE: /sse, JSON-RPC: /mcp)",
            state.store.config.common.mcp_http_port
        )
    } else {
        "Stopped (localhost-only when started)".to_string()
    };

    ui::card(
        p,
        column![
            row![
                ui::section_header(p, state.t("mcp.http_server")),
                iced::widget::space::horizontal(),
                text(state.t("copilot.permission_tier"))
                    .font(FONT_MEDIUM)
                    .size(12)
                    .color(p.secondary_label),
                tier_track,
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text(state.t("mcp.http_port"))
                    .font(FONT_REGULAR)
                    .size(12)
                    .color(p.label),
                text_input("27190", &state.mcp_http_port_draft)
                    .on_input(Message::SetMcpHttpPort)
                    .padding(Padding::from([5, 8]))
                    .font(FONT_MONO)
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::Fixed(84.0)),
                if state.mcp_http_running {
                    ui::destructive_btn(
                        p,
                        "Stop HTTP/SSE",
                        Some(Message::ToggleMcpHttpServer(false)),
                    )
                } else {
                    ui::primary_btn(
                        p,
                        "Start HTTP/SSE",
                        Some(Message::ToggleMcpHttpServer(true)),
                    )
                },
                text(http_status)
                    .font(FONT_MONO)
                    .size(11)
                    .color(if state.mcp_http_running {
                        p.green
                    } else {
                        p.secondary_label
                    }),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            text(state.t("mcp.stdio_hint"))
                .font(FONT_MONO)
                .size(11)
                .color(p.tertiary_label),
        ]
        .spacing(8),
    )
}

fn view_provider_panel<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let provider_names: Vec<String> = state
        .store
        .config
        .common
        .copilot_providers
        .iter()
        .map(|pr| pr.name.clone())
        .collect();
    let active_name = state.active_copilot_provider().map(|pr| pr.name);

    let kinds = vec!["OpenAI", "Anthropic", "Ollama"];
    let selected_kind = match state.copilot_new_kind {
        CopilotProviderKind::OpenAi => "OpenAI",
        CopilotProviderKind::Anthropic => "Anthropic",
        CopilotProviderKind::Ollama => "Ollama",
    };

    ui::card(
        p,
        column![
            row![
                ui::section_header(p, state.t("copilot.provider")),
                pick_list(provider_names, active_name.clone(), Message::SelectCopilotProvider)
                    .placeholder("No provider configured")
                    .padding(Padding::from([5, 10]))
                    .text_size(12)
                    .style(theme::pick_list_style(p)),
                if let Some(id) = state.store.config.common.active_copilot_provider.clone() {
                    Element::from(ui::destructive_btn(
                        p,
                        "Delete",
                        Some(Message::DeleteCopilotProvider(id)),
                    ))
                } else {
                    iced::widget::space::horizontal().into()
                },
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                pick_list(kinds, Some(selected_kind), |s| {
                    Message::CopilotNewProviderKindChanged(match s {
                        "Anthropic" => CopilotProviderKind::Anthropic,
                        "Ollama" => CopilotProviderKind::Ollama,
                        _ => CopilotProviderKind::OpenAi,
                    })
                })
                .padding(Padding::from([6, 10]))
                .text_size(12)
                .style(theme::pick_list_style(p)),
                text_input("Name", &state.copilot_new_name)
                    .on_input(Message::CopilotNewProviderNameChanged)
                    .padding(Padding::from([6, 8]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(1)),
                text_input("Base URL", &state.copilot_new_url)
                    .on_input(Message::CopilotNewProviderUrlChanged)
                    .padding(Padding::from([6, 8]))
                    .font(FONT_MONO)
                    .size(11)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(2)),
                text_input("Model", &state.copilot_new_model)
                    .on_input(Message::CopilotNewProviderModelChanged)
                    .padding(Padding::from([6, 8]))
                    .font(FONT_MONO)
                    .size(11)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(1)),
                text_input("API Key (optional for Ollama)", &state.copilot_new_key)
                    .on_input(Message::CopilotNewProviderKeyChanged)
                    .secure(true)
                    .padding(Padding::from([6, 8]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(2)),
                ui::secondary_btn(p, "Save Provider", Some(Message::SaveCopilotProvider)),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        ]
        .spacing(8),
    )
}

fn view_chat_panel<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let mut chat_col = column![].spacing(8);

    if state.copilot_messages.is_empty() && state.copilot_stream_buf.is_empty() {
        chat_col = chat_col.push(ui::inset_card(
            p,
            text("Ask Copilot to inspect connected devices, take screenshots, tap UI elements, or run automation workflows.")
                .font(FONT_REGULAR)
                .size(12)
                .color(p.secondary_label),
        ));
    } else {
        for item in &state.copilot_messages {
            let (accent_col, badge_fg) = if item.is_error {
                (p.red, p.on_red)
            } else if item.role == "user" {
                (p.accent, p.on_accent)
            } else if item.role == "tool" {
                (p.indigo, Color::WHITE)
            } else {
                (p.green, Color::WHITE)
            };
            chat_col = chat_col.push(ui::inset_card(
                p,
                column![
                    row![
                        ui::status_pill(
                            accent_col,
                            badge_fg,
                            if item.role == "tool" { "⚙" } else { "●" },
                            &item.title,
                        ),
                    ],
                    text(&item.body)
                        .font(if item.role == "tool" {
                            FONT_MONO
                        } else {
                            FONT_REGULAR
                        })
                        .size(12)
                        .color(p.label),
                ]
                .spacing(6),
            ));
        }

        if !state.copilot_stream_buf.is_empty() {
            chat_col = chat_col.push(ui::inset_card(
                p,
                column![
                    text("Assistant (streaming...)")
                        .font(FONT_SEMIBOLD)
                        .size(11)
                        .color(p.accent),
                    text(&state.copilot_stream_buf)
                        .font(FONT_REGULAR)
                        .size(12)
                        .color(p.label),
                ]
                .spacing(4),
            ));
        }
    }

    ui::card(
        p,
        column![
            row![
                ui::section_header(p, state.t("copilot.title")),
                iced::widget::space::horizontal(),
                ui::secondary_btn(p, "Clear Chat", Some(Message::CopilotClearChat)),
            ]
            .align_y(Vertical::Center),
            scrollable(chat_col)
                .height(Length::Fill)
                .style(theme::scrollable_style(p)),
            row![
                text_input("Ask Copilot about connected devices...", &state.copilot_input)
                    .on_input(Message::CopilotInputChanged)
                    .on_submit(Message::CopilotSend)
                    .padding(Padding::from([8, 12]))
                    .size(13)
                    .style(theme::input_style(p))
                    .width(Length::Fill),
                if state.copilot_streaming {
                    ui::destructive_btn(p, "Stop", Some(Message::CopilotStop))
                } else {
                    ui::primary_btn(p, state.t("copilot.send"), Some(Message::CopilotSend))
                },
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ]
        .spacing(10)
        .height(Length::Fill),
    )
}
