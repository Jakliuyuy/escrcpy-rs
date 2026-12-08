use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use escrcpy_adb::AdbClient;
use escrcpy_config::ScrcpyPreferences;
use escrcpy_scrcpy::{
    AKEY_EVENT_ACTION_DOWN, AKEY_EVENT_ACTION_UP, AMOTION_EVENT_ACTION_DOWN,
    AMOTION_EVENT_ACTION_UP, COPY_KEY_COPY, ControlChannel, ControlMessage, DeviceMessage,
    FollowerDevice, GroupController, KeymapNode, KeymapProfile, KeymapRuntime, MacroOp,
    PointerAllocator, ScrcpyCommandBuilder, TouchSlotKey, WasdStickState,
    normalize_and_clamp_coords,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

#[test]
fn command_builder_defaults_and_full_flag_matrix() {
    let default_args = ScrcpyCommandBuilder::build_args(
        Some("127.0.0.1:55555"),
        &ScrcpyPreferences::default(),
        "",
    );
    assert_eq!(
        default_args,
        vec![
            "--serial=127.0.0.1:55555".to_string(),
            "--hwdec=auto".to_string(),
        ]
    );

    let prefs = ScrcpyPreferences {
        video_source: Some("camera".into()),
        max_size: Some(1280),
        video_bit_rate: Some("12M".into()),
        max_fps: Some(60.0),
        video_codec: Some("h265".into()),
        video_encoder: Some("OMX.google.hevc.encoder".into()),
        video_codec_options: Some("i-frame-interval=2".into()),
        display_orientation: Some("90".into()),
        capture_orientation: Some("flip0".into()),
        angle: Some(15.5),
        crop: Some("720:1280:0:0".into()),
        min_size_alignment: Some(8),
        video_buffer: Some(50),
        v4l2_buffer: Some(100),
        hwdec: Some("d3d11va".into()),
        render_driver: Some("direct3d11".into()),
        render_fit: Some("letterbox".into()),
        no_mipmaps: Some(true),
        no_downsize_on_error: Some(true),
        ignore_video_encoder_constraints: Some(true),
        audio_dup: Some(true),
        audio_source: Some("playback".into()),
        audio_codec: Some("opus".into()),
        audio_encoder: Some("c2.android.opus.encoder".into()),
        audio_codec_options: Some("opus-complexity=10".into()),
        audio_bit_rate: Some("192K".into()),
        audio_buffer: Some(40),
        audio_output_buffer: Some(10),
        require_audio: Some(true),
        window_title: Some("Pixel".into()),
        window_x: Some(100),
        window_y: Some(200),
        window_width: Some(540),
        window_height: Some(960),
        window_borderless: Some(true),
        fullscreen: Some(true),
        always_on_top: Some(true),
        disable_screensaver: Some(true),
        background_color: Some("#111216".into()),
        no_window: Some(true),
        no_window_aspect_ratio_lock: Some(true),
        screen_off_timeout: Some(60),
        stay_awake: Some(true),
        keep_active: Some(true),
        turn_screen_off: Some(true),
        power_off_on_close: Some(true),
        no_power_on: Some(true),
        show_touches: Some(true),
        no_cleanup: Some(true),
        no_clipboard_autosync: Some(true),
        push_target: Some("/sdcard/Download/".into()),
        no_control: Some(true),
        mouse: Some("uhid".into()),
        mouse_bind: Some("bhsn:++++".into()),
        keyboard: Some("uhid".into()),
        prefer_text: Some(true),
        legacy_paste: Some(true),
        no_key_repeat: Some(true),
        no_mouse_hover: Some(true),
        gamepad: Some("uhid".into()),
        shortcut_mod: Some("lalt,lsuper".into()),
        record: Some(PathBuf::from("capture.mp4")),
        record_format: Some("mp4".into()),
        record_orientation: Some("90".into()),
        time_limit: Some(300),
        no_video_playback: Some(true),
        no_audio_playback: Some(true),
        camera_id: Some("0".into()),
        camera_facing: Some("back".into()),
        camera_size: Some("1920x1080".into()),
        camera_ar: Some("16:9".into()),
        camera_fps: Some(30),
        camera_high_speed: Some(true),
        camera_torch: Some(true),
        camera_zoom: Some(2.0),
        new_display: Some("1920x1080/320".into()),
        start_app: Some("com.example.app".into()),
        display_ime_policy: Some("local".into()),
        no_vd_destroy_content: Some(true),
        no_vd_system_decorations: Some(true),
        ..Default::default()
    };

    let args = ScrcpyCommandBuilder::build_args(
        Some("emulator-5554"),
        &prefs,
        "--verbosity=debug --window-title=\"My Device\"",
    );

    for expected in [
        "--serial=emulator-5554",
        "--video-source=camera",
        "--max-size=1280",
        "--video-bit-rate=12M",
        "--max-fps=60",
        "--video-codec=h265",
        "--min-size-alignment=8",
        "--hwdec=d3d11va",
        "--render-driver=direct3d11",
        "--render-fit=letterbox",
        "--ignore-video-encoder-constraints",
        "--audio-dup",
        "--audio-source=playback",
        "--window-x=100",
        "--window-y=200",
        "--window-width=540",
        "--window-height=960",
        "--window-borderless",
        "--background-color=#111216",
        "--no-window-aspect-ratio-lock",
        "--keep-active",
        "--mouse=uhid",
        "--keyboard=uhid",
        "--prefer-text",
        "--gamepad=uhid",
        "--record=capture.mp4",
        "--camera-torch",
        "--camera-zoom=2",
        "--new-display=1920x1080/320",
        "--start-app=com.example.app",
        "--display-ime-policy=local",
        "--no-vd-destroy-content",
        "--no-vd-system-decorations",
        "--verbosity=debug",
        "--window-title=My Device",
    ] {
        assert!(args.contains(&expected.to_string()), "missing flag: {expected} in {args:?}");
    }
}

#[test]
fn command_builder_constraints_and_mutual_exclusions() {
    // 1. --flex-display suppresses --window-width and --window-height
    let flex_prefs = ScrcpyPreferences {
        flex_display: Some(true),
        window_x: Some(50),
        window_y: Some(60),
        window_width: Some(800),
        window_height: Some(600),
        new_display: Some(String::new()),
        display_id: Some(2),
        display_ime_policy: Some("hide".into()),
        ..Default::default()
    };
    let flex_args = ScrcpyCommandBuilder::build_args(Some("dev1"), &flex_prefs, "");
    assert!(flex_args.contains(&"--flex-display".to_string()));
    assert!(flex_args.contains(&"--window-x=50".to_string()));
    assert!(flex_args.contains(&"--window-y=60".to_string()));
    assert!(!flex_args.iter().any(|a| a.starts_with("--window-width")));
    assert!(!flex_args.iter().any(|a| a.starts_with("--window-height")));
    // --new-display suppresses --display-id, emits bare --new-display, allows --display-ime-policy
    assert!(flex_args.contains(&"--new-display".to_string()));
    assert!(!flex_args.iter().any(|a| a.starts_with("--display-id")));
    assert!(flex_args.contains(&"--display-ime-policy=hide".to_string()));

    // 2. --display-ime-policy suppressed when new_display is None and display_id is None or 0
    let main_disp_prefs = ScrcpyPreferences {
        display_id: Some(0),
        display_ime_policy: Some("fallback".into()),
        ..Default::default()
    };
    let main_args = ScrcpyCommandBuilder::build_args(Some("dev1"), &main_disp_prefs, "");
    assert!(main_args.contains(&"--display-id=0".to_string()));
    assert!(!main_args.iter().any(|a| a.starts_with("--display-ime-policy")));

    // 3. --display-ime-policy emitted when display_id > 0
    let sec_disp_prefs = ScrcpyPreferences {
        display_id: Some(1),
        display_ime_policy: Some("fallback".into()),
        ..Default::default()
    };
    let sec_args = ScrcpyCommandBuilder::build_args(Some("dev1"), &sec_disp_prefs, "");
    assert!(sec_args.contains(&"--display-id=1".to_string()));
    assert!(sec_args.contains(&"--display-ime-policy=fallback".to_string()));

    // 4. --otg suppresses --serial; --no-video suppresses --video-source and camera flags;
    //    --raw-key-events suppresses --prefer-text
    let otg_prefs = ScrcpyPreferences {
        otg: Some(true),
        no_video: Some(true),
        video_source: Some("camera".into()),
        camera_torch: Some(true),
        raw_key_events: Some(true),
        prefer_text: Some(true),
        ..Default::default()
    };
    let otg_args = ScrcpyCommandBuilder::build_args(Some("dev1"), &otg_prefs, "");
    assert!(otg_args.contains(&"--otg".to_string()));
    assert!(!otg_args.iter().any(|a| a.starts_with("--serial")));
    assert!(otg_args.contains(&"--no-video".to_string()));
    assert!(!otg_args.iter().any(|a| a.starts_with("--video-source")));
    assert!(!otg_args.contains(&"--camera-torch".to_string()));
    assert!(otg_args.contains(&"--raw-key-events".to_string()));
    assert!(!otg_args.contains(&"--prefer-text".to_string()));
}

#[test]
fn protocol_all_23_control_messages_exact_wire_bytes() {
    // 0: InjectKeycode (14B)
    let m0 = ControlMessage::InjectKeycode {
        action: AKEY_EVENT_ACTION_DOWN,
        keycode: 4,
        repeat: 1,
        meta_state: 0x1000,
    }
    .encode()
    .unwrap();
    assert_eq!(
        m0.as_ref(),
        &[
            0, 0, // type 0, action 0
            0, 0, 0, 4, // keycode 4
            0, 0, 0, 1, // repeat 1
            0, 0, 0x10, 0 // meta_state
        ]
    );

    // 1: InjectText
    let m1 = ControlMessage::InjectText {
        text: "abc".into(),
    }
    .encode()
    .unwrap();
    assert_eq!(m1.as_ref(), &[1, 0, 0, 0, 3, b'a', b'b', b'c']);

    // 1b: InjectText > 300B UTF-8 chunking preserves multibyte chars
    let long_text = "你好".repeat(80); // 80 * 6 = 480 bytes
    let packets = ControlMessage::InjectText {
        text: long_text.clone(),
    }
    .encode_packets()
    .unwrap();
    assert!(packets.len() >= 2);
    let mut reconstructed = String::new();
    for p in packets {
        assert_eq!(p[0], 1);
        let len = u32::from_be_bytes(p[1..5].try_into().unwrap()) as usize;
        assert!(len <= 300);
        reconstructed.push_str(std::str::from_utf8(&p[5..5 + len]).unwrap());
    }
    assert_eq!(reconstructed, long_text);

    // 2: InjectTouchEvent (32B)
    let m2 = ControlMessage::InjectTouchEvent {
        action: AMOTION_EVENT_ACTION_DOWN,
        pointer_id: 100,
        x: 360,
        y: 640,
        screen_w: 720,
        screen_h: 1280,
        pressure: 1.0,
        action_button: 1,
        buttons: 1,
    }
    .encode()
    .unwrap();
    assert_eq!(m2.len(), 32);
    assert_eq!(
        m2.as_ref(),
        &[
            2, 0, // type 2, action DOWN
            0, 0, 0, 0, 0, 0, 0, 100, // pointer_id i64
            0, 0, 0x01, 0x68, // x = 360
            0, 0, 0x02, 0x80, // y = 640
            0x02, 0xd0, // screen_w = 720
            0x05, 0x00, // screen_h = 1280
            0xff, 0xff, // pressure = 1.0 -> 0xffff
            0, 0, 0, 1, // action_button
            0, 0, 0, 1 // buttons
        ]
    );

    // 3: InjectScrollEvent (21B)
    let m3 = ControlMessage::InjectScrollEvent {
        x: 100,
        y: 200,
        screen_w: 720,
        screen_h: 1280,
        h_scroll: 16.0,
        v_scroll: -16.0,
        buttons: 0,
    }
    .encode()
    .unwrap();
    assert_eq!(m3.len(), 21);
    assert_eq!(
        m3.as_ref(),
        &[
            3, // type 3
            0, 0, 0, 100, // x
            0, 0, 0, 200, // y
            0x02, 0xd0, // 720
            0x05, 0x00, // 1280
            0x7f, 0xff, // +1.0 -> 0x7fff
            0x80, 0x00, // -1.0 -> -32768 (0x8000)
            0, 0, 0, 0 // buttons
        ]
    );

    // 4: BackOrScreenOn (2B)
    assert_eq!(
        ControlMessage::BackOrScreenOn { action: 0 }.encode().unwrap().as_ref(),
        &[4, 0]
    );
    // 5..=7: Panel actions (1B)
    assert_eq!(ControlMessage::ExpandNotificationPanel.encode().unwrap().as_ref(), &[5]);
    assert_eq!(ControlMessage::ExpandSettingsPanel.encode().unwrap().as_ref(), &[6]);
    assert_eq!(ControlMessage::CollapsePanels.encode().unwrap().as_ref(), &[7]);

    // 8: GetClipboard (2B)
    assert_eq!(
        ControlMessage::GetClipboard { copy_key: COPY_KEY_COPY }
            .encode()
            .unwrap()
            .as_ref(),
        &[8, 1]
    );

    // 9: SetClipboard
    let m9 = ControlMessage::SetClipboard {
        sequence: 0x0102_0304_0506_0708,
        paste: true,
        text: "hi".into(),
    }
    .encode()
    .unwrap();
    assert_eq!(
        m9.as_ref(),
        &[9, 1, 2, 3, 4, 5, 6, 7, 8, 1, 0, 0, 0, 2, b'h', b'i']
    );

    // 10: SetDisplayPower (2B)
    assert_eq!(
        ControlMessage::SetDisplayPower { on: true }.encode().unwrap().as_ref(),
        &[10, 1]
    );
    // 11: RotateDevice (1B)
    assert_eq!(ControlMessage::RotateDevice.encode().unwrap().as_ref(), &[11]);

    // 12: UhidCreate
    let m12 = ControlMessage::UhidCreate {
        id: 7,
        vendor_id: 0x1234,
        product_id: 0x5678,
        name: "pad".into(),
        report_desc: vec![0x05, 0x01],
    }
    .encode()
    .unwrap();
    assert_eq!(
        m12.as_ref(),
        &[12, 0, 7, 0x12, 0x34, 0x56, 0x78, 3, b'p', b'a', b'd', 0, 2, 0x05, 0x01]
    );

    // 13: UhidInput
    assert_eq!(
        ControlMessage::UhidInput {
            id: 7,
            data: vec![0xaa, 0xbb]
        }
        .encode()
        .unwrap()
        .as_ref(),
        &[13, 0, 7, 0, 2, 0xaa, 0xbb]
    );

    // 14: UhidDestroy (3B)
    assert_eq!(
        ControlMessage::UhidDestroy { id: 7 }.encode().unwrap().as_ref(),
        &[14, 0, 7]
    );

    // 15: OpenHardKeyboardSettings (1B)
    assert_eq!(
        ControlMessage::OpenHardKeyboardSettings.encode().unwrap().as_ref(),
        &[15]
    );

    // 16: StartApp (u8 len prefix!)
    assert_eq!(
        ControlMessage::StartApp {
            name: "com.a".into()
        }
        .encode()
        .unwrap()
        .as_ref(),
        &[16, 5, b'c', b'o', b'm', b'.', b'a']
    );

    // 17: ResetVideo (1B)
    assert_eq!(ControlMessage::ResetVideo.encode().unwrap().as_ref(), &[17]);
    // 18: CameraSetTorch (2B)
    assert_eq!(
        ControlMessage::CameraSetTorch { on: false }.encode().unwrap().as_ref(),
        &[18, 0]
    );
    // 19: CameraZoomIn (1B)
    assert_eq!(ControlMessage::CameraZoomIn.encode().unwrap().as_ref(), &[19]);
    // 20: CameraZoomOut (1B)
    assert_eq!(ControlMessage::CameraZoomOut.encode().unwrap().as_ref(), &[20]);
    // 21: ResizeDisplay (5B)
    assert_eq!(
        ControlMessage::ResizeDisplay {
            width: 1080,
            height: 2400
        }
        .encode()
        .unwrap()
        .as_ref(),
        &[21, 0x04, 0x38, 0x09, 0x60]
    );
    // 22: ScanFile (u32 len prefix!)
    assert_eq!(
        ControlMessage::ScanFile {
            path: "/sdcard/a.png".into()
        }
        .encode()
        .unwrap()
        .as_ref(),
        &[
            22, 0, 0, 0, 13, b'/', b's', b'd', b'c', b'a', b'r', b'd', b'/', b'a', b'.', b'p',
            b'n', b'g'
        ]
    );
}

#[test]
fn protocol_all_3_device_messages_exact_roundtrip() {
    let d0 = DeviceMessage::Clipboard {
        text: "hello-clip".into(),
    };
    let b0 = d0.encode().unwrap();
    assert_eq!(b0[0], 0);
    assert_eq!(u32::from_be_bytes(b0[1..5].try_into().unwrap()), 10);
    assert_eq!(DeviceMessage::decode(&b0).unwrap(), (d0, 15));

    let d1 = DeviceMessage::AckClipboard { sequence: 42 };
    let b1 = d1.encode().unwrap();
    assert_eq!(b1.as_ref(), &[1, 0, 0, 0, 0, 0, 0, 0, 42]);
    assert_eq!(DeviceMessage::decode(&b1).unwrap(), (d1, 9));

    let d2 = DeviceMessage::UhidOutput {
        id: 3,
        data: vec![1, 2, 3, 4],
    };
    let b2 = d2.encode().unwrap();
    assert_eq!(b2.as_ref(), &[2, 0, 3, 0, 4, 1, 2, 3, 4]);
    assert_eq!(DeviceMessage::decode(&b2).unwrap(), (d2, 9));
}

#[test]
fn pointer_allocator_deterministic_slots_and_wasd_stick() {
    let mut alloc = PointerAllocator::new();
    // Allocates 100..=109 deterministically
    for i in 0..10u32 {
        let id = alloc.press(TouchSlotKey::Key(i)).unwrap();
        assert_eq!(id, 100 + i as i64);
    }
    // Idempotent re-press returns existing slot
    assert_eq!(alloc.press(TouchSlotKey::Key(4)), Some(104));
    // 11th distinct key returns None
    assert_eq!(alloc.press(TouchSlotKey::Joystick), None);
    assert_eq!(alloc.active_count(), 10);

    // Release slots 2 and 5, then verify lowest free slot (102) is reused first
    assert_eq!(alloc.release(&TouchSlotKey::Key(2)), Some(102));
    assert_eq!(alloc.release(&TouchSlotKey::Key(5)), Some(105));
    assert_eq!(alloc.press(TouchSlotKey::Joystick), Some(102));
    assert_eq!(alloc.press(TouchSlotKey::CameraLook), Some(105));

    let drained = alloc.release_all();
    assert_eq!(drained.len(), 10);
    assert_eq!(alloc.active_count(), 0);

    // WASD joystick 60Hz interpolation
    let mut stick = WasdStickState::new(0.2, 0.7, 0.1);
    assert!(stick.step().is_none());
    stick.up = true;
    stick.right = true;
    let (a0, nx0, ny0) = stick.step().unwrap();
    assert_eq!(a0, AMOTION_EVENT_ACTION_DOWN);
    assert!(nx0 > 0.2 && ny0 < 0.7);
    let (a1, nx1, ny1) = stick.step().unwrap();
    assert_eq!(a1, 2); // ACTION_MOVE
    assert!(nx1 >= nx0 && ny1 <= ny0);
    stick.up = false;
    stick.right = false;
    let (a2, nx2, ny2) = stick.step().unwrap();
    assert_eq!(a2, AMOTION_EVENT_ACTION_UP);
    assert!((nx2 - 0.2).abs() < 1e-5 && (ny2 - 0.7).abs() < 1e-5);
}

#[tokio::test]
async fn keymap_profile_json_roundtrip_and_runtime_release_all() {
    let dir = std::env::temp_dir().join(format!("escrcpy_scrcpy_test_{}", std::process::id()));
    let path = dir.join("pubg.json");

    let profile = KeymapProfile {
        name: "FPS".into(),
        nodes: vec![
            KeymapNode::Tap {
                id: "fire".into(),
                key_code: 32,
                label: "Space".into(),
                x: 0.85,
                y: 0.80,
            },
            KeymapNode::JoystickWasd {
                id: "move".into(),
                up: 87,
                down: 83,
                left: 65,
                right: 68,
                cx: 0.20,
                cy: 0.75,
                radius: 0.12,
            },
            KeymapNode::Macro {
                id: "combo".into(),
                key_code: 81,
                ops: vec![
                    MacroOp::Tap {
                        x: 0.5,
                        y: 0.5,
                        hold_ms: 10,
                    },
                    MacroOp::WaitMs(5),
                    MacroOp::Keycode {
                        keycode: 4,
                        meta: 0,
                    },
                ],
            },
        ],
    };

    profile.save_json(&path).await.unwrap();
    let loaded = KeymapProfile::load_json(&path).await.unwrap();
    assert_eq!(profile, loaded);
    let _ = std::fs::remove_dir_all(&dir);

    // Connect runtime to mock TCP server and verify release_all emits ACTION_UP
    let (addr, mut rx, _server) = spawn_mock_scrcpy_server("MockPhone", 0).await;
    let handle = ControlChannel::connect_tcp_handshake("mock-km", addr)
        .await
        .unwrap();

    let mut rt = KeymapRuntime::new(loaded, 1080, 1920, handle.clone());
    assert!(rt.on_key_down(32).await.unwrap());
    assert!(rt.on_key_down(87).await.unwrap());
    rt.tick_joystick().await.unwrap();
    assert_eq!(rt.allocator().active_count(), 2);

    rt.release_all().await.unwrap();
    assert_eq!(rt.allocator().active_count(), 0);

    // Drain bytes sent to mock server and verify two ACTION_DOWN + two ACTION_UP 32B touch frames
    let mut received = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(400);
    while received.len() < 4 * 32 && tokio::time::Instant::now() < deadline {
        if let Ok(Some(chunk)) = tokio::time::timeout(Duration::from_millis(100), rx.recv()).await
        {
            received.extend_from_slice(&chunk);
        }
    }
    assert_eq!(received.len(), 4 * 32);
    assert_eq!(received[0], 2);
    assert_eq!(received[1], AMOTION_EVENT_ACTION_DOWN);
    assert_eq!(received[32 + 1], AMOTION_EVENT_ACTION_DOWN);
    assert_eq!(received[64 + 1], AMOTION_EVENT_ACTION_UP);
    assert_eq!(received[96 + 1], AMOTION_EVENT_ACTION_UP);

    handle.close().await.unwrap();
}

fn parse_touch_frames(bytes: &[u8]) -> Vec<(u8, i64, i32, i32)> {
    let (chunks, remainder) = bytes.as_chunks::<32>();
    assert!(remainder.is_empty(), "expected 32-byte InjectTouchEvent packets");
    chunks
        .iter()
        .map(|pkt| {
            assert_eq!(pkt[0], 2, "expected InjectTouchEvent type=2");
            let action = pkt[1];
            let pointer_id = i64::from_be_bytes(pkt[2..10].try_into().unwrap());
            let x = i32::from_be_bytes(pkt[10..14].try_into().unwrap());
            let y = i32::from_be_bytes(pkt[14..18].try_into().unwrap());
            (action, pointer_id, x, y)
        })
        .collect()
}

async fn drain_available_bytes(rx: &mut mpsc::UnboundedReceiver<Vec<u8>>, wait_ms: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms);
    while tokio::time::Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining.min(Duration::from_millis(25)), rx.recv()).await {
            Ok(Some(chunk)) => out.extend_from_slice(&chunk),
            Ok(None) => break,
            Err(_) => {
                if !out.is_empty() {
                    // Wait one short window to coalesce in-flight packets, then break on quiet
                    if let Ok(Some(chunk)) =
                        tokio::time::timeout(Duration::from_millis(20), rx.recv()).await
                    {
                        out.extend_from_slice(&chunk);
                    } else {
                        break;
                    }
                }
            }
        }
    }
    out
}

