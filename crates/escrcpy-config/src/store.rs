use std::io::Write;
use std::path::{Path, PathBuf};

use crate::{AppConfig, AppPaths, ConfigError, ConfigScope, Result, ScrcpyPreferences};

#[derive(Debug, Clone)]
pub struct ConfigStore {
    pub paths: AppPaths,
    pub config: AppConfig,
}

impl ConfigStore {
    /// Loads configuration from `paths.config_file` (creating directories if needed),
    /// or initializes defaults when no config file exists yet.
    pub fn load(paths: &AppPaths) -> Result<Self> {
        paths.ensure_dirs()?;
        let config = if paths.config_file.exists() {
            let raw = std::fs::read_to_string(&paths.config_file)?;
            let parsed: AppConfig = serde_json::from_str(&raw)?;
            validate_config(&parsed)?;
            parsed
        } else {
            AppConfig::default()
        };
        Ok(Self {
            paths: paths.clone(),
            config,
        })
    }

    /// Validates and atomically persists `self.config` to `self.paths.config_file`
    /// via a temporary sibling file and rename.
    pub fn save(&self) -> Result<()> {
        validate_config(&self.config)?;
        self.paths.ensure_dirs()?;
        let json = serde_json::to_string_pretty(&self.config)?;
        atomic_write_string(&self.paths.config_file, &json)
    }

    /// Mutates config in-memory, validates, and atomically saves (auto-save helper).
    pub fn update_and_save<F>(&mut self, mutator: F) -> Result<()>
    where
        F: FnOnce(&mut AppConfig),
    {
        let mut candidate = self.config.clone();
        mutator(&mut candidate);
        validate_config(&candidate)?;
        self.config = candidate;
        self.save()
    }

