use std::path::PathBuf;

use escrcpy_config::{
    CloseBehavior, ConfigScope, Locale, ScrcpyPreferences, StorageMode, ThemeMode,
    WinBackdropMaterial,
};
use iced::alignment::Vertical;
use iced::widget::{button, column, container, pick_list, row, scrollable, text, text_input};
use iced::{Element, Length, Padding};

use crate::state::{AppState, CommonPatch, Message, PrefsCategory, PrefsScope, ScrcpyPatch};
use crate::theme::{self, ApplePalette, FONT_MEDIUM, FONT_MONO, FONT_REGULAR};
use crate::ui;

pub fn view<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let scope_bar = view_scope_bar(state, p);
    let cat_bar = view_category_bar(state, p);

    let body: Element<'a, Message> = match state.prefs_category {
        PrefsCategory::Common => view_common(state, p),
        PrefsCategory::RawJson => view_raw_json(state, p),
        _ => view_scrcpy_category(state, p),
    };

    column![
        scope_bar,
        cat_bar,
        scrollable(container(body).padding(Padding {
            top: 0.0,
            right: 4.0,
            bottom: 24.0,
            left: 0.0,
        }))
            .height(Length::Fill)
            .style(theme::scrollable_style(p)),
    ]
    .spacing(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn view_scope_bar<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let is_global = matches!(state.prefs_scope, PrefsScope::Global);
    let dev_serial = state
        .active_or_first_online_serial()
        .unwrap_or_else(|| "default".to_string());

    let track = container(
        row![
            button(
                text(state.t("prefs.scope.global"))
                    .font(FONT_MEDIUM)
                    .size(12)
            )
            .padding(Padding::from([5, 12]))
            .style(theme::btn_segment(p, is_global))
            .on_press(Message::SetPrefsScope(PrefsScope::Global)),
            button(
                text(format!("{}: {dev_serial}", state.t("prefs.scope.device")))
                    .font(FONT_MEDIUM)
                    .size(12),
            )
            .padding(Padding::from([5, 12]))
            .style(theme::btn_segment(p, !is_global))
            .on_press(Message::SetPrefsScope(PrefsScope::Device(dev_serial.clone()))),
        ]
        .spacing(4),
    )
    .padding(Padding::from(3))
    .style(theme::segmented_track_style(p));

    let reset_scope = match &state.prefs_scope {
        PrefsScope::Global => match state.prefs_category {
            PrefsCategory::Common => ConfigScope::Common,
            _ => ConfigScope::GlobalScrcpy,
        },
        PrefsScope::Device(s) => ConfigScope::DeviceScrcpy(s.clone()),
    };

    row![
        track,
        iced::widget::space::horizontal(),
        ui::secondary_btn(
            p,
            state.t("common.reset"),
            Some(Message::ResetConfigScope(reset_scope)),
        ),
        ui::destructive_btn(
            p,
            state.t("common.reset_all"),
            Some(Message::ResetConfigScope(ConfigScope::All)),
        ),
    ]
    .spacing(8)
    .align_y(Vertical::Center)
    .into()
}

fn view_category_bar<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let cats: &[(PrefsCategory, &str)] = &[
        (PrefsCategory::Common, state.t("prefs.cat.common")),
        (PrefsCategory::Video, state.t("prefs.cat.video")),
        (PrefsCategory::Audio, state.t("prefs.cat.audio")),
        (PrefsCategory::Window, state.t("prefs.cat.window")),
        (PrefsCategory::Device, state.t("prefs.cat.device")),
        (PrefsCategory::Input, state.t("prefs.cat.input")),
        (PrefsCategory::Record, state.t("prefs.cat.record")),
        (PrefsCategory::Camera, state.t("prefs.cat.camera")),
        (PrefsCategory::Launch, state.t("prefs.cat.launch")),
        (PrefsCategory::RawJson, state.t("common.raw_json")),
    ];

    let mut r = row![].spacing(4);
    for &(cat, label) in cats {
        let selected = state.prefs_category == cat;
        r = r.push(
            button(text(label).font(FONT_MEDIUM).size(11))
                .padding(Padding::from([5, 10]))
                .style(theme::btn_segment(p, selected))
                .on_press(Message::SelectPrefsCategory(cat)),
        );
    }

    container(r)
        .padding(Padding::from(3))
        .style(theme::segmented_track_style(p))
        .into()
}