#[tokio::test]
async fn keymap_swipe_and_concurrent_tap_use_distinct_pointer_ids() {
    let profile = KeymapProfile {
        name: "SwipeVsTap".into(),
        nodes: vec![
            KeymapNode::Swipe {
                id: "dash".into(),
                key_code: 70, // F
                x1: 0.2,
                y1: 0.5,
                x2: 0.8,
                y2: 0.5,
                duration_ms: 100,
            },
            KeymapNode::Tap {
                id: "fire".into(),
                key_code: 32, // Space
                label: "Space".into(),
                x: 0.9,
                y: 0.9,
            },
        ],
    };

    let (addr, mut rx, _server) = spawn_mock_scrcpy_server("MockPhone", 0).await;
    let handle = ControlChannel::connect_tcp_handshake("mock-swipe-tap", addr)
        .await
        .unwrap();

    let mut rt = KeymapRuntime::new(profile, 1080, 1920, handle.clone());

    // Trigger Swipe (pid=100), then immediately Tap (must get pid=101, NOT 100!)
    assert!(rt.on_key_down(70).await.unwrap());
    assert_eq!(rt.allocator().active_count(), 1);
    assert!(rt.on_key_down(32).await.unwrap());
    assert_eq!(rt.allocator().active_count(), 2);

    // Release Tap while Swipe is still running, wait for Swipe to finish cleanly
    assert!(rt.on_key_up(32).await.unwrap());
    tokio::time::sleep(Duration::from_millis(220)).await;
    assert_eq!(rt.allocator().active_count(), 0);

    let raw = drain_available_bytes(&mut rx, 300).await;
    let frames = parse_touch_frames(&raw);

    let swipe_downs: Vec<_> = frames
        .iter()
        .filter(|(a, pid, _, _)| *a == AMOTION_EVENT_ACTION_DOWN && *pid == 100)
        .collect();
    let swipe_ups: Vec<_> = frames
        .iter()
        .filter(|(a, pid, _, _)| *a == AMOTION_EVENT_ACTION_UP && *pid == 100)
        .collect();
    let tap_downs: Vec<_> = frames
        .iter()
        .filter(|(a, pid, _, _)| *a == AMOTION_EVENT_ACTION_DOWN && *pid == 101)
        .collect();
    let tap_ups: Vec<_> = frames
        .iter()
        .filter(|(a, pid, _, _)| *a == AMOTION_EVENT_ACTION_UP && *pid == 101)
        .collect();

    assert_eq!(swipe_downs.len(), 1, "expected 1 swipe DOWN on pid 100: {frames:?}");
    assert_eq!(swipe_ups.len(), 1, "expected 1 swipe UP on pid 100: {frames:?}");
    assert_eq!(tap_downs.len(), 1, "expected 1 tap DOWN on pid 101: {frames:?}");
    assert_eq!(tap_ups.len(), 1, "expected 1 tap UP on pid 101: {frames:?}");

    handle.close().await.unwrap();
}

