use escrcpy_config::ScrcpyPreferences;

/// Deterministic CLI flag builder for `scrcpy v5.0.1`.
pub struct ScrcpyCommandBuilder;

impl ScrcpyCommandBuilder {
    /// Builds deterministic `scrcpy v5.0.1` command-line arguments from `serial`,
    /// merged [`ScrcpyPreferences`], and raw `extra_append` arguments.
    ///
    /// Enforces `scrcpy v5.0.1` mutual-exclusion & constraint rules:
    /// - `--otg` suppresses `--serial` (USB OTG mode does not use ADB serials).
    /// - `--no-video` suppresses `--video-source=camera` and camera capture flags.
    /// - `--new-display[=...]` suppresses `--display-id`.
    /// - `--raw-key-events` suppresses `--prefer-text`.
    /// - `--flex-display` suppresses `--window-width` and `--window-height`.
    /// - `--display-ime-policy=<val>` is emitted ONLY when `new_display.is_some()`
    ///   or `display_id.is_some_and(|id| id > 0)`.
    /// - Defaults `--hwdec=auto` unless overridden (when video is active and not in OTG mode).
    pub fn build_args(
        serial: Option<&str>,
        prefs: &ScrcpyPreferences,
        extra_append: &str,
    ) -> Vec<String> {
        let mut args = Vec::new();

        let otg = prefs.otg == Some(true);
        let no_video = prefs.no_video == Some(true);
        let no_audio = prefs.no_audio == Some(true);
        let flex_display = prefs.flex_display == Some(true);
        let has_new_display = prefs.new_display.is_some();

        // Target device serial (suppressed in --otg mode per mutual exclusion rule)
        if !otg
            && let Some(s) = serial.map(str::trim).filter(|s| !s.is_empty())
        {
            args.push(format!("--serial={s}"));
        }

        // 1. Video
        if no_video {
            args.push("--no-video".to_string());
        } else {
            if let Some(src) = non_empty(prefs.video_source.as_deref()) {
                args.push(format!("--video-source={src}"));
            }
            if let Some(max_size) = prefs.max_size {
                args.push(format!("--max-size={max_size}"));
            }
            if let Some(br) = non_empty(prefs.video_bit_rate.as_deref()) {
                args.push(format!("--video-bit-rate={br}"));
            }
            if let Some(fps) = prefs.max_fps {
                args.push(format!("--max-fps={}", format_f32(fps)));
            }
            if let Some(codec) = non_empty(prefs.video_codec.as_deref()) {
                args.push(format!("--video-codec={codec}"));
            }
            if let Some(enc) = non_empty(prefs.video_encoder.as_deref()) {
                args.push(format!("--video-encoder={enc}"));
            }
            if let Some(opts) = non_empty(prefs.video_codec_options.as_deref()) {
                args.push(format!("--video-codec-options={opts}"));
            }
            if let Some(ori) = non_empty(prefs.display_orientation.as_deref()) {
                args.push(format!("--display-orientation={ori}"));
            }
            if let Some(ori) = non_empty(prefs.capture_orientation.as_deref()) {
                args.push(format!("--capture-orientation={ori}"));
            }
            if let Some(angle) = prefs.angle {
                args.push(format!("--angle={}", format_f32(angle)));
            }
            if let Some(crop) = non_empty(prefs.crop.as_deref()) {
                args.push(format!("--crop={crop}"));
            }
            if !has_new_display
                && let Some(id) = prefs.display_id
            {
                args.push(format!("--display-id={id}"));
            }
            if let Some(align) = prefs.min_size_alignment {
                args.push(format!("--min-size-alignment={align}"));
            }
            if let Some(buf) = prefs.video_buffer {
                args.push(format!("--video-buffer={buf}"));
            }
            if let Some(buf) = prefs.v4l2_buffer {
                args.push(format!("--v4l2-buffer={buf}"));
            }

            if !otg {
                let hwdec = non_empty(prefs.hwdec.as_deref()).unwrap_or("auto");
                args.push(format!("--hwdec={hwdec}"));
            } else if let Some(hwdec) = non_empty(prefs.hwdec.as_deref()) {
                args.push(format!("--hwdec={hwdec}"));
            }

            if let Some(drv) = non_empty(prefs.render_driver.as_deref()) {
                args.push(format!("--render-driver={drv}"));
            }
            if let Some(fit) = non_empty(prefs.render_fit.as_deref()) {
                args.push(format!("--render-fit={fit}"));
            }
            if prefs.no_mipmaps == Some(true) {
                args.push("--no-mipmaps".to_string());
            }
            if prefs.no_downsize_on_error == Some(true) {
                args.push("--no-downsize-on-error".to_string());
            }
            if prefs.ignore_video_encoder_constraints == Some(true) {
                args.push("--ignore-video-encoder-constraints".to_string());
            }
        }

        // 2. Audio
        if no_audio {
            args.push("--no-audio".to_string());
        } else {
            if prefs.audio_dup == Some(true) {
                args.push("--audio-dup".to_string());
            }
            if let Some(src) = non_empty(prefs.audio_source.as_deref()) {
                args.push(format!("--audio-source={src}"));
            }
            if let Some(codec) = non_empty(prefs.audio_codec.as_deref()) {
                args.push(format!("--audio-codec={codec}"));
            }
            if let Some(enc) = non_empty(prefs.audio_encoder.as_deref()) {
                args.push(format!("--audio-encoder={enc}"));
            }
            if let Some(opts) = non_empty(prefs.audio_codec_options.as_deref()) {
                args.push(format!("--audio-codec-options={opts}"));
            }
            if let Some(br) = non_empty(prefs.audio_bit_rate.as_deref()) {
                args.push(format!("--audio-bit-rate={br}"));
            }
            if let Some(buf) = prefs.audio_buffer {
                args.push(format!("--audio-buffer={buf}"));
            }
            if let Some(buf) = prefs.audio_output_buffer {
                args.push(format!("--audio-output-buffer={buf}"));
            }
            if prefs.require_audio == Some(true) {
                args.push("--require-audio".to_string());
            }
        }

        // 3. Window
        if let Some(title) = non_empty(prefs.window_title.as_deref()) {
            args.push(format!("--window-title={title}"));
        }
        if let Some(x) = prefs.window_x {
            args.push(format!("--window-x={x}"));
        }
        if let Some(y) = prefs.window_y {
            args.push(format!("--window-y={y}"));
        }
        // --flex-display continuously resizes the virtual display to match window size;
        // suppress fixed --window-width / --window-height when --flex-display is active.
        if !flex_display {
            if let Some(w) = prefs.window_width {
                args.push(format!("--window-width={w}"));
            }
            if let Some(h) = prefs.window_height {
                args.push(format!("--window-height={h}"));
            }
        }
        if prefs.window_borderless == Some(true) {
            args.push("--window-borderless".to_string());
        }
        if prefs.fullscreen == Some(true) {
            args.push("--fullscreen".to_string());
        }
        if prefs.always_on_top == Some(true) {
            args.push("--always-on-top".to_string());
        }
        if prefs.disable_screensaver == Some(true) {
            args.push("--disable-screensaver".to_string());
        }
        if let Some(bg) = non_empty(prefs.background_color.as_deref()) {
            args.push(format!("--background-color={bg}"));
        }
        if prefs.no_window == Some(true) {
            args.push("--no-window".to_string());
        }
        if prefs.no_window_aspect_ratio_lock == Some(true) {
            args.push("--no-window-aspect-ratio-lock".to_string());
        }

        // 4. Device
        if let Some(timeout) = prefs.screen_off_timeout {
            args.push(format!("--screen-off-timeout={timeout}"));
        }
        if prefs.stay_awake == Some(true) {
            args.push("--stay-awake".to_string());
        }
        if prefs.keep_active == Some(true) {
            args.push("--keep-active".to_string());
        }
        if prefs.turn_screen_off == Some(true) {
            args.push("--turn-screen-off".to_string());
        }
        if prefs.power_off_on_close == Some(true) {
            args.push("--power-off-on-close".to_string());
        }
        if prefs.no_power_on == Some(true) {
            args.push("--no-power-on".to_string());
        }
        if prefs.show_touches == Some(true) {
            args.push("--show-touches".to_string());
        }
        if prefs.no_cleanup == Some(true) {
            args.push("--no-cleanup".to_string());
        }
        if prefs.no_clipboard_autosync == Some(true) {
            args.push("--no-clipboard-autosync".to_string());
        }
        if let Some(target) = non_empty(prefs.push_target.as_deref()) {
            args.push(format!("--push-target={target}"));
        }

        // 5. Input
        if prefs.no_control == Some(true) {
            args.push("--no-control".to_string());
        }
        if let Some(mouse) = non_empty(prefs.mouse.as_deref()) {
            args.push(format!("--mouse={mouse}"));
        }
        if let Some(bind) = non_empty(prefs.mouse_bind.as_deref()) {
            args.push(format!("--mouse-bind={bind}"));
        }
        if let Some(kb) = non_empty(prefs.keyboard.as_deref()) {
            args.push(format!("--keyboard={kb}"));
        }
        if prefs.raw_key_events == Some(true) {
            args.push("--raw-key-events".to_string());
        } else if prefs.prefer_text == Some(true) {
            args.push("--prefer-text".to_string());
        }
        if prefs.legacy_paste == Some(true) {
            args.push("--legacy-paste".to_string());
        }
        if prefs.no_key_repeat == Some(true) {
            args.push("--no-key-repeat".to_string());
        }
        if prefs.no_mouse_hover == Some(true) {
            args.push("--no-mouse-hover".to_string());
        }
        if let Some(gp) = non_empty(prefs.gamepad.as_deref()) {
            args.push(format!("--gamepad={gp}"));
        }
        if let Some(smod) = non_empty(prefs.shortcut_mod.as_deref()) {
            args.push(format!("--shortcut-mod={smod}"));
        }
        if otg {
            args.push("--otg".to_string());
        }

        // 6. Record
        if let Some(path) = &prefs.record {
            let s = path.to_string_lossy();
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                args.push(format!("--record={trimmed}"));
            }
        }
        if let Some(fmt) = non_empty(prefs.record_format.as_deref()) {
            args.push(format!("--record-format={fmt}"));
        }
        if let Some(ori) = non_empty(prefs.record_orientation.as_deref()) {
            args.push(format!("--record-orientation={ori}"));
        }
        if let Some(limit) = prefs.time_limit {
            args.push(format!("--time-limit={limit}"));
        }
        if prefs.no_video_playback == Some(true) {
            args.push("--no-video-playback".to_string());
        }
        if prefs.no_audio_playback == Some(true) {
            args.push("--no-audio-playback".to_string());
        }

