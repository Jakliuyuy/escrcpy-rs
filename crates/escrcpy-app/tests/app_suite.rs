use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use escrcpy_app::app;
use escrcpy_app::glass::{LIQUID_GLASS_WGSL, LiquidGlassSpec, LiquidGlassUniforms};
use escrcpy_app::layout_math::{
    TERMINAL_MAX_LINES, TerminalBuffer, add_swipe_node, add_tap_node, clamp_window_bounds,
    compute_auto_grid, default_keymap_profile, move_keymap_node, select_work_area_for_bounds,
    vk_display_name,
};
use escrcpy_app::state::{
    AppState, Message, NavTab, PrefsScope, ScrcpyPatch, StepDraftKind,
};
use escrcpy_app::theme::{
    ApplePalette, ResolvedAppearance, wcag_contrast_ratio,
};
use escrcpy_config::{
    AccessibilitySettings, AppPaths, ConfigStore, Locale, McpPermissionTier, SavedWindowBounds,
    ThemeMode, i18n,
};
use escrcpy_platform::WindowBounds;
use escrcpy_scrcpy::KeymapNode;
use iced::Color;
use serde_json::{Value, json};

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "escrcpy-app-test-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn wgsl_liquid_glass_shader_validates_with_naga() {
    assert_eq!(std::mem::size_of::<LiquidGlassUniforms>(), 112);

    let module = naga::front::wgsl::parse_str(LIQUID_GLASS_WGSL)
        .expect("shaders/liquid_glass.wgsl must parse cleanly");
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    let info = validator
        .validate(&module)
        .expect("shaders/liquid_glass.wgsl must validate cleanly");
    assert_eq!(module.entry_points.len(), 2);
    let _ = info.get_entry_point(0);
    let _ = info.get_entry_point(1);
}

#[test]
fn theme_contrast_and_accessibility_fallbacks() {
    let variants = [
        (false, false),
        (false, true),
        (true, false),
        (true, true),
    ];

    for (is_dark, increase_contrast) in variants {
        let app = ResolvedAppearance {
            is_dark,
            reduce_motion: false,
            reduce_transparency: false,
            increase_contrast,
        };
        let p = ApplePalette::from_appearance(app);

        // Dark mode must never use pure black as grouped ground or match card surface
        if is_dark {
            assert_ne!(p.grouped_ground, Color::BLACK);
            assert_ne!(p.grouped_ground, p.card_surface);
        } else {
            assert_ne!(p.grouped_ground, p.card_surface);
        }

        // Apple HIG contrast floors: >= 4.5:1 for body text, >= 3.0:1 for bold/accent
        let primary_card = wcag_contrast_ratio(p.label, p.card_surface);
        let primary_ground = wcag_contrast_ratio(p.label, p.grouped_ground);
        let secondary_card = wcag_contrast_ratio(p.secondary_label, p.card_surface);
        let accent_btn = wcag_contrast_ratio(p.on_accent, p.accent);
        let red_btn = wcag_contrast_ratio(p.on_red, p.red);

        assert!(
            primary_card >= 7.0,
            "primary/card ratio {primary_card} too low for ({is_dark}, {increase_contrast})"
        );
        assert!(
            primary_ground >= 7.0,
            "primary/ground ratio {primary_ground} too low for ({is_dark}, {increase_contrast})"
        );
        assert!(
            secondary_card >= 4.5,
            "secondary/card ratio {secondary_card} < 4.5 for ({is_dark}, {increase_contrast})"
        );
        assert!(
            accent_btn >= 3.0,
            "on_accent/accent ratio {accent_btn} < 3.0 for ({is_dark}, {increase_contrast})"
        );
        assert!(
            red_btn >= 3.0,
            "on_red/red ratio {red_btn} < 3.0 for ({is_dark}, {increase_contrast})"
        );
        if is_dark && increase_contrast {
            assert_eq!(p.on_red, Color::BLACK);
            assert!(
                red_btn >= 4.5,
                "dark increase_contrast on_red/red ratio {red_btn} < 4.5"
            );
        }
    }

    // Reduce Transparency & Reduce Motion shader uniform fallbacks
    let a11y_app = ResolvedAppearance::resolve(
        ThemeMode::Dark,
        false,
        &AccessibilitySettings {
            reduce_motion: true,
            reduce_transparency: true,
            increase_contrast: true,
            follow_system: false,
        },
    );
    let p_a11y = ApplePalette::from_appearance(a11y_app);
    let reg_u = LiquidGlassSpec::regular(p_a11y, 14.0, 2.5).to_uniforms(240.0, 600.0);
    assert_eq!(reg_u.tint_rgba[3], 1.0);
    assert_eq!(reg_u.blur_radius_px, 0.0);
    assert_eq!(reg_u.refraction_shift_px, 0.0);
    assert_eq!(reg_u.time_sec, 0.0);
    assert_ne!(reg_u.mode_flags & (1 << 0), 0); // is_dark
    assert_ne!(reg_u.mode_flags & (1 << 2), 0); // reduce_transparency
    assert_ne!(reg_u.mode_flags & (1 << 3), 0); // reduce_motion
    assert_ne!(reg_u.mode_flags & (1 << 4), 0); // increase_contrast

    // Clear Glass capsule carries 35% dark dimming veil when transparency is enabled
    let clear_p = ApplePalette::from_appearance(ResolvedAppearance {
        is_dark: false,
        reduce_motion: false,
        reduce_transparency: false,
        increase_contrast: false,
    });
    let clear_u = LiquidGlassSpec::clear_capsule(clear_p, 22.0, 1.0).to_uniforms(186.0, 390.0);
    assert!((clear_u.dimming_alpha - 0.35).abs() < 1e-5);
    assert_ne!(clear_u.mode_flags & (1 << 1), 0); // is_clear
}

