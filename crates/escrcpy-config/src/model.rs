use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    Light,
    Dark,
    #[default]
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Locale {
    #[serde(rename = "en-US")]
    EnUs,
    #[serde(rename = "zh-CN")]
    #[default]
    ZhCn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CloseBehavior {
    #[default]
    Ask,
    Quit,
    MinimizeToTray,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WinBackdropMaterial {
    #[default]
    None,
    Mica,
    Acrylic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum McpPermissionTier {
    #[default]
    ReadOnly,
    Interactive,
    FullControl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccessibilitySettings {
    pub reduce_motion: bool,
    pub reduce_transparency: bool,
    pub increase_contrast: bool,
    pub follow_system: bool,
}

impl Default for AccessibilitySettings {
    fn default() -> Self {
        Self {
            reduce_motion: false,
            reduce_transparency: false,
            increase_contrast: false,
            follow_system: true,
        }
    }
}

pub fn default_control_bar_layout() -> Vec<String> {
    [
        "switch",
        "home",
        "back",
        "app",
        "screen_off",
        "notifications",
        "power",
        "rotation",
        "volume_up",
        "volume_down",
        "volume_mute",
        "screenshot",
        "reboot",
        "install_apk",
        "files",
        "terminal",
        "gnirehtet",
        "group_control",
        "keymap",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommonSettings {
    pub theme: ThemeMode,
    pub language: Locale,
    pub close_behavior: CloseBehavior,
    pub save_dir: Option<PathBuf>,
    pub adb_dir: Option<PathBuf>,
    pub scrcpy_dir: Option<PathBuf>,
    pub gnirehtet_dir: Option<PathBuf>,
    pub adb_host: String,
    pub adb_port: u16,
    pub concurrency_limit: usize,
    pub scrcpy_append: String,
    pub gnirehtet_append: String,
    pub environment_variables: String,
    pub auto_connect: bool,
    pub auto_mirror: bool,
    pub float_control: bool,
    pub edge_hidden: bool,
    pub embedded_mirror: bool,
    pub win11_material: WinBackdropMaterial,
    pub gnirehtet_fix: bool,
    pub debug: bool,
    pub auto_launch: bool,
    pub auto_check_update: bool,
    pub accessibility: AccessibilitySettings,
    pub control_bar_layout: Vec<String>,
    pub mcp_http_enabled: bool,
    pub mcp_http_port: u16,
    pub mcp_permission: McpPermissionTier,
    pub copilot_providers: Vec<CopilotProviderConfig>,
    pub active_copilot_provider: Option<String>,
}

impl Default for CommonSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            language: Locale::ZhCn,
            close_behavior: CloseBehavior::Ask,
            save_dir: None,
            adb_dir: None,
            scrcpy_dir: None,
            gnirehtet_dir: None,
            adb_host: "127.0.0.1".to_string(),
            adb_port: 5037,
            concurrency_limit: 5,
            scrcpy_append: String::new(),
            gnirehtet_append: String::new(),
            environment_variables: String::new(),
            auto_connect: true,
            auto_mirror: false,
            float_control: true,
            edge_hidden: false,
            embedded_mirror: false,
            win11_material: WinBackdropMaterial::None,
            gnirehtet_fix: false,
            debug: false,
            auto_launch: false,
            auto_check_update: true,
            accessibility: AccessibilitySettings::default(),
            control_bar_layout: default_control_bar_layout(),
            mcp_http_enabled: false,
            mcp_http_port: 27190,
            mcp_permission: McpPermissionTier::ReadOnly,
            copilot_providers: Vec::new(),
            active_copilot_provider: None,
        }
    }
}

/// 8 scrcpy categories (plus CommonSettings = 9 preference categories total):
/// Video, Audio, Window, Device, Input, Record, Camera, Launch & Virtual Display.
///
/// Every field is `Option<T>` so per-device configurations cleanly represent
/// 3-state inheritance (`None` = Inherit from global, `Some(true/val)` = Override On/Value,
/// `Some(false)` = Explicit Off overriding global `Some(true)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ScrcpyPreferences {
    // 1. Video
    pub no_video: Option<bool>,
    pub video_source: Option<String>,
    pub max_size: Option<u32>,
    pub video_bit_rate: Option<String>,
    pub max_fps: Option<f32>,
    pub video_codec: Option<String>,
    pub video_encoder: Option<String>,
    pub video_codec_options: Option<String>,
    pub display_orientation: Option<String>,
    pub capture_orientation: Option<String>,
    pub angle: Option<f32>,
    pub crop: Option<String>,
    pub display_id: Option<u32>,
    pub min_size_alignment: Option<u8>,
    pub video_buffer: Option<u32>,
    pub v4l2_buffer: Option<u32>,
    pub hwdec: Option<String>,
    pub render_driver: Option<String>,
    pub render_fit: Option<String>,
    pub no_mipmaps: Option<bool>,
    pub no_downsize_on_error: Option<bool>,
    pub ignore_video_encoder_constraints: Option<bool>,

    // 2. Audio
    pub no_audio: Option<bool>,
    pub audio_dup: Option<bool>,
    pub audio_source: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_encoder: Option<String>,
    pub audio_codec_options: Option<String>,
    pub audio_bit_rate: Option<String>,
    pub audio_buffer: Option<u32>,
    pub audio_output_buffer: Option<u32>,
    pub require_audio: Option<bool>,

    // 3. Window
    pub window_title: Option<String>,
    pub window_x: Option<i32>,
    pub window_y: Option<i32>,
    pub window_width: Option<u32>,
    pub window_height: Option<u32>,
    pub window_borderless: Option<bool>,
    pub fullscreen: Option<bool>,
    pub always_on_top: Option<bool>,
    pub disable_screensaver: Option<bool>,
    pub background_color: Option<String>,
    pub no_window: Option<bool>,
    pub no_window_aspect_ratio_lock: Option<bool>,

    // 4. Device
    pub screen_off_timeout: Option<u32>,
    pub stay_awake: Option<bool>,
    pub keep_active: Option<bool>,
    pub turn_screen_off: Option<bool>,
    pub power_off_on_close: Option<bool>,
    pub no_power_on: Option<bool>,
    pub show_touches: Option<bool>,
    pub no_cleanup: Option<bool>,
    pub no_clipboard_autosync: Option<bool>,
    pub push_target: Option<String>,

    // 5. Input
    pub no_control: Option<bool>,
    pub mouse: Option<String>,
    pub mouse_bind: Option<String>,
    pub keyboard: Option<String>,
    pub prefer_text: Option<bool>,
    pub raw_key_events: Option<bool>,
    pub legacy_paste: Option<bool>,
    pub no_key_repeat: Option<bool>,
    pub no_mouse_hover: Option<bool>,
    pub gamepad: Option<String>,
    pub shortcut_mod: Option<String>,
    pub otg: Option<bool>,

    // 6. Record
    pub record: Option<PathBuf>,
    pub record_format: Option<String>,
    pub record_orientation: Option<String>,
    pub time_limit: Option<u32>,
    pub no_video_playback: Option<bool>,
    pub no_audio_playback: Option<bool>,

    // 7. Camera
    pub camera_id: Option<String>,
    pub camera_facing: Option<String>,
    pub camera_size: Option<String>,
    pub camera_ar: Option<String>,
    pub camera_fps: Option<u32>,
    pub camera_high_speed: Option<bool>,
    pub camera_torch: Option<bool>,
    pub camera_zoom: Option<f32>,

    // 8. Launch & Virtual Display
    pub new_display: Option<String>,
    pub start_app: Option<String>,
    pub display_ime_policy: Option<String>,
    pub flex_display: Option<bool>,
    pub no_vd_destroy_content: Option<bool>,
    pub no_vd_system_decorations: Option<bool>,
}

impl ScrcpyPreferences {
    /// Default global scrcpy profile (sets `--hwdec=auto` favoring hardware decoding).
    pub fn default_global() -> Self {
        Self {
            hwdec: Some("auto".to_string()),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DeviceMetadata {
    pub remark: Option<String>,
    pub wifi_auto_connect: bool,
    pub last_ip: Option<String>,
    pub last_port: Option<u16>,
    pub active_keymap: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum CopilotProviderKind {
    #[default]
    OpenAi,
    Anthropic,
    Ollama,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopilotProviderConfig {
    pub id: String,
    pub name: String,
    pub kind: CopilotProviderKind,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl Default for CopilotProviderConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: CopilotProviderKind::OpenAi,
            base_url: "https://api.openai.com/v1".to_string(),
            api_key: String::new(),
            model: "gpt-4o-mini".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedWindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GridLayoutPreset {
    pub id: String,
    pub name: String,
    pub cols: u32,
    pub rows: u32,
    pub device_windows: HashMap<String, SavedWindowBounds>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigScope {
    All,
    Common,
    GlobalScrcpy,
    DeviceScrcpy(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub common: CommonSettings,
    pub global_scrcpy: ScrcpyPreferences,
    pub device_scrcpy: HashMap<String, ScrcpyPreferences>,
    pub devices: HashMap<String, DeviceMetadata>,
    pub wireless_history: Vec<String>,
    pub grid_layouts: Vec<GridLayoutPreset>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            common: CommonSettings::default(),
            global_scrcpy: ScrcpyPreferences::default_global(),
            device_scrcpy: HashMap::new(),
            devices: HashMap::new(),
            wireless_history: Vec::new(),
            grid_layouts: Vec::new(),
        }
    }
}