#[tokio::test]
async fn keymap_macro_holds_slot_across_ops_without_colliding_with_tap() {
    let profile = KeymapProfile {
        name: "MacroVsTap".into(),
        nodes: vec![
            KeymapNode::Macro {
                id: "combo".into(),
                key_code: 81, // Q
                ops: vec![
                    MacroOp::Tap {
                        x: 0.3,
                        y: 0.3,
                        hold_ms: 40,
                    },
                    MacroOp::WaitMs(40),
                    MacroOp::Swipe {
                        x1: 0.3,
                        y1: 0.4,
                        x2: 0.6,
                        y2: 0.4,
                        duration_ms: 50,
                    },
                ],
            },
            KeymapNode::Tap {
                id: "fire".into(),
                key_code: 32,
                label: "Space".into(),
                x: 0.9,
                y: 0.9,
            },
        ],
    };

    let (addr, mut rx, _server) = spawn_mock_scrcpy_server("MockPhone", 0).await;
    let handle = ControlChannel::connect_tcp_handshake("mock-macro-tap", addr)
        .await
        .unwrap();

    let mut rt = KeymapRuntime::new(profile, 1080, 1920, handle.clone());

    assert!(rt.on_key_down(81).await.unwrap());
    assert_eq!(rt.allocator().active_count(), 1);
    assert!(rt.on_key_down(32).await.unwrap());
    assert_eq!(rt.allocator().active_count(), 2);
    assert!(rt.on_key_up(32).await.unwrap());

    // Wait for full macro completion
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(rt.allocator().active_count(), 0);

    let raw = drain_available_bytes(&mut rx, 300).await;
    let frames = parse_touch_frames(&raw);

    let macro_downs = frames
        .iter()
        .filter(|(a, pid, _, _)| *a == AMOTION_EVENT_ACTION_DOWN && *pid == 100)
        .count();
    let macro_ups = frames
        .iter()
        .filter(|(a, pid, _, _)| *a == AMOTION_EVENT_ACTION_UP && *pid == 100)
        .count();
    let tap_downs = frames
        .iter()
        .filter(|(a, pid, _, _)| *a == AMOTION_EVENT_ACTION_DOWN && *pid == 101)
        .count();
    let tap_ups = frames
        .iter()
        .filter(|(a, pid, _, _)| *a == AMOTION_EVENT_ACTION_UP && *pid == 101)
        .count();

    assert_eq!(macro_downs, 2, "macro Tap + Swipe should emit 2 DOWNs on pid 100");
    assert_eq!(macro_ups, 2, "macro Tap + Swipe should emit 2 UPs on pid 100");
    assert_eq!(tap_downs, 1, "concurrent Tap should use distinct pid 101");
    assert_eq!(tap_ups, 1, "concurrent Tap should release distinct pid 101");

    handle.close().await.unwrap();
}

