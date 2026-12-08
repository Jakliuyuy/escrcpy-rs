use iced::widget::{column, row, scrollable, text};
use iced::{Element, Length, Padding};

use crate::state::{AppState, Message};
use crate::theme::{self, ApplePalette, FONT_BOLD, FONT_MONO, FONT_REGULAR, FONT_SEMIBOLD};
use crate::ui;

pub fn view<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let paths = &state.store.paths;
    let common = &state.store.config.common;

    let adb_path = paths
        .resolve_adb_bin(common.adb_dir.as_deref())
        .map(|v| v.display().to_string())
        .unwrap_or_else(|| "Not found".to_string());
    let scrcpy_path = paths
        .resolve_scrcpy_bin(common.scrcpy_dir.as_deref())
        .map(|v| v.display().to_string())
        .unwrap_or_else(|| "Not found".to_string());
    let server_path = paths
        .resolve_scrcpy_server(common.scrcpy_dir.as_deref())
        .map(|v| v.display().to_string())
        .unwrap_or_else(|| "Not found".to_string());
    let gnirehtet_bin = paths
        .resolve_gnirehtet_bin(common.gnirehtet_dir.as_deref())
        .map(|v| v.display().to_string())
        .unwrap_or_else(|| "Not found".to_string());
    let gnirehtet_apk = paths
        .resolve_gnirehtet_apk(common.gnirehtet_dir.as_deref())
        .map(|v| v.display().to_string())
        .unwrap_or_else(|| "Not found".to_string());

    let app_card = ui::card(
        p,
        column![
            text(format!("escrcpy-rs v{}", env!("CARGO_PKG_VERSION")))
                .font(FONT_BOLD)
                .size(20)
                .color(p.label),
            text(state.t("app.subtitle"))
                .font(FONT_REGULAR)
                .size(13)
                .color(p.secondary_label),
            ui::hairline_h(p),
            kv_row(p, state.t("about.license"), "MIT License (pure-Rust Cargo workspace)"),
            kv_row(p, "UI Stack", "Iced 0.14 (wgpu + tokio + cosmic-text Inter/CJK) · Apple Liquid Glass HIG"),
            kv_row(p, "Storage Mode", &format!("{:?}", paths.mode)),
            kv_row(p, "Data Directory", &paths.data_dir.display().to_string()),
            kv_row(p, "Config File", &paths.config_file.display().to_string()),
            kv_row(p, "Keymaps Directory", &paths.keymaps_dir.display().to_string()),
            kv_row(p, "Workflows Directory", &paths.workflows_dir.display().to_string()),
        ]
        .spacing(8),
    );

    let runtime_card = ui::card(
        p,
        column![
            ui::section_header(p, "Bundled & Resolved External Runtimes"),
            kv_row(p, "ADB Binary", &adb_path),
            kv_row(p, "scrcpy Binary", &scrcpy_path),
            kv_row(p, "scrcpy-server", &server_path),
            kv_row(p, "gnirehtet Binary", &gnirehtet_bin),
            kv_row(p, "gnirehtet.apk", &gnirehtet_apk),
        ]
        .spacing(8),
    );

    let app_state_card = ui::card(
        p,
        column![
            ui::section_header(p, "Accessibility & Diagnostics"),
            kv_row(
                p,
                "Resolved Appearance",
                &format!(
                    "dark={} · reduce_motion={} · reduce_transparency={} · increase_contrast={}",
                    p.appearance.is_dark,
                    p.appearance.reduce_motion,
                    p.appearance.reduce_transparency,
                    p.appearance.increase_contrast
                ),
            ),
            kv_row(
                p,
                "Active Mirrors / Floating Bars / Keymaps",
                &format!(
                    "{} mirrors · {} floating bars · {} keymap overlays",
                    state.active_mirrors.len(),
                    state.floating_bars.len(),
                    state.keymap_overlays.len()
                ),
            ),
            kv_row(
                p,
                "Headless MCP Command",
                "escrcpy-rs --mcp-stdio",
            ),
        ]
        .spacing(8),
    );

    scrollable(
        column![app_card, runtime_card, app_state_card]
            .spacing(12)
            .padding(Padding {
                top: 0.0,
                right: 4.0,
                bottom: 24.0,
                left: 0.0,
            }),
    )
    .height(Length::Fill)
    .style(theme::scrollable_style(p))
    .into()
}

fn kv_row<'a>(p: ApplePalette, key: &str, val: &str) -> Element<'a, Message> {
    row![
        text(key.to_string())
            .font(FONT_SEMIBOLD)
            .size(12)
            .color(p.secondary_label)
            .width(Length::Fixed(190.0)),
        text(val.to_string())
            .font(FONT_MONO)
            .size(11)
            .color(p.label)
            .width(Length::Fill),
    ]
    .spacing(10)
    .into()
}