    /// Exports the current configuration as pretty-printed JSON to `dest`.
    pub fn export_json(&self, dest: &Path) -> Result<()> {
        validate_config(&self.config)?;
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.config)?;
        atomic_write_string(dest, &json)
    }

    /// Imports configuration from a JSON file, validates it, replaces `self.config`,
    /// and saves to `self.paths.config_file`.
    pub fn import_json(&mut self, src: &Path) -> Result<()> {
        let raw = std::fs::read_to_string(src)?;
        self.apply_raw_json(&raw)
    }

    /// Serializes current configuration to pretty JSON for raw JSON editing.
    pub fn to_pretty_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.config)?)
    }

    /// Parses, validates, applies, and persists raw JSON string edits.
    pub fn apply_raw_json(&mut self, raw: &str) -> Result<()> {
        let parsed: AppConfig = serde_json::from_str(raw)?;
        validate_config(&parsed)?;
        self.config = parsed;
        self.save()
    }

    /// Resets the requested configuration scope back to defaults in memory.
    pub fn reset_scope(&mut self, scope: ConfigScope) {
        match scope {
            ConfigScope::All => {
                self.config = AppConfig::default();
            }
            ConfigScope::Common => {
                self.config.common = Default::default();
            }
            ConfigScope::GlobalScrcpy => {
                self.config.global_scrcpy = ScrcpyPreferences::default_global();
            }
            ConfigScope::DeviceScrcpy(serial) => {
                self.config.device_scrcpy.remove(&serial);
            }
        }
    }

    /// Resolves effective scrcpy preferences for a device (or global if `serial` is `None`).
    pub fn effective_scrcpy(&self, serial: Option<&str>) -> ScrcpyPreferences {
        let per_device = serial.and_then(|s| self.config.device_scrcpy.get(s));
        Self::merge_scrcpy(&self.config.global_scrcpy, per_device)
    }

    /// Migrates per-device metadata and scrcpy overrides when a device identifier changes
    /// (e.g., USB serial -> wireless endpoint) or removes stale device config cleanly.
    pub fn migrate_device(&mut self, old_serial: &str, new_serial: &str) {
        if old_serial == new_serial {
            return;
        }
        if let Some(prefs) = self.config.device_scrcpy.remove(old_serial) {
            self.config
                .device_scrcpy
                .entry(new_serial.to_string())
                .or_insert(prefs);
        }
        if let Some(meta) = self.config.devices.remove(old_serial) {
            self.config
                .devices
                .entry(new_serial.to_string())
                .or_insert(meta);
        }
    }

    /// Merges `global` and optional `per_device` `ScrcpyPreferences` with 3-state semantics:
    /// - `None` (and `Some("")` for strings / empty `PathBuf`) in `per_device` inherits from `global`.
    /// - `Some(false)` on `Option<bool>` explicitly overrides `global`'s `Some(true)` to `false`.
    pub fn merge_scrcpy(
        global: &ScrcpyPreferences,
        per_device: Option<&ScrcpyPreferences>,
    ) -> ScrcpyPreferences {
        let Some(dev) = per_device else {
            return global.clone();
        };

        ScrcpyPreferences {
            // 1. Video
            no_video: merge_opt(global.no_video, dev.no_video),
            video_source: merge_str(&global.video_source, &dev.video_source),
            max_size: merge_opt(global.max_size, dev.max_size),
            video_bit_rate: merge_str(&global.video_bit_rate, &dev.video_bit_rate),
            max_fps: merge_opt(global.max_fps, dev.max_fps),
            video_codec: merge_str(&global.video_codec, &dev.video_codec),
            video_encoder: merge_str(&global.video_encoder, &dev.video_encoder),
            video_codec_options: merge_str(&global.video_codec_options, &dev.video_codec_options),
            display_orientation: merge_str(&global.display_orientation, &dev.display_orientation),
            capture_orientation: merge_str(&global.capture_orientation, &dev.capture_orientation),
            angle: merge_opt(global.angle, dev.angle),
            crop: merge_str(&global.crop, &dev.crop),
            display_id: merge_opt(global.display_id, dev.display_id),
            min_size_alignment: merge_opt(global.min_size_alignment, dev.min_size_alignment),
            video_buffer: merge_opt(global.video_buffer, dev.video_buffer),
            v4l2_buffer: merge_opt(global.v4l2_buffer, dev.v4l2_buffer),
            hwdec: merge_str(&global.hwdec, &dev.hwdec),
            render_driver: merge_str(&global.render_driver, &dev.render_driver),
            render_fit: merge_str(&global.render_fit, &dev.render_fit),
            no_mipmaps: merge_opt(global.no_mipmaps, dev.no_mipmaps),
            no_downsize_on_error: merge_opt(global.no_downsize_on_error, dev.no_downsize_on_error),
            ignore_video_encoder_constraints: merge_opt(
                global.ignore_video_encoder_constraints,
                dev.ignore_video_encoder_constraints,
            ),

            // 2. Audio
            no_audio: merge_opt(global.no_audio, dev.no_audio),
            audio_dup: merge_opt(global.audio_dup, dev.audio_dup),
            audio_source: merge_str(&global.audio_source, &dev.audio_source),
            audio_codec: merge_str(&global.audio_codec, &dev.audio_codec),
            audio_encoder: merge_str(&global.audio_encoder, &dev.audio_encoder),
            audio_codec_options: merge_str(&global.audio_codec_options, &dev.audio_codec_options),
            audio_bit_rate: merge_str(&global.audio_bit_rate, &dev.audio_bit_rate),
            audio_buffer: merge_opt(global.audio_buffer, dev.audio_buffer),
            audio_output_buffer: merge_opt(global.audio_output_buffer, dev.audio_output_buffer),
            require_audio: merge_opt(global.require_audio, dev.require_audio),

            // 3. Window
            window_title: merge_str(&global.window_title, &dev.window_title),
            window_x: merge_opt(global.window_x, dev.window_x),
            window_y: merge_opt(global.window_y, dev.window_y),
            window_width: merge_opt(global.window_width, dev.window_width),
            window_height: merge_opt(global.window_height, dev.window_height),
            window_borderless: merge_opt(global.window_borderless, dev.window_borderless),
            fullscreen: merge_opt(global.fullscreen, dev.fullscreen),
            always_on_top: merge_opt(global.always_on_top, dev.always_on_top),
            disable_screensaver: merge_opt(global.disable_screensaver, dev.disable_screensaver),
            background_color: merge_str(&global.background_color, &dev.background_color),
            no_window: merge_opt(global.no_window, dev.no_window),
            no_window_aspect_ratio_lock: merge_opt(
                global.no_window_aspect_ratio_lock,
                dev.no_window_aspect_ratio_lock,
            ),

            // 4. Device
            screen_off_timeout: merge_opt(global.screen_off_timeout, dev.screen_off_timeout),
            stay_awake: merge_opt(global.stay_awake, dev.stay_awake),
            keep_active: merge_opt(global.keep_active, dev.keep_active),
            turn_screen_off: merge_opt(global.turn_screen_off, dev.turn_screen_off),
            power_off_on_close: merge_opt(global.power_off_on_close, dev.power_off_on_close),
            no_power_on: merge_opt(global.no_power_on, dev.no_power_on),
            show_touches: merge_opt(global.show_touches, dev.show_touches),
            no_cleanup: merge_opt(global.no_cleanup, dev.no_cleanup),
            no_clipboard_autosync: merge_opt(
                global.no_clipboard_autosync,
                dev.no_clipboard_autosync,
            ),
            push_target: merge_str(&global.push_target, &dev.push_target),

            // 5. Input
            no_control: merge_opt(global.no_control, dev.no_control),
            mouse: merge_str(&global.mouse, &dev.mouse),
            mouse_bind: merge_str(&global.mouse_bind, &dev.mouse_bind),
            keyboard: merge_str(&global.keyboard, &dev.keyboard),
            prefer_text: merge_opt(global.prefer_text, dev.prefer_text),
            raw_key_events: merge_opt(global.raw_key_events, dev.raw_key_events),
            legacy_paste: merge_opt(global.legacy_paste, dev.legacy_paste),
            no_key_repeat: merge_opt(global.no_key_repeat, dev.no_key_repeat),
            no_mouse_hover: merge_opt(global.no_mouse_hover, dev.no_mouse_hover),
            gamepad: merge_str(&global.gamepad, &dev.gamepad),
            shortcut_mod: merge_str(&global.shortcut_mod, &dev.shortcut_mod),
            otg: merge_opt(global.otg, dev.otg),

            // 6. Record
            record: merge_path(&global.record, &dev.record),
            record_format: merge_str(&global.record_format, &dev.record_format),
            record_orientation: merge_str(&global.record_orientation, &dev.record_orientation),
            time_limit: merge_opt(global.time_limit, dev.time_limit),
            no_video_playback: merge_opt(global.no_video_playback, dev.no_video_playback),
            no_audio_playback: merge_opt(global.no_audio_playback, dev.no_audio_playback),

            // 7. Camera
            camera_id: merge_str(&global.camera_id, &dev.camera_id),
            camera_facing: merge_str(&global.camera_facing, &dev.camera_facing),
            camera_size: merge_str(&global.camera_size, &dev.camera_size),
            camera_ar: merge_str(&global.camera_ar, &dev.camera_ar),
            camera_fps: merge_opt(global.camera_fps, dev.camera_fps),
            camera_high_speed: merge_opt(global.camera_high_speed, dev.camera_high_speed),
            camera_torch: merge_opt(global.camera_torch, dev.camera_torch),
            camera_zoom: merge_opt(global.camera_zoom, dev.camera_zoom),

            // 8. Launch & Virtual Display
            // Note: `new_display` allows "" (virtual display inheriting device size) when explicitly set?
            // Spec §4.1 says: "`None` (and empty `Some("")` for string options) in `per_device` inherits from `global`."
            new_display: merge_str(&global.new_display, &dev.new_display),
            start_app: merge_str(&global.start_app, &dev.start_app),
            display_ime_policy: merge_str(&global.display_ime_policy, &dev.display_ime_policy),
            flex_display: merge_opt(global.flex_display, dev.flex_display),
            no_vd_destroy_content: merge_opt(
                global.no_vd_destroy_content,
                dev.no_vd_destroy_content,
            ),
            no_vd_system_decorations: merge_opt(
                global.no_vd_system_decorations,
                dev.no_vd_system_decorations,
            ),
        }
    }
}