fn view_common<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let c = &state.store.config.common;

    let appearance_card = ui::card(
        p,
        column![
            ui::section_header(p, "Appearance & Accessibility (Apple Liquid Glass HIG)"),
            row![
                text(state.t("prefs.common.theme"))
                    .font(FONT_REGULAR)
                    .size(13)
                    .width(Length::Fill),
                pick_list(
                    vec!["System", "Light", "Dark"],
                    Some(match c.theme {
                        ThemeMode::System => "System",
                        ThemeMode::Light => "Light",
                        ThemeMode::Dark => "Dark",
                    }),
                    |s| Message::UpdateCommonSetting(CommonPatch::ThemeMode(match s {
                        "Light" => ThemeMode::Light,
                        "Dark" => ThemeMode::Dark,
                        _ => ThemeMode::System,
                    })),
                )
                .padding(Padding::from([5, 10]))
                .text_size(12)
                .style(theme::pick_list_style(p)),
            ]
            .align_y(Vertical::Center),
            row![
                text(state.t("prefs.common.language"))
                    .font(FONT_REGULAR)
                    .size(13)
                    .width(Length::Fill),
                pick_list(
                    vec!["zh-CN", "en-US"],
                    Some(match c.language {
                        Locale::ZhCn => "zh-CN",
                        Locale::EnUs => "en-US",
                    }),
                    |s| Message::UpdateCommonSetting(CommonPatch::Locale(if s == "en-US" {
                        Locale::EnUs
                    } else {
                        Locale::ZhCn
                    })),
                )
                .padding(Padding::from([5, 10]))
                .text_size(12)
                .style(theme::pick_list_style(p)),
            ]
            .align_y(Vertical::Center),
            row![
                text(state.t("prefs.common.win11_material"))
                    .font(FONT_REGULAR)
                    .size(13)
                    .width(Length::Fill),
                pick_list(
                    vec!["None", "Mica", "Acrylic"],
                    Some(match c.win11_material {
                        WinBackdropMaterial::None => "None",
                        WinBackdropMaterial::Mica => "Mica",
                        WinBackdropMaterial::Acrylic => "Acrylic",
                    }),
                    |s| Message::SetWin11Material(match s {
                        "Mica" => WinBackdropMaterial::Mica,
                        "Acrylic" => WinBackdropMaterial::Acrylic,
                        _ => WinBackdropMaterial::None,
                    }),
                )
                .padding(Padding::from([5, 10]))
                .text_size(12)
                .style(theme::pick_list_style(p)),
            ]
            .align_y(Vertical::Center),
            ui::tri_state_row(
                p,
                state.t("prefs.common.reduce_motion"),
                false,
                Some(c.accessibility.reduce_motion),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::ToggleReduceMotion(v.unwrap_or(false)),
            ),
            ui::tri_state_row(
                p,
                state.t("prefs.common.reduce_transparency"),
                false,
                Some(c.accessibility.reduce_transparency),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::ToggleReduceTransparency(v.unwrap_or(false)),
            ),
            ui::tri_state_row(
                p,
                state.t("prefs.common.increase_contrast"),
                false,
                Some(c.accessibility.increase_contrast),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::ToggleIncreaseContrast(v.unwrap_or(false)),
            ),
        ]
        .spacing(10),
    );

    let adb_card = ui::card(
        p,
        column![
            row![
                ui::section_header(p, "ADB, Runtime Paths & Smart Reuse"),
                iced::widget::space::horizontal(),
                ui::destructive_btn(
                    p,
                    if state.adb_restart_busy {
                        "Restarting..."
                    } else {
                        state.t("prefs.common.restart_adb")
                    },
                    if state.adb_restart_busy {
                        None
                    } else {
                        Some(Message::RestartAdbServer)
                    },
                ),
            ]
            .align_y(Vertical::Center),
            row![
                labeled_input(
                    p,
                    state.t("prefs.common.adb_host"),
                    "127.0.0.1",
                    &c.adb_host,
                    |v| Message::UpdateCommonSetting(CommonPatch::AdbHost(v)),
                ),
                labeled_input(
                    p,
                    state.t("prefs.common.adb_port"),
                    "5037",
                    &c.adb_port.to_string(),
                    |v| Message::UpdateCommonSetting(CommonPatch::AdbPort(
                        v.parse().unwrap_or(5037)
                    )),
                ),
                labeled_input(
                    p,
                    state.t("prefs.common.concurrency_limit"),
                    "5",
                    &c.concurrency_limit.to_string(),
                    |v| Message::UpdateCommonSetting(CommonPatch::ConcurrencyLimit(
                        v.parse().unwrap_or(5).clamp(1, 100)
                    )),
                ),
            ]
            .spacing(10),
            labeled_input(
                p,
                state.t("prefs.common.adb_dir"),
                "Auto (bundled / PATH)",
                &opt_path_str(&c.adb_dir),
                |v| Message::UpdateCommonSetting(CommonPatch::AdbDir(v)),
            ),
            labeled_input(
                p,
                state.t("prefs.common.scrcpy_dir"),
                "Auto (bundled / PATH)",
                &opt_path_str(&c.scrcpy_dir),
                |v| Message::UpdateCommonSetting(CommonPatch::ScrcpyDir(v)),
            ),
            labeled_input(
                p,
                state.t("prefs.common.gnirehtet_dir"),
                "Auto (bundled / PATH)",
                &opt_path_str(&c.gnirehtet_dir),
                |v| Message::UpdateCommonSetting(CommonPatch::GnirehtetDir(v)),
            ),
            labeled_input(
                p,
                state.t("prefs.common.save_dir"),
                "Default system directory",
                &opt_path_str(&c.save_dir),
                |v| Message::UpdateCommonSetting(CommonPatch::SaveDir(v)),
            ),
            labeled_input(
                p,
                "Extra scrcpy flags (scrcpy_append)",
                "--stay-awake --turn-screen-off",
                &c.scrcpy_append,
                |v| Message::UpdateCommonSetting(CommonPatch::ScrcpyAppend(v)),
            ),
            labeled_input(
                p,
                "Extra gnirehtet flags",
                "-d 8.8.8.8",
                &c.gnirehtet_append,
                |v| Message::UpdateCommonSetting(CommonPatch::GnirehtetAppend(v)),
            ),
            labeled_input(
                p,
                "Environment variables (KEY=VALUE)",
                "ADB_TRACE=all",
                &c.environment_variables,
                |v| Message::UpdateCommonSetting(CommonPatch::EnvVars(v)),
            ),
        ]
        .spacing(10),
    );

    let behavior_card = ui::card(
        p,
        column![
            ui::section_header(p, "Window & Mirroring Behavior"),
            row![
                text(state.t("prefs.common.close_behavior"))
                    .font(FONT_REGULAR)
                    .size(13)
                    .width(Length::Fill),
                pick_list(
                    vec!["Ask", "MinimizeToTray", "Quit"],
                    Some(match c.close_behavior {
                        CloseBehavior::Ask => "Ask",
                        CloseBehavior::MinimizeToTray => "MinimizeToTray",
                        CloseBehavior::Quit => "Quit",
                    }),
                    |s| Message::UpdateCommonSetting(CommonPatch::CloseBehavior(match s {
                        "MinimizeToTray" => CloseBehavior::MinimizeToTray,
                        "Quit" => CloseBehavior::Quit,
                        _ => CloseBehavior::Ask,
                    })),
                )
                .padding(Padding::from([5, 10]))
                .text_size(12)
                .style(theme::pick_list_style(p)),
            ]
            .align_y(Vertical::Center),
            ui::tri_state_row(
                p,
                state.t("prefs.common.auto_connect"),
                false,
                Some(c.auto_connect),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::UpdateCommonSetting(CommonPatch::AutoConnect(v.unwrap_or(false))),
            ),
            ui::tri_state_row(
                p,
                state.t("prefs.common.auto_mirror"),
                false,
                Some(c.auto_mirror),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::UpdateCommonSetting(CommonPatch::AutoMirror(v.unwrap_or(false))),
            ),
            ui::tri_state_row(
                p,
                state.t("prefs.common.float_control"),
                false,
                Some(c.float_control),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::UpdateCommonSetting(CommonPatch::FloatControl(v.unwrap_or(false))),
            ),
            ui::tri_state_row(
                p,
                state.t("prefs.common.edge_hidden"),
                false,
                Some(c.edge_hidden),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::UpdateCommonSetting(CommonPatch::EdgeHidden(v.unwrap_or(false))),
            ),
            ui::tri_state_row(
                p,
                state.t("prefs.common.embedded_mirror"),
                false,
                Some(c.embedded_mirror),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::UpdateCommonSetting(CommonPatch::EmbeddedMirror(v.unwrap_or(false))),
            ),
            ui::tri_state_row(
                p,
                "Gnirehtet force APK reinstall fix",
                false,
                Some(c.gnirehtet_fix),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::GnirehtetToggleFix(v.unwrap_or(false)),
            ),
            ui::tri_state_row(
                p,
                "Debug diagnostics",
                false,
                Some(c.debug),
                "",
                state.t("common.on"),
                state.t("common.off"),
                |v| Message::UpdateCommonSetting(CommonPatch::Debug(v.unwrap_or(false))),
            ),
        ]
        .spacing(10),
    );

    let storage_card = ui::card(
        p,
        column![
            ui::section_header(p, "Persistence & JSON Import / Export"),
            text(format!(
                "Mode: {:?} · Config file: {}",
                state.store.paths.mode,
                state.store.paths.config_file.display()
            ))
            .font(FONT_MONO)
            .size(11)
            .color(p.secondary_label),
            text(match state.store.paths.mode {
                StorageMode::Portable => "Portable (.portable sentinel detected beside binary -> ./data/)",
                StorageMode::Installed => "Installed (OS AppData / XDG config directory)",
            })
            .font(FONT_REGULAR)
            .size(12)
            .color(p.tertiary_label),
            row![
                text_input("JSON file path...", &state.import_export_path)
                    .on_input(Message::ImportExportPathChanged)
                    .padding(Padding::from([6, 10]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::Fill),
                ui::secondary_btn(
                    p,
                    state.t("common.export"),
                    Some(Message::ExportConfigJson),
                ),
                ui::primary_btn(
                    p,
                    state.t("common.import"),
                    Some(Message::ImportConfigJson),
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ]
        .spacing(8),
    );

    column![appearance_card, adb_card, behavior_card, storage_card]
        .spacing(12)
        .into()
}

fn view_scrcpy_category<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let is_dev = matches!(state.prefs_scope, PrefsScope::Device(_));
    let prefs: &ScrcpyPreferences = match &state.prefs_scope {
        PrefsScope::Global => &state.store.config.global_scrcpy,
        PrefsScope::Device(s) => state
            .store
            .config
            .device_scrcpy
            .get(s)
            .unwrap_or(&EMPTY_PREFS),
    };

    let inherit = state.t("common.inherit");
    let on = state.t("common.on");
    let off = state.t("common.off");

    let mut col = column![].spacing(10);
    match state.prefs_category {
        PrefsCategory::Video => {
            col = col.push(ui::section_header(p, state.t("prefs.cat.video")));
            col = col.push(ui::tri_state_row(p, "Disable video (--no-video)", is_dev, prefs.no_video, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoVideo(v))));
            col = col.push(opt_text_row(p, "Video source (display | camera)", "display", &prefs.video_source, |v| Message::UpdateScrcpyPref(ScrcpyPatch::VideoSource(v))));
            col = col.push(opt_u32_row(p, state.t("prefs.video.max_size"), "0 / 1920", prefs.max_size, |v| Message::UpdateScrcpyPref(ScrcpyPatch::MaxSize(v))));
            col = col.push(opt_text_row(p, state.t("prefs.video.bit_rate"), "8M", &prefs.video_bit_rate, |v| Message::UpdateScrcpyPref(ScrcpyPatch::VideoBitRate(v))));
            col = col.push(opt_f32_row(p, state.t("prefs.video.max_fps"), "60", prefs.max_fps, |v| Message::UpdateScrcpyPref(ScrcpyPatch::MaxFps(v))));
            col = col.push(opt_text_row(p, state.t("prefs.video.codec"), "h264 | h265 | av1", &prefs.video_codec, |v| Message::UpdateScrcpyPref(ScrcpyPatch::VideoCodec(v))));
            col = col.push(opt_text_row(p, state.t("prefs.video.hwdec"), "auto | d3d11va | disabled", &prefs.hwdec, |v| Message::UpdateScrcpyPref(ScrcpyPatch::Hwdec(v))));
            col = col.push(opt_text_row(p, "Display orientation (0|90|180|270|flip...)", "", &prefs.display_orientation, |v| Message::UpdateScrcpyPref(ScrcpyPatch::DisplayOrientation(v))));
            col = col.push(opt_text_row(p, "Crop (w:h:x:y)", "", &prefs.crop, |v| Message::UpdateScrcpyPref(ScrcpyPatch::Crop(v))));
            col = col.push(opt_u32_row(p, "Display ID (--display-id)", "0", prefs.display_id, |v| Message::UpdateScrcpyPref(ScrcpyPatch::DisplayId(v))));
            col = col.push(opt_text_row(p, "Render fit (letterbox|stretched|unscaled)", "", &prefs.render_fit, |v| Message::UpdateScrcpyPref(ScrcpyPatch::RenderFit(v))));
            col = col.push(ui::tri_state_row(p, "Disable mipmaps (--no-mipmaps)", is_dev, prefs.no_mipmaps, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoMipmaps(v))));
        }
        PrefsCategory::Audio => {
            col = col.push(ui::section_header(p, state.t("prefs.cat.audio")));
            col = col.push(ui::tri_state_row(p, state.t("prefs.audio.no_audio"), is_dev, prefs.no_audio, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoAudio(v))));
            col = col.push(ui::tri_state_row(p, "Duplicate audio (--audio-dup)", is_dev, prefs.audio_dup, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::AudioDup(v))));
            col = col.push(opt_text_row(p, state.t("prefs.audio.source"), "output | playback | mic", &prefs.audio_source, |v| Message::UpdateScrcpyPref(ScrcpyPatch::AudioSource(v))));
            col = col.push(opt_text_row(p, state.t("prefs.audio.codec"), "opus | aac | flac | raw", &prefs.audio_codec, |v| Message::UpdateScrcpyPref(ScrcpyPatch::AudioCodec(v))));
            col = col.push(opt_text_row(p, "Audio bit rate", "128K", &prefs.audio_bit_rate, |v| Message::UpdateScrcpyPref(ScrcpyPatch::AudioBitRate(v))));
            col = col.push(ui::tri_state_row(p, "Require audio (--require-audio)", is_dev, prefs.require_audio, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::RequireAudio(v))));
        }
        PrefsCategory::Window => {
            col = col.push(ui::section_header(p, state.t("prefs.cat.window")));
            col = col.push(opt_text_row(p, "Window title", "", &prefs.window_title, |v| Message::UpdateScrcpyPref(ScrcpyPatch::WindowTitle(v))));
            col = col.push(opt_i32_row(p, "Window X", "", prefs.window_x, |v| Message::UpdateScrcpyPref(ScrcpyPatch::WindowX(v))));
            col = col.push(opt_i32_row(p, "Window Y", "", prefs.window_y, |v| Message::UpdateScrcpyPref(ScrcpyPatch::WindowY(v))));
            col = col.push(opt_u32_row(p, "Window Width", "", prefs.window_width, |v| Message::UpdateScrcpyPref(ScrcpyPatch::WindowWidth(v))));
            col = col.push(opt_u32_row(p, "Window Height", "", prefs.window_height, |v| Message::UpdateScrcpyPref(ScrcpyPatch::WindowHeight(v))));
            col = col.push(ui::tri_state_row(p, state.t("prefs.window.borderless"), is_dev, prefs.window_borderless, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::WindowBorderless(v))));
            col = col.push(ui::tri_state_row(p, state.t("prefs.window.fullscreen"), is_dev, prefs.fullscreen, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::Fullscreen(v))));
            col = col.push(ui::tri_state_row(p, state.t("prefs.window.always_on_top"), is_dev, prefs.always_on_top, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::AlwaysOnTop(v))));
            col = col.push(ui::tri_state_row(p, "Disable screensaver", is_dev, prefs.disable_screensaver, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::DisableScreensaver(v))));
            col = col.push(ui::tri_state_row(p, "No window (--no-window)", is_dev, prefs.no_window, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoWindow(v))));
        }
        PrefsCategory::Device => {
            col = col.push(ui::section_header(p, state.t("prefs.cat.device")));
            col = col.push(ui::tri_state_row(p, state.t("prefs.device.stay_awake"), is_dev, prefs.stay_awake, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::StayAwake(v))));
            col = col.push(ui::tri_state_row(p, state.t("prefs.device.turn_screen_off"), is_dev, prefs.turn_screen_off, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::TurnScreenOff(v))));
            col = col.push(ui::tri_state_row(p, "Power off on close", is_dev, prefs.power_off_on_close, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::PowerOffOnClose(v))));
            col = col.push(ui::tri_state_row(p, "Do not power on on start", is_dev, prefs.no_power_on, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoPowerOn(v))));
            col = col.push(ui::tri_state_row(p, state.t("prefs.device.show_touches"), is_dev, prefs.show_touches, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::ShowTouches(v))));
            col = col.push(ui::tri_state_row(p, "Disable cleanup", is_dev, prefs.no_cleanup, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoCleanup(v))));
            col = col.push(ui::tri_state_row(p, "Disable clipboard autosync", is_dev, prefs.no_clipboard_autosync, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoClipboardAutosync(v))));
            col = col.push(opt_text_row(p, "Push target path (--push-target)", "/sdcard/Download/", &prefs.push_target, |v| Message::UpdateScrcpyPref(ScrcpyPatch::PushTarget(v))));
        }
        PrefsCategory::Input => {
            col = col.push(ui::section_header(p, state.t("prefs.cat.input")));
            col = col.push(ui::tri_state_row(p, state.t("prefs.input.no_control"), is_dev, prefs.no_control, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoControl(v))));
            col = col.push(opt_text_row(p, state.t("prefs.input.keyboard"), "sdk | uhid | aoa | disabled", &prefs.keyboard, |v| Message::UpdateScrcpyPref(ScrcpyPatch::Keyboard(v))));
            col = col.push(opt_text_row(p, state.t("prefs.input.mouse"), "sdk | uhid | aoa | disabled", &prefs.mouse, |v| Message::UpdateScrcpyPref(ScrcpyPatch::Mouse(v))));
            col = col.push(ui::tri_state_row(p, "Prefer text (--prefer-text)", is_dev, prefs.prefer_text, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::PreferText(v))));
            col = col.push(ui::tri_state_row(p, "Raw key events (--raw-key-events)", is_dev, prefs.raw_key_events, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::RawKeyEvents(v))));
            col = col.push(ui::tri_state_row(p, "Legacy paste (--legacy-paste)", is_dev, prefs.legacy_paste, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::LegacyPaste(v))));
            col = col.push(opt_text_row(p, "Gamepad (disabled | uhid | aoa)", "", &prefs.gamepad, |v| Message::UpdateScrcpyPref(ScrcpyPatch::Gamepad(v))));
            col = col.push(ui::tri_state_row(p, "OTG mode (--otg)", is_dev, prefs.otg, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::Otg(v))));
        }
        PrefsCategory::Record => {
            col = col.push(ui::section_header(p, state.t("prefs.cat.record")));
            let rec_str = prefs
                .record
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned());
            col = col.push(opt_text_row(p, state.t("prefs.record.path"), "file.mp4", &rec_str, |v| Message::UpdateScrcpyPref(ScrcpyPatch::RecordPath(v))));
            col = col.push(opt_text_row(p, state.t("prefs.record.format"), "mp4 | mkv | m4a | opus", &prefs.record_format, |v| Message::UpdateScrcpyPref(ScrcpyPatch::RecordFormat(v))));
            col = col.push(opt_u32_row(p, "Time limit (seconds)", "60", prefs.time_limit, |v| Message::UpdateScrcpyPref(ScrcpyPatch::TimeLimit(v))));
            col = col.push(ui::tri_state_row(p, "No video playback", is_dev, prefs.no_video_playback, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoVideoPlayback(v))));
            col = col.push(ui::tri_state_row(p, "No audio playback", is_dev, prefs.no_audio_playback, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoAudioPlayback(v))));
        }
        PrefsCategory::Camera => {
            col = col.push(ui::section_header(p, state.t("prefs.cat.camera")));
            col = col.push(opt_text_row(p, "Camera ID", "0", &prefs.camera_id, |v| Message::UpdateScrcpyPref(ScrcpyPatch::CameraId(v))));
            col = col.push(opt_text_row(p, state.t("prefs.camera.facing"), "front | back | external", &prefs.camera_facing, |v| Message::UpdateScrcpyPref(ScrcpyPatch::CameraFacing(v))));
            col = col.push(opt_text_row(p, "Camera size", "1920x1080", &prefs.camera_size, |v| Message::UpdateScrcpyPref(ScrcpyPatch::CameraSize(v))));
            col = col.push(opt_u32_row(p, "Camera FPS", "30", prefs.camera_fps, |v| Message::UpdateScrcpyPref(ScrcpyPatch::CameraFps(v))));
            col = col.push(ui::tri_state_row(p, "Camera torch (--camera-torch)", is_dev, prefs.camera_torch, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::CameraTorch(v))));
        }
        PrefsCategory::Launch => {
            col = col.push(ui::section_header(p, state.t("prefs.cat.launch")));
            col = col.push(opt_text_row(p, state.t("prefs.launch.new_display"), "1080x1920/320", &prefs.new_display, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NewDisplay(v))));
            col = col.push(opt_text_row(p, state.t("prefs.launch.start_app"), "com.android.settings", &prefs.start_app, |v| Message::UpdateScrcpyPref(ScrcpyPatch::StartApp(v))));
            col = col.push(opt_text_row(p, "Display IME policy (local|fallback|hide)", "", &prefs.display_ime_policy, |v| Message::UpdateScrcpyPref(ScrcpyPatch::DisplayImePolicy(v))));
            col = col.push(ui::tri_state_row(p, state.t("prefs.launch.flex_display"), is_dev, prefs.flex_display, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::FlexDisplay(v))));
            col = col.push(ui::tri_state_row(p, "Preserve VD content on close", is_dev, prefs.no_vd_destroy_content, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoVdDestroyContent(v))));
            col = col.push(ui::tri_state_row(p, "Hide VD system decorations", is_dev, prefs.no_vd_system_decorations, inherit, on, off, |v| Message::UpdateScrcpyPref(ScrcpyPatch::NoVdSystemDecorations(v))));
        }
        PrefsCategory::Common | PrefsCategory::RawJson => {}
    }

    // Live CLI args preview for current effective scope
    let preview_serial = match &state.prefs_scope {
        PrefsScope::Global => None,
        PrefsScope::Device(s) => Some(s.as_str()),
    };
    let effective = state.store.effective_scrcpy(preview_serial);
    let preview_args = escrcpy_scrcpy::ScrcpyCommandBuilder::build_args(
        preview_serial,
        &effective,
        &state.store.config.common.scrcpy_append,
    );

    column![
        ui::card(p, col),
        ui::card(
            p,
            column![
                ui::section_header(p, "Effective scrcpy v5.0.1 CLI Preview"),
                text(format!("scrcpy {}", preview_args.join(" ")))
                    .font(FONT_MONO)
                    .size(11)
                    .color(p.secondary_label),
            ]
            .spacing(6),
        ),
    ]
    .spacing(12)
    .into()
}

