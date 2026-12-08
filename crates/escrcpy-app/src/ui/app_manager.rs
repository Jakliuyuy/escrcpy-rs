use iced::alignment::Vertical;
use iced::widget::{checkbox, column, row, scrollable, text, text_input};
use iced::{Element, Length, Padding};

use crate::state::{AppState, Message};
use crate::theme::{self, ApplePalette, FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD};
use crate::ui;

pub fn view<'a>(state: &'a AppState, p: ApplePalette, serial: &str) -> Element<'a, Message> {
    let serial_owned = serial.to_string();
    let header_card = ui::card(
        p,
        column![
            row![
                ui::section_header(p, format!("App Manager — {serial}")),
                iced::widget::space::horizontal(),
                checkbox(state.apps_include_system)
                    .label("Include system apps")
                    .on_toggle(Message::AppsIncludeSystemChanged)
                    .size(16)
                    .text_size(12),
                ui::primary_btn(
                    p,
                    if state.apps_loading {
                        "Loading..."
                    } else {
                        state.t("common.refresh")
                    },
                    if state.apps_loading {
                        None
                    } else {
                        Some(Message::RefreshApps(serial_owned.clone()))
                    },
                ),
            ]
            .spacing(10)
            .align_y(Vertical::Center),
            row![
                text_input("Filter package name...", &state.apps_search)
                    .on_input(Message::AppsSearchChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(2)),
                text_input("Local APK path to install...", &state.apk_install_path)
                    .on_input(Message::ApkInstallPathChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(2)),
                ui::secondary_btn(
                    p,
                    state.t("control.install_apk"),
                    Some(Message::InstallApk(serial_owned.clone())),
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text_input(
                    "Virtual display size (e.g. 1080x1920/320)",
                    &state.vd_size_input
                )
                .on_input(Message::VdSizeChanged)
                .padding(Padding::from([6, 10]))
                .size(12)
                .style(theme::input_style(p))
                .width(Length::FillPortion(1)),
                text_input("APK extract dir", &state.apk_extract_dir)
                    .on_input(Message::ApkExtractDirChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(2)),
                text_input("Desktop shortcut name (optional)", &state.shortcut_name_input)
                    .on_input(Message::ShortcutNameChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(1)),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ]
        .spacing(10),
    );

    let filter = state.apps_search.trim().to_ascii_lowercase();
    let visible_pkgs: Vec<String> = state
        .apps_list
        .iter()
        .filter(|app| filter.is_empty() || app.package_name.to_ascii_lowercase().contains(&filter))
        .map(|app| app.package_name.clone())
        .collect();
    let all_selected = !visible_pkgs.is_empty()
        && visible_pkgs
            .iter()
            .all(|pkg| state.apps_selected.contains(pkg));
    let selected_count = state.apps_selected.len();
    let has_selection = selected_count > 0;

    let batch_bar = ui::card(
        p,
        row![
            checkbox(all_selected)
                .label(format!("Select All ({selected_count} selected)"))
                .on_toggle(Message::SelectAllApps)
                .size(16)
                .text_size(12),
            iced::widget::space::horizontal(),
            ui::secondary_btn(
                p,
                format!("Extract APKs ({selected_count})"),
                if has_selection {
                    Some(Message::BatchExtractApks(serial_owned.clone()))
                } else {
                    None
                },
            ),
            ui::secondary_btn(
                p,
                format!("Force Stop Selected ({selected_count})"),
                if has_selection {
                    Some(Message::BatchForceStopApps(serial_owned.clone()))
                } else {
                    None
                },
            ),
            ui::destructive_btn(
                p,
                format!("Uninstall Selected ({selected_count})"),
                if has_selection {
                    Some(Message::BatchUninstallApps(serial_owned.clone()))
                } else {
                    None
                },
            ),
        ]
        .spacing(8)
        .align_y(Vertical::Center),
    );

    let mut rows_col = column![].spacing(6);
    let mut shown = 0usize;
    for app in &state.apps_list {
        if !filter.is_empty() && !app.package_name.to_ascii_lowercase().contains(&filter) {
            continue;
        }
        shown += 1;
        let pkg = app.package_name.clone();
        let ver = app.version_name.as_deref().unwrap_or("—");
        let kind_tag = if app.is_system { "System" } else { "User" };
        let selected = state.apps_selected.contains(&pkg);

        rows_col = rows_col.push(ui::inset_card(
            p,
            row![
                checkbox(selected)
                    .on_toggle({
                        let pkg_c = pkg.clone();
                        move |_| Message::ToggleSelectApp(pkg_c.clone())
                    })
                    .size(16),
                column![
                    text(&app.package_name)
                        .font(FONT_SEMIBOLD)
                        .size(13)
                        .color(p.label),
                    text(format!(
                        "{kind_tag} · v{ver} · {}",
                        app.apk_path.as_deref().unwrap_or("")
                    ))
                    .font(FONT_MONO)
                    .size(11)
                    .color(p.secondary_label),
                ]
                .spacing(2)
                .width(Length::Fill),
                ui::primary_btn(
                    p,
                    "Launch VD",
                    Some(Message::LaunchAppVirtualDisplay(
                        serial_owned.clone(),
                        pkg.clone()
                    )),
                ),
                ui::secondary_btn(
                    p,
                    "Shortcut",
                    Some(Message::CreateAppShortcut(serial_owned.clone(), pkg.clone())),
                ),
                ui::secondary_btn(
                    p,
                    "Extract",
                    Some(Message::ExtractApk(serial_owned.clone(), pkg.clone())),
                ),
                ui::secondary_btn(
                    p,
                    "Force Stop",
                    Some(Message::ForceStopApp(serial_owned.clone(), pkg.clone())),
                ),
                ui::destructive_btn(
                    p,
                    "Uninstall",
                    Some(Message::UninstallApp(serial_owned.clone(), pkg)),
                ),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        ));
    }

    if shown == 0 {
        rows_col = rows_col.push(ui::card(
            p,
            text(if state.apps_loading {
                "Querying installed packages..."
            } else {
                "No packages loaded. Click Refresh to query device packages."
            })
            .font(FONT_MEDIUM)
            .size(12)
            .color(p.secondary_label),
        ));
    }

    column![
        header_card,
        batch_bar,
        scrollable(rows_col.padding(Padding {
            top: 0.0,
            right: 4.0,
            bottom: 24.0,
            left: 0.0,
        }))
            .height(Length::Fill)
            .style(theme::scrollable_style(p)),
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