        // 7. Camera (only when video is enabled)
        if !no_video {
            if let Some(id) = non_empty(prefs.camera_id.as_deref()) {
                args.push(format!("--camera-id={id}"));
            }
            if let Some(facing) = non_empty(prefs.camera_facing.as_deref()) {
                args.push(format!("--camera-facing={facing}"));
            }
            if let Some(size) = non_empty(prefs.camera_size.as_deref()) {
                args.push(format!("--camera-size={size}"));
            }
            if let Some(ar) = non_empty(prefs.camera_ar.as_deref()) {
                args.push(format!("--camera-ar={ar}"));
            }
            if let Some(fps) = prefs.camera_fps {
                args.push(format!("--camera-fps={fps}"));
            }
            if prefs.camera_high_speed == Some(true) {
                args.push("--camera-high-speed".to_string());
            }
            if prefs.camera_torch == Some(true) {
                args.push("--camera-torch".to_string());
            }
            if let Some(zoom) = prefs.camera_zoom {
                args.push(format!("--camera-zoom={}", format_f32(zoom)));
            }
        }

        // 8. Launch & Virtual Display
        if let Some(nd) = prefs.new_display.as_deref() {
            let trimmed = nd.trim();
            if trimmed.is_empty() {
                args.push("--new-display".to_string());
            } else {
                args.push(format!("--new-display={trimmed}"));
            }
        }
        if let Some(app) = non_empty(prefs.start_app.as_deref()) {
            args.push(format!("--start-app={app}"));
        }
        let secondary_or_virtual = has_new_display || prefs.display_id.is_some_and(|id| id > 0);
        if secondary_or_virtual
            && let Some(policy) = non_empty(prefs.display_ime_policy.as_deref())
        {
            args.push(format!("--display-ime-policy={policy}"));
        }
        if flex_display {
            args.push("--flex-display".to_string());
        }
        if prefs.no_vd_destroy_content == Some(true) {
            args.push("--no-vd-destroy-content".to_string());
        }
        if prefs.no_vd_system_decorations == Some(true) {
            args.push("--no-vd-system-decorations".to_string());
        }