fn view_raw_json<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    ui::card(
        p,
        column![
            row![
                ui::section_header(p, state.t("common.raw_json")),
                iced::widget::space::horizontal(),
                ui::primary_btn(p, state.t("common.apply"), Some(Message::ApplyRawJson)),
            ]
            .align_y(Vertical::Center),
            text_input("JSON configuration...", &state.raw_json_draft)
                .on_input(Message::RawJsonChanged)
                .padding(Padding::from(10))
                .font(FONT_MONO)
                .size(11)
                .style(theme::input_style(p)),
            text("Tip: Edit or paste a full AppConfig JSON snapshot and click Apply to validate and persist atomically.")
                .font(FONT_REGULAR)
                .size(11)
                .color(p.secondary_label),
        ]
        .spacing(10),
    )
}

static EMPTY_PREFS: ScrcpyPreferences = ScrcpyPreferences {
    no_video: None,
    video_source: None,
    max_size: None,
    video_bit_rate: None,
    max_fps: None,
    video_codec: None,
    video_encoder: None,
    video_codec_options: None,
    display_orientation: None,
    capture_orientation: None,
    angle: None,
    crop: None,
    display_id: None,
    min_size_alignment: None,
    video_buffer: None,
    v4l2_buffer: None,
    hwdec: None,
    render_driver: None,
    render_fit: None,
    no_mipmaps: None,
    no_downsize_on_error: None,
    ignore_video_encoder_constraints: None,
    no_audio: None,
    audio_dup: None,
    audio_source: None,
    audio_codec: None,
    audio_encoder: None,
    audio_codec_options: None,
    audio_bit_rate: None,
    audio_buffer: None,
    audio_output_buffer: None,
    require_audio: None,
    window_title: None,
    window_x: None,
    window_y: None,
    window_width: None,
    window_height: None,
    window_borderless: None,
    fullscreen: None,
    always_on_top: None,
    disable_screensaver: None,
    background_color: None,
    no_window: None,
    no_window_aspect_ratio_lock: None,
    screen_off_timeout: None,
    stay_awake: None,
    keep_active: None,
    turn_screen_off: None,
    power_off_on_close: None,
    no_power_on: None,
    show_touches: None,
    no_cleanup: None,
    no_clipboard_autosync: None,
    push_target: None,
    no_control: None,
    mouse: None,
    mouse_bind: None,
    keyboard: None,
    prefer_text: None,
    raw_key_events: None,
    legacy_paste: None,
    no_key_repeat: None,
    no_mouse_hover: None,
    gamepad: None,
    shortcut_mod: None,
    otg: None,
    record: None,
    record_format: None,
    record_orientation: None,
    time_limit: None,
    no_video_playback: None,
    no_audio_playback: None,
    camera_id: None,
    camera_facing: None,
    camera_size: None,
    camera_ar: None,
    camera_fps: None,
    camera_high_speed: None,
    camera_torch: None,
    camera_zoom: None,
    new_display: None,
    start_app: None,
    display_ime_policy: None,
    flex_display: None,
    no_vd_destroy_content: None,
    no_vd_system_decorations: None,
};