#[tokio::test]
async fn keymap_release_all_cancels_in_flight_swipe_and_macro_with_action_up() {
    let profile = KeymapProfile {
        name: "MidCancel".into(),
        nodes: vec![
            KeymapNode::Swipe {
                id: "long_swipe".into(),
                key_code: 70,
                x1: 0.1,
                y1: 0.2,
                x2: 0.9,
                y2: 0.8,
                duration_ms: 600,
            },
            KeymapNode::Macro {
                id: "long_macro".into(),
                key_code: 81,
                ops: vec![MacroOp::Tap {
                    x: 0.5,
                    y: 0.5,
                    hold_ms: 600,
                }],
            },
        ],
    };

    let (addr, mut rx, _server) = spawn_mock_scrcpy_server("MockPhone", 0).await;
    let handle = ControlChannel::connect_tcp_handshake("mock-cancel", addr)
        .await
        .unwrap();

    let mut rt = KeymapRuntime::new(profile, 1080, 1920, handle.clone());

    assert!(rt.on_key_down(70).await.unwrap());
    assert!(rt.on_key_down(81).await.unwrap());
    assert_eq!(rt.allocator().active_count(), 2);

    // Let both tasks emit their initial ACTION_DOWN / early MOVE frames
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Cancel mid-flight via release_all()
    rt.release_all().await.unwrap();
    assert_eq!(rt.allocator().active_count(), 0);

    let raw_at_release = drain_available_bytes(&mut rx, 150).await;
    let frames = parse_touch_frames(&raw_at_release);

    for pid in [100i64, 101i64] {
        let downs = frames
            .iter()
            .filter(|(a, p, _, _)| *a == AMOTION_EVENT_ACTION_DOWN && *p == pid)
            .count();
        let ups = frames
            .iter()
            .filter(|(a, p, _, _)| *a == AMOTION_EVENT_ACTION_UP && *p == pid)
            .count();
        assert_eq!(downs, 1, "expected 1 DOWN for pid {pid}: {frames:?}");
        assert_eq!(ups, 1, "expected exactly 1 ACTION_UP on release_all for pid {pid}: {frames:?}");
    }

    // Ensure no orphaned frames arrive after release_all() completes
    let late = tokio::time::timeout(Duration::from_millis(120), rx.recv()).await;
    assert!(
        late.is_err(),
        "expected zero frames after release_all(), got {late:?}"
    );

    handle.close().await.unwrap();
}