/// Parses multiline `KEY=VALUE` environment variable text into pairs.
pub fn parse_env_vars(raw: &str) -> Vec<(String, String)> {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let (k, v) = line.split_once('=')?;
            let key = k.trim();
            if key.is_empty() {
                None
            } else {
                Some((key.to_string(), v.trim().to_string()))
            }
        })
        .collect()
}

pub fn validate_config(cfg: &AppConfig) -> Result<()> {
    if cfg.common.adb_host.trim().is_empty() {
        return Err(ConfigError::Validation(
            "adb_host must not be empty".to_string(),
        ));
    }
    if cfg.common.adb_port == 0 {
        return Err(ConfigError::Validation(
            "adb_port must be between 1 and 65535".to_string(),
        ));
    }
    if !(1..=100).contains(&cfg.common.concurrency_limit) {
        return Err(ConfigError::Validation(
            "concurrency_limit must be between 1 and 100".to_string(),
        ));
    }
    if cfg.common.mcp_http_port == 0 {
        return Err(ConfigError::Validation(
            "mcp_http_port must be between 1 and 65535".to_string(),
        ));
    }
    Ok(())
}

fn merge_opt<T: Copy>(global: Option<T>, per_device: Option<T>) -> Option<T> {
    per_device.or(global)
}

fn merge_str(global: &Option<String>, per_device: &Option<String>) -> Option<String> {
    match per_device {
        Some(val) if !val.is_empty() => Some(val.clone()),
        _ => global.clone(),
    }
}

fn merge_path(global: &Option<PathBuf>, per_device: &Option<PathBuf>) -> Option<PathBuf> {
    match per_device {
        Some(p) if !p.as_os_str().is_empty() => Some(p.clone()),
        _ => global.clone(),
    }
}

fn atomic_write_string(dest: &Path, content: &str) -> Result<()> {
    let tmp_name = format!(
        ".{}.tmp.{}",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.json"),
        std::process::id()
    );
    let tmp_path = dest.with_file_name(tmp_name);
    {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp_path, dest)?;
    Ok(())
}