fn opt_path_str(p: &Option<PathBuf>) -> String {
    p.as_ref()
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn labeled_input<'a>(
    p: ApplePalette,
    label: &str,
    placeholder: &str,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    column![
        text(label.to_string())
            .font(FONT_MEDIUM)
            .size(11)
            .color(p.secondary_label),
        text_input(placeholder, value)
            .on_input(on_input)
            .padding(Padding::from([6, 10]))
            .size(12)
            .style(theme::input_style(p)),
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

fn opt_text_row<'a>(
    p: ApplePalette,
    label: &str,
    placeholder: &str,
    value: &Option<String>,
    on_change: impl Fn(Option<String>) -> Message + 'a,
) -> Element<'a, Message> {
    let val_str = value.as_deref().unwrap_or("");
    row![
        text(label.to_string())
            .font(FONT_REGULAR)
            .size(13)
            .color(p.label)
            .width(Length::Fill),
        text_input(placeholder, val_str)
            .on_input(move |s| {
                if s.is_empty() {
                    on_change(None)
                } else {
                    on_change(Some(s))
                }
            })
            .padding(Padding::from([5, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::Fixed(220.0)),
    ]
    .spacing(12)
    .align_y(Vertical::Center)
    .into()
}

fn opt_u32_row<'a>(
    p: ApplePalette,
    label: &str,
    placeholder: &str,
    value: Option<u32>,
    on_change: impl Fn(Option<u32>) -> Message + 'a,
) -> Element<'a, Message> {
    let val_str = value.map(|v| v.to_string()).unwrap_or_default();
    row![
        text(label.to_string())
            .font(FONT_REGULAR)
            .size(13)
            .color(p.label)
            .width(Length::Fill),
        text_input(placeholder, &val_str)
            .on_input(move |s| {
                let t = s.trim();
                if t.is_empty() {
                    on_change(None)
                } else if let Ok(n) = t.parse::<u32>() {
                    on_change(Some(n))
                } else {
                    on_change(value)
                }
            })
            .padding(Padding::from([5, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::Fixed(220.0)),
    ]
    .spacing(12)
    .align_y(Vertical::Center)
    .into()
}

fn opt_i32_row<'a>(
    p: ApplePalette,
    label: &str,
    placeholder: &str,
    value: Option<i32>,
    on_change: impl Fn(Option<i32>) -> Message + 'a,
) -> Element<'a, Message> {
    let val_str = value.map(|v| v.to_string()).unwrap_or_default();
    row![
        text(label.to_string())
            .font(FONT_REGULAR)
            .size(13)
            .color(p.label)
            .width(Length::Fill),
        text_input(placeholder, &val_str)
            .on_input(move |s| {
                let t = s.trim();
                if t.is_empty() {
                    on_change(None)
                } else if let Ok(n) = t.parse::<i32>() {
                    on_change(Some(n))
                } else {
                    on_change(value)
                }
            })
            .padding(Padding::from([5, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::Fixed(220.0)),
    ]
    .spacing(12)
    .align_y(Vertical::Center)
    .into()
}

fn opt_f32_row<'a>(
    p: ApplePalette,
    label: &str,
    placeholder: &str,
    value: Option<f32>,
    on_change: impl Fn(Option<f32>) -> Message + 'a,
) -> Element<'a, Message> {
    let val_str = value.map(|v| v.to_string()).unwrap_or_default();
    row![
        text(label.to_string())
            .font(FONT_REGULAR)
            .size(13)
            .color(p.label)
            .width(Length::Fill),
        text_input(placeholder, &val_str)
            .on_input(move |s| {
                let t = s.trim();
                if t.is_empty() {
                    on_change(None)
                } else if let Ok(n) = t.parse::<f32>() {
                    on_change(Some(n))
                } else {
                    on_change(value)
                }
            })
            .padding(Padding::from([5, 10]))
            .size(12)
            .style(theme::input_style(p))
            .width(Length::Fixed(220.0)),
    ]
    .spacing(12)
    .align_y(Vertical::Center)
    .into()
}