#[test]
fn group_controller_normalized_coordinate_scaling_and_rotations() {
    // Portrait 720x1280 -> 1080x1920 (rotation 0)
    let (x, y, w, h) = normalize_and_clamp_coords(720, 1280, 1080, 1920, 0, 360, 640);
    assert_eq!((x, y, w, h), (540, 960, 1080, 1920));

    // Landscape rotation=1 swaps natural 720x1280 -> effective 1280x720
    let (lx, ly, lw, lh) = normalize_and_clamp_coords(1920, 1080, 720, 1280, 1, 960, 540);
    assert_eq!((lx, ly, lw, lh), (640, 360, 1280, 720));

    // Out-of-bounds master coordinates clamp strictly to [0, eff_w-1] x [0, eff_h-1]
    let (cx_min, cy_min, _, _) = normalize_and_clamp_coords(720, 1280, 1080, 2400, 0, -50, -100);
    assert_eq!((cx_min, cy_min), (0, 0));

    let (cx_max, cy_max, _, _) = normalize_and_clamp_coords(720, 1280, 1080, 2400, 0, 9999, 9999);
    assert_eq!((cx_max, cy_max), (1079, 2399));
}

#[tokio::test]
async fn group_controller_concurrent_fanout_to_multiple_followers() {
    let (addr1, mut rx1, _) = spawn_mock_scrcpy_server("Follower1", 0).await;
    let (addr2, mut rx2, _) = spawn_mock_scrcpy_server("Follower2", 0).await;

    let ch1 = ControlChannel::connect_tcp_handshake("f1", addr1).await.unwrap();
    let ch2 = ControlChannel::connect_tcp_handshake("f2", addr2).await.unwrap();

    let mut group = GroupController::new(720, 1280);
    group.upsert_follower(FollowerDevice {
        serial: "f1".into(),
        channel: ch1.clone(),
        width: 1080,
        height: 1920,
        rotation: 0,
    });
    group.upsert_follower(FollowerDevice {
        serial: "f2".into(),
        channel: ch2.clone(),
        width: 1200,
        height: 1920,
        rotation: 1, // effective 1920x1200
    });

    let touch_res = group
        .broadcast_touch(AMOTION_EVENT_ACTION_DOWN, -1, 360, 640, 1.0)
        .await;
    assert_eq!(touch_res.len(), 2);
    assert!(touch_res.iter().all(|(_, r)| r.is_ok()));

    group.broadcast_scroll(360, 640, 0.0, 2.0, 0).await;
    group.broadcast_key(AKEY_EVENT_ACTION_DOWN, 4, 0, 0).await;
    group.broadcast_key(AKEY_EVENT_ACTION_UP, 4, 0, 0).await;
    group.broadcast_clipboard("sync-clip", true).await;

    // Touch (32) + Scroll (21) + 2 Keys (28) + Clipboard (14 + 9 = 23) = 104 bytes per follower
    let buf1 = collect_bytes(&mut rx1, 104).await;
    let buf2 = collect_bytes(&mut rx2, 104).await;

    // Verify scaled touch coordinates inside each follower's 32B packet
    let f1_x = i32::from_be_bytes(buf1[10..14].try_into().unwrap());
    let f1_y = i32::from_be_bytes(buf1[14..18].try_into().unwrap());
    assert_eq!((f1_x, f1_y), (540, 960));

    let f2_x = i32::from_be_bytes(buf2[10..14].try_into().unwrap());
    let f2_y = i32::from_be_bytes(buf2[14..18].try_into().unwrap());
    assert_eq!((f2_x, f2_y), (960, 600));

    ch1.close().await.unwrap();
    ch2.close().await.unwrap();
}