#[test]
fn i18n_keys_used_in_ui_exist_in_both_locales() {
    let required_keys = [
        "app.title",
        "app.subtitle",
        "nav.devices",
        "nav.preferences",
        "nav.files",
        "nav.terminal",
        "nav.automation",
        "nav.copilot",
        "nav.about",
        "devices.title",
        "devices.mirror",
        "devices.mirror_embedded",
        "devices.stop_mirror",
        "devices.wifi_connect",
        "devices.pair",
        "devices.pair_qr",
        "devices.mdns_scan",
        "devices.grid_layout",
        "devices.group_control",
        "devices.apps",
        "prefs.scope.global",
        "prefs.scope.device",
        "prefs.cat.common",
        "prefs.cat.video",
        "prefs.cat.audio",
        "prefs.cat.window",
        "prefs.cat.device",
        "prefs.cat.input",
        "prefs.cat.record",
        "prefs.cat.camera",
        "prefs.cat.launch",
        "files.title",
        "terminal.title",
        "automation.title",
        "copilot.title",
        "mcp.http_server",
        "about.license",
    ];
    for key in required_keys {
        assert!(!i18n::t(Locale::EnUs, key).is_empty(), "en-US missing {key}");
        assert!(!i18n::t(Locale::ZhCn, key).is_empty(), "zh-CN missing {key}");
    }
}

#[test]
fn grid_layout_auto_arrange_preserves_aspect_and_work_area() {
    let work = WindowBounds::new(0, 40, 1920, 1000);
    let serials = vec![
        "dev-a".to_string(),
        "dev-b".to_string(),
        "dev-c".to_string(),
        "dev-d".to_string(),
    ];
    let mut aspects = HashMap::new();
    aspects.insert("dev-a".to_string(), (1080, 2400));
    aspects.insert("dev-b".to_string(), (720, 1280));

    let grid = compute_auto_grid(&serials, 2, 2, work, &aspects);
    assert_eq!(grid.len(), 4);

    for (serial, b) in &grid {
        assert!(b.x >= work.x);
        assert!(b.y >= work.y);
        assert!(b.x + (b.width as i32) <= work.right());
        assert!(b.y + (b.height as i32) <= work.bottom());
        if serial == "dev-a" {
            let ratio = b.width as f32 / b.height as f32;
            let target = 1080.0 / 2400.0;
            assert!((ratio - target).abs() < 0.03, "aspect mismatch: {ratio} vs {target}");
        }
    }

    let clamped = clamp_window_bounds(
        SavedWindowBounds {
            x: 1850,
            y: 950,
            width: 400,
            height: 600,
        },
        work,
    );
    assert_eq!(clamped.x, 1520);
    assert_eq!(clamped.y, 440);
}

