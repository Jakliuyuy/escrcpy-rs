use iced::alignment::Vertical;
use iced::widget::{column, progress_bar, row, scrollable, text, text_input};
use iced::{Element, Length, Padding};

use crate::layout_math::format_bytes;
use crate::state::{AppState, Message};
use crate::theme::{self, ApplePalette, FONT_MEDIUM, FONT_MONO, FONT_REGULAR};
use crate::ui;

pub fn view<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let nav_card = ui::card(
        p,
        column![
            row![
                ui::section_header(p, state.t("files.title")),
                iced::widget::space::horizontal(),
                ui::secondary_btn(
                    p,
                    state.t("files.bookmark.dcim"),
                    Some(Message::FilesNavigate("/sdcard/DCIM".to_string())),
                ),
                ui::secondary_btn(
                    p,
                    state.t("files.bookmark.download"),
                    Some(Message::FilesNavigate("/sdcard/Download".to_string())),
                ),
                ui::secondary_btn(
                    p,
                    state.t("files.bookmark.android_data"),
                    Some(Message::FilesNavigate("/sdcard/Android/data".to_string())),
                ),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
            row![
                ui::secondary_btn(p, "↑ Up", Some(Message::FilesNavigateUp)),
                text_input("/sdcard", &state.files_path)
                    .on_input(Message::FilesPathChanged)
                    .on_submit(Message::FilesRefresh)
                    .padding(Padding::from([6, 10]))
                    .font(FONT_MONO)
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(3)),
                text_input(state.t("common.search"), &state.files_search)
                    .on_input(Message::FilesSearchChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(1)),
                ui::primary_btn(
                    p,
                    if state.files_loading {
                        "Loading..."
                    } else {
                        state.t("common.refresh")
                    },
                    if state.files_loading {
                        None
                    } else {
                        Some(Message::FilesRefresh)
                    },
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text_input("Local file to upload...", &state.files_local_upload)
                    .on_input(Message::FilesLocalUploadChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(2)),
                ui::secondary_btn(p, state.t("files.upload"), Some(Message::FilesUpload)),
                text_input("Local download folder...", &state.files_local_download_dir)
                    .on_input(Message::FilesLocalDownloadDirChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(2)),
                text_input("Folder name...", &state.files_mkdir_name)
                    .on_input(Message::FilesMkdirNameChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(1)),
                ui::secondary_btn(p, state.t("files.new_folder"), Some(Message::FilesMkdir)),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text_input("From path (rename/move)...", &state.files_rename_from)
                    .on_input(Message::FilesRenameFromChanged)
                    .padding(Padding::from([6, 10]))
                    .font(FONT_MONO)
                    .size(11)
                    .style(theme::input_style(p))
                    .width(Length::Fill),
                text_input("To path...", &state.files_rename_to)
                    .on_input(Message::FilesRenameToChanged)
                    .padding(Padding::from([6, 10]))
                    .font(FONT_MONO)
                    .size(11)
                    .style(theme::input_style(p))
                    .width(Length::Fill),
                ui::secondary_btn(
                    p,
                    state.t("common.rename"),
                    Some(Message::FilesRenameOrMove),
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ]
        .spacing(10),
    );

    let mut top_items: Vec<Element<'a, Message>> = vec![nav_card];

    if let Some(xfer) = &state.files_transfer {
        let ratio = if let Some(pr) = &xfer.progress {
            if pr.total_bytes > 0 {
                (pr.transferred_bytes as f32 / pr.total_bytes as f32).clamp(0.0, 1.0)
            } else {
                0.0
            }
        } else {
            0.0
        };
        let stats = if let Some(pr) = &xfer.progress {
            format!(
                "{} / {} ({}/s)",
                format_bytes(pr.transferred_bytes),
                format_bytes(pr.total_bytes),
                format_bytes(pr.bytes_per_sec as u64)
            )
        } else {
            "Starting...".to_string()
        };
        top_items.push(ui::card(
            p,
            column![
                row![
                    text(&xfer.label).font(FONT_MEDIUM).size(12).color(p.label),
                    iced::widget::space::horizontal(),
                    text(stats)
                        .font(FONT_MONO)
                        .size(11)
                        .color(p.secondary_label),
                    ui::destructive_btn(
                        p,
                        state.t("common.cancel"),
                        Some(Message::FilesCancelTransfer),
                    ),
                ]
                .spacing(10)
                .align_y(Vertical::Center),
                progress_bar(0.0..=1.0, ratio),
            ]
            .spacing(6),
        ));
    }

    let filter = state.files_search.trim().to_ascii_lowercase();
    let base_dir = state.files_path.trim_end_matches('/');
    let mut list_col = column![].spacing(4);

    for entry in &state.files_entries {
        if !filter.is_empty() && !entry.name.to_ascii_lowercase().contains(&filter) {
            continue;
        }
        let full_path = if base_dir.is_empty() {
            format!("/{}", entry.name)
        } else {
            format!("{base_dir}/{}", entry.name)
        };
        let icon = if entry.is_dir { "📁" } else { "📄" };
        let meta_text = if entry.is_dir {
            "Directory".to_string()
        } else {
            format_bytes(entry.size)
        };

        let mut row_items = row![
            text(icon).size(14),
            text(&entry.name)
                .font(FONT_MEDIUM)
                .size(13)
                .color(p.label)
                .width(Length::Fill),
            text(meta_text)
                .font(FONT_MONO)
                .size(11)
                .color(p.secondary_label),
        ]
        .spacing(8)
        .align_y(Vertical::Center);

        if entry.is_dir {
            row_items = row_items.push(ui::secondary_btn(
                p,
                "Open",
                Some(Message::FilesNavigate(full_path.clone())),
            ));
        } else {
            row_items = row_items.push(ui::primary_btn(
                p,
                state.t("files.download"),
                Some(Message::FilesDownload(full_path.clone())),
            ));
        }

        row_items = row_items.push(ui::secondary_btn(
            p,
            "Select",
            Some(Message::FilesRenameFromChanged(full_path.clone())),
        ));
        row_items = row_items.push(ui::destructive_btn(
            p,
            state.t("common.delete"),
            Some(Message::FilesDelete(full_path, entry.is_dir)),
        ));

        list_col = list_col.push(ui::inset_card(p, row_items));
    }

    if state.files_entries.is_empty() {
        list_col = list_col.push(ui::card(
            p,
            text(if state.files_loading {
                "Listing directory via sync:..."
            } else {
                "No entries in directory (or click Refresh)."
            })
            .font(FONT_REGULAR)
            .size(12)
            .color(p.secondary_label),
        ));
    }

    let mut outer = column(top_items).spacing(10).width(Length::Fill).height(Length::Fill);
    outer = outer.push(
        scrollable(list_col.padding(Padding {
            top: 0.0,
            right: 4.0,
            bottom: 24.0,
            left: 0.0,
        }))
            .height(Length::Fill)
            .style(theme::scrollable_style(p)),
    );
    outer.into()
}