#[tokio::test]
async fn mock_scrcpy_server_handshake_retry_eof_and_device_messages() {
    // Reject first 2 connections immediately with EOF (simulating adb forward before server bind),
    // then perform full dummy byte + 64-byte UTF-8 device name handshake on attempt 3!
    let (addr, mut rx, server_handle) = spawn_mock_scrcpy_server("Pixel_9_Pro_中文", 2).await;

    let handle = ControlChannel::connect_tcp_handshake("mock-dev", addr)
        .await
        .expect("handshake should succeed after retrying EOF");

    assert_eq!(handle.device_name(), "Pixel_9_Pro_中文");

    let mut dev_rx = handle.subscribe();
    let msg = tokio::time::timeout(Duration::from_secs(2), dev_rx.recv())
        .await
        .expect("expected DeviceMessage from mock server")
        .unwrap();
    assert_eq!(
        msg,
        DeviceMessage::Clipboard {
            text: "from-device".into()
        }
    );

    handle
        .send(ControlMessage::BackOrScreenOn { action: 0 })
        .await
        .unwrap();
    let bytes = collect_bytes(&mut rx, 2).await;
    assert_eq!(bytes, vec![4, 0]);

    handle.close().await.unwrap();
    let _ = server_handle.await;
}

#[cfg(unix)]
#[tokio::test]
async fn scrcpy_process_spawn_captures_logs_and_kills() {
    use escrcpy_scrcpy::ScrcpyProcess;

    let args = vec![
        "-c".to_string(),
        "echo hello-scrcpy; sleep 10".to_string(),
    ];
    let mut proc = ScrcpyProcess::spawn_for_serial(
        "test-serial",
        std::path::Path::new("/bin/sh"),
        &args,
        &[("ESCRCPY_TEST_ENV".into(), "1".into())],
    )
    .await
    .unwrap();

    assert!(proc.pid > 0);
    let mut log_rx = proc.subscribe_logs();
    let line = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(existing) = proc
                .recent_logs()
                .into_iter()
                .find(|l| l.contains("hello-scrcpy"))
            {
                return existing;
            }
            if let Ok(l) = log_rx.recv().await
                && l.contains("hello-scrcpy")
            {
                return l;
            }
        }
    })
    .await
    .expect("expected stdout line");
    assert!(line.contains("hello-scrcpy"));

    proc.kill().await.unwrap();
    assert!(proc.try_wait().unwrap().is_some());
}