#[test]
fn tiny_monitor_grid_and_multimonitor_work_area_selection() {
    // 1. Multi-monitor FloatingBar work area selection (negative secondary monitor)
    let primary = WindowBounds::new(0, 0, 1920, 1040);
    let secondary = WindowBounds::new(-1920, 0, 1920, 1040);
    let areas = [primary, secondary];
    let scrcpy_on_secondary = WindowBounds::new(-1200, 120, 420, 820);
    let chosen = select_work_area_for_bounds(&areas, Some(scrcpy_on_secondary));
    assert_eq!(chosen, secondary);

    let scrcpy_on_primary = WindowBounds::new(300, 120, 420, 820);
    assert_eq!(
        select_work_area_for_bounds(&areas, Some(scrcpy_on_primary)),
        primary
    );

    // 2. Tiny monitors (200x200 and 20x20) preserve aspect ratio & stay strictly inside work_area
    let serials = vec![
        "d1".to_string(),
        "d2".to_string(),
        "d3".to_string(),
        "d4".to_string(),
    ];
    let mut aspects = HashMap::new();
    aspects.insert("d1".to_string(), (9, 16));
    aspects.insert("d2".to_string(), (9, 16));
    aspects.insert("d3".to_string(), (9, 16));
    aspects.insert("d4".to_string(), (9, 16));

    for work in [
        WindowBounds::new(0, 0, 200, 200),
        WindowBounds::new(0, 0, 20, 20),
    ] {
        let grid = compute_auto_grid(&serials, 2, 2, work, &aspects);
        assert_eq!(grid.len(), 4);
        for b in grid.values() {
            assert!(b.width >= 1 && b.height >= 1);
            assert!(b.x >= work.x);
            assert!(b.y >= work.y);
            assert!(b.x + (b.width as i32) <= work.right());
            assert!(b.y + (b.height as i32) <= work.bottom());
            let ratio = b.width as f32 / b.height as f32;
            assert!(
                (ratio - (9.0 / 16.0)).abs() < 0.15,
                "aspect distorted on tiny monitor {:?}: {b:?} ratio={ratio}",
                work
            );
        }
    }
}

#[test]
fn keymap_editor_and_terminal_ring_buffer() {
    let mut prof = default_keymap_profile("fps");
    let initial = prof.nodes.len();
    add_tap_node(&mut prof, 0x52, "Reload", 0.7, 0.8);
    add_swipe_node(&mut prof, 0x51, 0.2, 0.5, 0.4, 0.5, 200);
    assert_eq!(prof.nodes.len(), initial + 2);

    move_keymap_node(&mut prof, initial, 1.5, -0.5);
    match &prof.nodes[initial] {
        KeymapNode::Tap { x, y, .. } => {
            assert!((*x - 0.98).abs() < 1e-5);
            assert!((*y - 0.02).abs() < 1e-5);
        }
        other => panic!("expected Tap node, got {other:?}"),
    }
    assert_eq!(vk_display_name(0x20), "Space");
    assert_eq!(vk_display_name(0x57), "W");

    let mut term = TerminalBuffer::new();
    term.push_chunk(b"\x1b[32mOK\x1b[0m plain\n");
    assert_eq!(term.line_count(), 1);
    assert_eq!(term.lines()[0].spans.len(), 2);
    assert_eq!(term.lines()[0].plain_text(), "OK plain");

    // Verify 5000-line cap
    for i in 0..5120 {
        term.push_chunk(format!("line {i}\n").as_bytes());
    }
    assert_eq!(term.line_count(), TERMINAL_MAX_LINES);
}

