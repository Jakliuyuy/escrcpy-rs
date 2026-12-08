pub mod i18n;
pub mod model;
pub mod paths;
pub mod store;

pub use model::{
    AccessibilitySettings, AppConfig, CloseBehavior, CommonSettings, ConfigScope,
    CopilotProviderConfig, CopilotProviderKind, DeviceMetadata, GridLayoutPreset, Locale,
    McpPermissionTier, SavedWindowBounds, ScrcpyPreferences, ThemeMode, WinBackdropMaterial,
    default_control_bar_layout,
};
pub use paths::{APP_DIR_NAME, AppPaths, ENV_RUNTIME_DIR, PORTABLE_SENTINEL, StorageMode};
pub use store::{ConfigStore, parse_env_vars, validate_config};

pub type Result<T> = std::result::Result<T, ConfigError>;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Invalid configuration value: {0}")]
    Validation(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "escrcpy-config-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn portable_vs_installed_path_resolution() {
        let root = unique_temp_dir("paths");
        let exe_installed = root.join("installed_bin");
        let exe_portable = root.join("portable_bin");
        let custom_appdata = root.join("appdata_escrcpy");
        std::fs::create_dir_all(&exe_installed).unwrap();
        std::fs::create_dir_all(&exe_portable).unwrap();
        std::fs::write(exe_portable.join(PORTABLE_SENTINEL), b"").unwrap();

        let installed = AppPaths::resolve_with(exe_installed.clone(), Some(custom_appdata.clone()));
        assert_eq!(installed.mode, StorageMode::Installed);
        assert_eq!(installed.data_dir, custom_appdata);
        assert_eq!(installed.config_file, custom_appdata.join("config.json"));
        assert_eq!(installed.logs_dir, custom_appdata.join("logs"));
        assert_eq!(installed.cache_dir, custom_appdata.join("cache"));
        assert_eq!(installed.keymaps_dir, custom_appdata.join("keymaps"));
        assert_eq!(installed.workflows_dir, custom_appdata.join("workflows"));

        let portable = AppPaths::resolve_with(exe_portable.clone(), Some(custom_appdata));
        assert_eq!(portable.mode, StorageMode::Portable);
        assert_eq!(portable.data_dir, exe_portable.join("data"));
        assert_eq!(
            portable.config_file,
            exe_portable.join("data").join("config.json")
        );

        portable.ensure_dirs().unwrap();
        assert!(portable.logs_dir.is_dir());
        assert!(portable.cache_dir.is_dir());
        assert!(portable.keymaps_dir.is_dir());
        assert!(portable.workflows_dir.is_dir());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn runtime_binary_resolution_priority() {
        let root = unique_temp_dir("runtime");
        let exe_dir = root.join("app");
        let bundled_scrcpy = exe_dir.join("runtime").join("scrcpy");
        let override_dir = root.join("user_override");
        std::fs::create_dir_all(&bundled_scrcpy).unwrap();
        std::fs::create_dir_all(&override_dir).unwrap();

        let bundled_adb = bundled_scrcpy.join(if cfg!(windows) { "adb.exe" } else { "adb" });
        let override_adb = override_dir.join(if cfg!(windows) { "adb.exe" } else { "adb" });
        let server_file = bundled_scrcpy.join("scrcpy-server");
        std::fs::write(&bundled_adb, b"bundled").unwrap();
        std::fs::write(&override_adb, b"override").unwrap();
        std::fs::write(&server_file, b"jar").unwrap();

        let paths = AppPaths::resolve_with(exe_dir, Some(root.join("appdata")));
        assert_eq!(paths.resolve_adb_bin(None), Some(bundled_adb));
        assert_eq!(
            paths.resolve_adb_bin(Some(&override_dir)),
            Some(override_adb)
        );
        assert_eq!(paths.resolve_scrcpy_server(None), Some(server_file));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn merge_scrcpy_three_state_override_and_empty_string_inheritance() {
        let mut global = ScrcpyPreferences::default_global();
        global.stay_awake = Some(true);
        global.turn_screen_off = Some(true);
        global.no_audio = Some(true);
        global.video_bit_rate = Some("8M".to_string());
        global.max_size = Some(1920);
        global.new_display = Some("1080x2400".to_string());

        let per_device = ScrcpyPreferences {
            // Explicit off overrides global Some(true)
            stay_awake: Some(false),
            // None inherits global Some(true)
            turn_screen_off: None,
            // Explicit false overrides global Some(true)
            no_audio: Some(false),
            // Empty string inherits global "8M"
            video_bit_rate: Some(String::new()),
            // Non-empty string overrides global
            new_display: Some("720x1280/320".to_string()),
            // Numeric override
            max_size: Some(1280),
            ..ScrcpyPreferences::default()
        };

        let merged = ConfigStore::merge_scrcpy(&global, Some(&per_device));
        assert_eq!(merged.stay_awake, Some(false));
        assert_eq!(merged.turn_screen_off, Some(true));
        assert_eq!(merged.no_audio, Some(false));
        assert_eq!(merged.video_bit_rate.as_deref(), Some("8M"));
        assert_eq!(merged.new_display.as_deref(), Some("720x1280/320"));
        assert_eq!(merged.max_size, Some(1280));
        assert_eq!(merged.hwdec.as_deref(), Some("auto"));
    }

    #[test]
    fn config_store_save_load_export_import_and_reset() {
        let root = unique_temp_dir("store");
        let exe_dir = root.join("bin");
        std::fs::create_dir_all(&exe_dir).unwrap();
        let paths = AppPaths::resolve_with(exe_dir, Some(root.join("appdata")));

        let mut store = ConfigStore::load(&paths).unwrap();
        assert_eq!(store.config.common.adb_host, "127.0.0.1");
        assert_eq!(store.config.common.adb_port, 5037);
        assert_eq!(store.config.global_scrcpy.hwdec.as_deref(), Some("auto"));

        store
            .update_and_save(|cfg| {
                cfg.common.language = Locale::EnUs;
                cfg.common.theme = ThemeMode::Dark;
                cfg.global_scrcpy.max_size = Some(1600);
                cfg.device_scrcpy.insert(
                    "emulator-5554".to_string(),
                    ScrcpyPreferences {
                        stay_awake: Some(false),
                        ..Default::default()
                    },
                );
            })
            .unwrap();

        let reloaded = ConfigStore::load(&paths).unwrap();
        assert_eq!(reloaded.config.common.language, Locale::EnUs);
        assert_eq!(reloaded.config.common.theme, ThemeMode::Dark);
        assert_eq!(reloaded.config.global_scrcpy.max_size, Some(1600));
        assert_eq!(
            reloaded.effective_scrcpy(Some("emulator-5554")).stay_awake,
            Some(false)
        );

        let export_file = root.join("exports").join("backup.json");
        reloaded.export_json(&export_file).unwrap();
        assert!(export_file.is_file());

        // Reset device scope only
        let mut store2 = reloaded.clone();
        store2.reset_scope(ConfigScope::DeviceScrcpy("emulator-5554".to_string()));
        assert!(!store2.config.device_scrcpy.contains_key("emulator-5554"));
        assert_eq!(store2.config.global_scrcpy.max_size, Some(1600));

        // Reset global scrcpy restores hwdec=auto and clears max_size
        store2.reset_scope(ConfigScope::GlobalScrcpy);
        assert_eq!(store2.config.global_scrcpy.max_size, None);
        assert_eq!(store2.config.global_scrcpy.hwdec.as_deref(), Some("auto"));

        // Import restores exported snapshot
        store2.import_json(&export_file).unwrap();
        assert_eq!(store2.config.global_scrcpy.max_size, Some(1600));
        assert!(store2.config.device_scrcpy.contains_key("emulator-5554"));

        // Reset all
        store2.reset_scope(ConfigScope::All);
        assert_eq!(store2.config, AppConfig::default());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn validation_rejects_invalid_values() {
        let root = unique_temp_dir("validate");
        let paths = AppPaths::resolve_with(root.clone(), Some(root.join("appdata")));
        let mut store = ConfigStore::load(&paths).unwrap();

        let err = store
            .update_and_save(|cfg| cfg.common.concurrency_limit = 0)
            .unwrap_err();
        assert!(matches!(err, ConfigError::Validation(_)));

        let err = store
            .update_and_save(|cfg| cfg.common.adb_port = 0)
            .unwrap_err();
        assert!(matches!(err, ConfigError::Validation(_)));

        let err = store
            .update_and_save(|cfg| cfg.common.adb_host = "   ".to_string())
            .unwrap_err();
        assert!(matches!(err, ConfigError::Validation(_)));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn i18n_covers_all_keys_in_en_and_zh() {
        let keys = i18n::all_keys();
        assert!(keys.len() > 80);
        for key in keys {
            let en = i18n::t(Locale::EnUs, key);
            let zh = i18n::t(Locale::ZhCn, key);
            assert!(!en.is_empty(), "Missing en-US translation for {key}");
            assert!(!zh.is_empty(), "Missing zh-CN translation for {key}");
        }
        assert_eq!(i18n::t(Locale::EnUs, "nonexistent.key"), "");
    }

    #[test]
    fn parse_env_vars_handles_comments_and_whitespace() {
        let parsed = parse_env_vars("# comment\n\n ADB_TRACE = all \nFOO=bar=baz\n=invalid\n");
        assert_eq!(
            parsed,
            vec![
                ("ADB_TRACE".to_string(), "all".to_string()),
                ("FOO".to_string(), "bar=baz".to_string()),
            ]
        );
    }
}