        // 9. Extra raw appended args
        args.extend(parse_extra_args(extra_append));

        args
    }
}

/// Splits shell-like extra arguments supporting single quotes, double quotes, and backslash escapes.
pub fn parse_extra_args(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = raw.chars().peekable();

    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                } else {
                    current.push(c);
                }
                in_token = true;
            }
            Some('"') => {
                if c == '"' {
                    quote = None;
                } else if c == '\\' {
                    if let Some(&next) = chars.peek()
                        && matches!(next, '"' | '\\' | '$' | '`')
                    {
                        current.push(chars.next().unwrap());
                    } else {
                        current.push('\\');
                    }
                } else {
                    current.push(c);
                }
                in_token = true;
            }
            None => {
                if c.is_whitespace() {
                    if in_token {
                        out.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                } else if c == '\'' || c == '"' {
                    quote = Some(c);
                    in_token = true;
                } else if c == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                        in_token = true;
                    }
                } else {
                    current.push(c);
                    in_token = true;
                }
            }
            Some(_) => unreachable!(),
        }
    }

    if in_token {
        out.push(current);
    }

    out
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|v| !v.is_empty())
}

fn format_f32(v: f32) -> String {
    if (v.fract()).abs() < f32::EPSILON {
        format!("{}", v.trunc() as i64)
    } else {
        format!("{v}")
    }
}