#[tokio::test]
#[ignore = "Requires live redroid Android 11 emulator on 127.0.0.1:55555 and scrcpy-server v5.0.1"]
async fn live_redroid_control_only_handshake_and_injection() {
    let serial = "127.0.0.1:55555";
    let server_jar = resolve_test_scrcpy_server()
        .expect("scrcpy-server v5.0.1 not found in ESCRCPY_RUNTIME_DIR, runtime/scrcpy, or /root/antigravity/adb-sereen/scrcpy-win64-v5.0.1");

    let adb_bin = ["/usr/bin/adb", "/opt/android-sdk/platform-tools/adb"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file());
    let adb = AdbClient::new("127.0.0.1", 5037, adb_bin);
    adb.ensure_server().await.unwrap();

    let handle = ControlChannel::connect_control_only(&adb, serial, &server_jar, 0)
        .await
        .expect("control-only scrcpy-server handshake should succeed on live redroid");

    assert!(
        !handle.device_name().trim().is_empty(),
        "expected non-empty 64-byte device name"
    );

    let geom = adb.display_geometry(serial).await.unwrap();
    let w = (geom.width.max(720)).min(u16::MAX as u32) as u16;
    let h = (geom.height.max(1280)).min(u16::MAX as u32) as u16;

    // 1. BackOrScreenOn
    handle
        .send(ControlMessage::BackOrScreenOn {
            action: AKEY_EVENT_ACTION_DOWN,
        })
        .await
        .unwrap();
    handle
        .send(ControlMessage::BackOrScreenOn {
            action: AKEY_EVENT_ACTION_UP,
        })
        .await
        .unwrap();

    // 2. Touch Down/Up at center
    handle
        .send(ControlMessage::InjectTouchEvent {
            action: AMOTION_EVENT_ACTION_DOWN,
            pointer_id: 100,
            x: i32::from(w / 2),
            y: i32::from(h / 2),
            screen_w: w,
            screen_h: h,
            pressure: 1.0,
            action_button: 0,
            buttons: 0,
        })
        .await
        .unwrap();
    handle
        .send(ControlMessage::InjectTouchEvent {
            action: AMOTION_EVENT_ACTION_UP,
            pointer_id: 100,
            x: i32::from(w / 2),
            y: i32::from(h / 2),
            screen_w: w,
            screen_h: h,
            pressure: 0.0,
            action_button: 0,
            buttons: 0,
        })
        .await
        .unwrap();

    // 3. SetClipboard with AckClipboard verification
    let mut dev_rx = handle.subscribe();
    handle
        .send(ControlMessage::SetClipboard {
            sequence: 9001,
            paste: false,
            text: "escrcpy-rs-live-check".into(),
        })
        .await
        .unwrap();

    let ack = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match dev_rx.recv().await {
                Ok(DeviceMessage::AckClipboard { sequence: 9001 }) => return true,
                Ok(_) => continue,
                Err(_) => return false,
            }
        }
    })
    .await
    .unwrap_or(false);
    assert!(ack, "expected AckClipboard(9001) from live scrcpy-server");

    assert!(!handle.is_closed());
    handle.close().await.unwrap();
}