#[test]
fn app_state_reducer_persists_settings_and_three_state_overrides() {
    let root = unique_temp_dir("reducer");
    let exe_dir = root.join("bin");
    std::fs::create_dir_all(&exe_dir).unwrap();
    let paths = AppPaths::resolve_with(exe_dir, Some(root.join("appdata")));
    let store = ConfigStore::load(&paths).unwrap();
    let mut state = AppState::new(store, false);

    let _ = app::update(&mut state, Message::SelectTab(NavTab::Preferences));
    assert_eq!(state.active_tab, NavTab::Preferences);

    let _ = app::update(&mut state, Message::ToggleLocale);
    assert_eq!(state.locale(), Locale::EnUs);

    let _ = app::update(&mut state, Message::ToggleReduceMotion(true));
    let _ = app::update(&mut state, Message::ToggleReduceTransparency(true));
    let _ = app::update(&mut state, Message::ToggleIncreaseContrast(true));
    assert!(state.appearance().reduce_motion);
    assert!(state.appearance().reduce_transparency);
    assert!(state.appearance().increase_contrast);

    // Global stay_awake = On, Device override = Explicit Off
    let _ = app::update(&mut state, Message::SetPrefsScope(PrefsScope::Global));
    let _ = app::update(
        &mut state,
        Message::UpdateScrcpyPref(ScrcpyPatch::StayAwake(Some(true))),
    );
    let _ = app::update(
        &mut state,
        Message::SetPrefsScope(PrefsScope::Device("dev-1".to_string())),
    );
    let _ = app::update(
        &mut state,
        Message::UpdateScrcpyPref(ScrcpyPatch::StayAwake(Some(false))),
    );
    assert_eq!(
        state.store.effective_scrcpy(Some("dev-1")).stay_awake,
        Some(false)
    );

    // Workflow builder & MCP permission tier
    let _ = app::update(&mut state, Message::StepDraftKindChanged(StepDraftKind::Tap));
    let _ = app::update(&mut state, Message::StepDraftXChanged("123".to_string()));
    let _ = app::update(&mut state, Message::StepDraftYChanged("456".to_string()));
    let _ = app::update(&mut state, Message::AddWorkflowStep);
    assert!(state.workflows[0].steps.len() >= 3);

    let _ = app::update(
        &mut state,
        Message::SetMcpPermissionTier(McpPermissionTier::Interactive),
    );
    let reloaded = ConfigStore::load(&paths).unwrap();
    assert_eq!(
        reloaded.config.common.mcp_permission,
        McpPermissionTier::Interactive
    );
    assert_eq!(
        reloaded.effective_scrcpy(Some("dev-1")).stay_awake,
        Some(false)
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mcp_stdio_cli_fast_path_runs_without_display_server() {
    let bin = env!("CARGO_BIN_EXE_escrcpy-rs");
    let mut child = Command::new(bin)
        .arg("--mcp-stdio")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("XDG_SESSION_TYPE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn escrcpy-rs --mcp-stdio");

    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let mut reader = BufReader::new(stdout);

    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "app-smoke", "version": "0.1" }
        }
    });
    writeln!(stdin, "{init_req}").unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
    )
    .unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" })
    )
    .unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" })
    )
    .unwrap();
    stdin.flush().unwrap();
    drop(stdin);

    let mut line1 = String::new();
    let mut line2 = String::new();
    let mut line3 = String::new();
    reader.read_line(&mut line1).unwrap();
    reader.read_line(&mut line2).unwrap();
    reader.read_line(&mut line3).unwrap();

    let v1: Value = serde_json::from_str(line1.trim()).expect("init response must be clean JSON");
    assert_eq!(v1["id"], 1);
    assert_eq!(v1["result"]["protocolVersion"], "2024-11-05");

    let v2: Value = serde_json::from_str(line2.trim()).expect("ping response must be clean JSON");
    assert_eq!(v2["id"], 2);
    assert!(v2["result"].is_object());

    let v3: Value =
        serde_json::from_str(line3.trim()).expect("tools/list response must be clean JSON");
    assert_eq!(v3["id"], 3);
    let tools = v3["result"]["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 21);

    let status = child.wait().expect("wait child");
    assert!(status.success(), "--mcp-stdio exited with {status}");
}