fn resolve_test_scrcpy_server() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(dir) = std::env::var("ESCRCPY_RUNTIME_DIR") {
        let base = PathBuf::from(dir);
        candidates.push(base.join("scrcpy").join("scrcpy-server"));
        candidates.push(base.join("scrcpy-server"));
    }
    candidates.push(PathBuf::from("/root/antigravity/escrcpy-rs/runtime/scrcpy/scrcpy-server"));
    candidates.push(PathBuf::from(
        "/root/antigravity/adb-sereen/scrcpy-win64-v5.0.1/scrcpy-server",
    ));
    candidates.into_iter().find(|p| p.is_file())
}

async fn spawn_mock_scrcpy_server(
    device_name: &str,
    eof_failures_before_ok: usize,
) -> (
    std::net::SocketAddr,
    mpsc::UnboundedReceiver<Vec<u8>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    let name = device_name.to_string();
    let attempts = Arc::new(AtomicUsize::new(0));

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let n = attempts.fetch_add(1, Ordering::SeqCst);
            if n < eof_failures_before_ok {
                drop(stream);
                continue;
            }

            // Send 1-byte dummy byte + 64-byte UTF-8 null-padded device name
            let _ = stream.write_all(&[0x00]).await;
            let mut name_buf = [0u8; 64];
            let name_bytes = name.as_bytes();
            let copy_len = name_bytes.len().min(64);
            name_buf[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
            let _ = stream.write_all(&name_buf).await;

            if eof_failures_before_ok > 0 {
                let msg = DeviceMessage::Clipboard {
                    text: "from-device".into(),
                }
                .encode()
                .unwrap();
                let _ = stream.write_all(&msg).await;
            }
            let _ = stream.flush().await;

            let mut buf = [0u8; 1024];
            loop {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(k) => {
                        let _ = tx.send(buf[..k].to_vec());
                    }
                }
            }
            break;
        }
    });

    (addr, rx, handle)
}

async fn collect_bytes(rx: &mut mpsc::UnboundedReceiver<Vec<u8>>, expected: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while out.len() < expected && tokio::time::Instant::now() < deadline {
        if let Ok(Some(chunk)) = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
        {
            out.extend_from_slice(&chunk);
        }
    }
    assert_eq!(
        out.len(),
        expected,
        "expected {expected} bytes, got {}",
        out.len()
    );
    out
}
