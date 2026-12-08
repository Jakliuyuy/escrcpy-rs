use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use chrono::{Local, TimeZone};
use escrcpy_adb::AdbClient;
use escrcpy_automation::{
    AutomationError, BatchRunner, BatchVariableRow, CronScheduler, ExecutionControl,
    UIAUTOMATOR_SDCARD_FALLBACK_PATH, UIAUTOMATOR_TMP_PATH, UiSelector, VariableContext, Workflow,
    WorkflowEvent, WorkflowStep, dump_ui_hierarchy, export_batch_csv, find_best_template_match,
    find_matching_nodes, match_template, parse_batch_csv, parse_bounds, parse_ui_hierarchy,
    select_node,
};
use image::{DynamicImage, GenericImageView, ImageBuffer, Luma, Rgb, RgbImage};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;

async fn read_adb_packet(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let len_str = std::str::from_utf8(&len_buf).unwrap_or("0000");
    let len = usize::from_str_radix(len_str, 16).unwrap_or(0);
    let mut payload = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut payload).await?;
    }
    Ok(String::from_utf8_lossy(&payload).into_owned())
}

async fn write_adb_okay_payload(stream: &mut TcpStream, payload: &str) -> std::io::Result<()> {
    let bytes = payload.as_bytes();
    let msg = format!("OKAY{:04x}{}", bytes.len(), payload);
    stream.write_all(msg.as_bytes()).await?;
    stream.flush().await
}

async fn spawn_mock_adb_server<F, Fut>(handler: F) -> (u16, tokio::task::JoinHandle<()>)
where
    F: Fn(TcpStream) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler = Arc::new(handler);
    let handle = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let h = Arc::clone(&handler);
            tokio::spawn(async move {
                h(stream).await;
            });
        }
    });
    (port, handle)
}

#[test]
fn variable_interpolation_and_csv_roundtrip() {
    let mut wf_vars = HashMap::new();
    wf_vars.insert("greeting".to_string(), "hello".to_string());
    wf_vars.insert("target".to_string(), "default_pkg".to_string());

    let mut dev_vars = HashMap::new();
    dev_vars.insert("target".to_string(), "com.override.app".to_string());

    let mut ctx = VariableContext::new("emulator-5554", wf_vars, dev_vars);
    ctx.step_index = 7;
    ctx.set_match_point(312, 640);

    let interpolated = ctx.interpolate(
        "dev={{deviceId}} step={{stepIndex}} xy=({{matchX}},{{matchY}}) {{greeting}} {{target}} date={{date}} ts={{timestamp}} {{missing}} {{unclosed",
    );
    assert!(interpolated.starts_with("dev=emulator-5554 step=7 xy=(312,640) hello com.override.app "));
    assert!(interpolated.contains("date=20"));
    assert!(interpolated.ends_with(" {{missing}} {{unclosed"));

    let rows = vec![
        BatchVariableRow {
            device_serial: "127.0.0.1:55555".to_string(),
            vars: HashMap::from([
                ("note".to_string(), "alpha, \"quoted\"".to_string()),
                ("pin".to_string(), "1234".to_string()),
            ]),
        },
        BatchVariableRow {
            device_serial: "usb-001".to_string(),
            vars: HashMap::from([
                ("note".to_string(), "beta".to_string()),
                ("pin".to_string(), "5678".to_string()),
            ]),
        },
    ];

    let csv = export_batch_csv(&rows);
    let parsed = parse_batch_csv(&csv).unwrap();
    assert_eq!(parsed, rows);
}

#[test]
fn workflow_json_roundtrip_all_variants() {
    let wf = Workflow {
        id: "wf-1".to_string(),
        name: "Full Parity Flow".to_string(),
        description: "Covers all 14 step variants".to_string(),
        variables: HashMap::from([("pkg".to_string(), "com.example.app".to_string())]),
        cron: Some("0 */5 * * * *".to_string()),
        steps: vec![
            WorkflowStep::Tap {
                x: "100".to_string(),
                y: "{{matchY}}".to_string(),
            },
            WorkflowStep::Swipe {
                x1: "10".to_string(),
                y1: "20".to_string(),
                x2: "300".to_string(),
                y2: "400".to_string(),
                duration_ms: 350,
            },
            WorkflowStep::Keycode { keycode: 3 },
            WorkflowStep::TextInput {
                text: "hello {{deviceId}}".to_string(),
            },
            WorkflowStep::Shell {
                command: "echo ok".to_string(),
            },
            WorkflowStep::LaunchApp {
                package: "{{pkg}}".to_string(),
                force_stop: true,
            },
            WorkflowStep::ForceStopApp {
                package: "{{pkg}}".to_string(),
            },
            WorkflowStep::InstallApk {
                apk_path: PathBuf::from("/tmp/app.apk"),
            },
            WorkflowStep::Wait { ms: 250 },
            WorkflowStep::Screenshot {
                save_dir: Some(PathBuf::from("/tmp/shots")),
            },
            WorkflowStep::Record {
                duration_secs: 5,
                save_dir: None,
            },
            WorkflowStep::UiAutomatorFind {
                selector: UiSelector {
                    text: Some("OK".to_string()),
                    text_contains: None,
                    resource_id: Some("android:id/button1".to_string()),
                    class_name: None,
                    content_desc: None,
                    index: Some(0),
                },
                timeout_ms: 2000,
                on_found: vec![WorkflowStep::Tap {
                    x: "{{matchX}}".to_string(),
                    y: "{{matchY}}".to_string(),
                }],
                on_missing: vec![WorkflowStep::Keycode { keycode: 4 }],
            },
            WorkflowStep::ImageTemplateMatch {
                template_png_base64: "AAAA".to_string(),
                roi: Some((10, 20, 100, 100)),
                threshold: 0.9,
                follow_match_point: true,
                on_found: vec![],
                on_missing: vec![],
            },
            WorkflowStep::Loop {
                count: 2,
                steps: vec![WorkflowStep::Wait { ms: 50 }],
            },
        ],
    };

    let json = wf.to_json_pretty().unwrap();
    let decoded = Workflow::from_json_str(&json).unwrap();
    assert_eq!(decoded, wf);

    let tmp = std::env::temp_dir().join(format!("escrcpy_wf_test_{}.json", std::process::id()));
    wf.save_to_file(&tmp).unwrap();
    let loaded = Workflow::load_from_file(&tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(loaded, wf);
}

#[test]
fn uiautomator_xml_parse_and_selector_matching() {
    assert_eq!(parse_bounds("[100,200][300,400]"), Some((100, 200, 300, 400)));
    assert_eq!(parse_bounds("bad"), None);

    let xml = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<hierarchy rotation="0">
  <node index="0" text="" resource-id="" class="android.widget.FrameLayout" content-desc="" bounds="[0,0][720,1280]">
    <node index="0" text="Settings &amp; More" resource-id="com.android.settings:id/title" class="android.widget.TextView" content-desc="Settings Header" bounds="[40,100][440,180]" />
    <node index="1" text="Wi-Fi" resource-id="com.android.settings:id/item" class="android.widget.TextView" content-desc="" bounds="[40,200][340,280]" />
    <node index="2" text="Bluetooth" resource-id="com.android.settings:id/item" class="android.widget.TextView" content-desc="BT Toggle" bounds="[40,300][340,380]" />
  </node>
</hierarchy>"#;

    let nodes = parse_ui_hierarchy(xml).unwrap();
    assert_eq!(nodes.len(), 4);
    assert_eq!(nodes[1].text, "Settings & More");
    assert_eq!(nodes[1].center(), (240, 140));

    let by_contains = find_matching_nodes(
        &nodes,
        &UiSelector {
            text_contains: Some("Settings".to_string()),
            ..Default::default()
        },
    );
    assert_eq!(by_contains.len(), 1);
    assert_eq!(by_contains[0].content_desc, "Settings Header");

    let second_item = select_node(
        &nodes,
        &UiSelector {
            resource_id: Some("com.android.settings:id/item".to_string()),
            class_name: Some("android.widget.TextView".to_string()),
            index: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(second_item.text, "Bluetooth");
    assert_eq!(second_item.center(), (190, 340));
}

#[tokio::test]
async fn uiautomator_dump_cleans_up_and_falls_back_to_sdcard() {
    let commands = Arc::new(Mutex::new(Vec::<String>::new()));
    let cmds_ref = Arc::clone(&commands);

    let (port, _srv) = spawn_mock_adb_server(move |mut stream| {
        let cmds_ref = Arc::clone(&cmds_ref);
        async move {
            let first = read_adb_packet(&mut stream).await.unwrap();
            if first == "host:version" {
                write_adb_okay_payload(&mut stream, "0029").await.unwrap();
                return;
            }
            if first.starts_with("host:transport:") {
                stream.write_all(b"OKAY").await.unwrap();
                let svc = read_adb_packet(&mut stream).await.unwrap();
                stream.write_all(b"OKAY").await.unwrap();
                if let Some(cmd) = svc.strip_prefix("shell:").or_else(|| svc.strip_prefix("exec:")) {
                    cmds_ref.lock().await.push(cmd.to_string());
                    if cmd.contains("cat /data/local/tmp/.escrcpy_ui.xml") {
                        stream.write_all(b"Permission denied\n").await.unwrap();
                    } else if cmd.contains("cat /sdcard/.escrcpy_ui.xml") {
                        let xml = br#"<hierarchy rotation="0"><node text="FallbackOK" resource-id="id/ok" class="android.widget.Button" content-desc="" bounds="[10,20][110,120]" /></hierarchy>"#;
                        stream.write_all(xml).await.unwrap();
                    } else {
                        stream.write_all(b"OK\n").await.unwrap();
                    }
                }
                let _ = stream.shutdown().await;
            }
        }
    })
    .await;

    let adb = AdbClient::new("127.0.0.1", port, None);
    let xml = dump_ui_hierarchy(&adb, "mock-dev").await.unwrap();
    let nodes = parse_ui_hierarchy(&xml).unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].text, "FallbackOK");
    assert_eq!(nodes[0].center(), (60, 70));

    let log = commands.lock().await;
    assert!(log.iter().any(|c| c == &format!("uiautomator dump {UIAUTOMATOR_TMP_PATH}")));
    assert!(log.iter().any(|c| c == &format!("rm -f {UIAUTOMATOR_TMP_PATH}")));
    assert!(log.iter().any(|c| c == &format!("uiautomator dump {UIAUTOMATOR_SDCARD_FALLBACK_PATH}")));
    assert!(log.iter().any(|c| c == &format!("rm -f {UIAUTOMATOR_SDCARD_FALLBACK_PATH}")));
}

fn synthetic_textured_scene_and_sprite() -> (DynamicImage, DynamicImage, u32, u32) {
    let w = 720u32;
    let h = 1280u32;
    let mut bg = RgbImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let r = ((x * 3 + y * 5) % 90 + 20) as u8;
            let g = (((x * 7) ^ (y * 11)) % 80 + 30) as u8;
            let b = ((x + y * 2) % 70 + 40) as u8;
            bg.put_pixel(x, y, Rgb([r, g, b]));
        }
    }

    let tw = 48u32;
    let th = 48u32;
    let target_x = 417u32;
    let target_y = 733u32;
    let mut tpl = RgbImage::new(tw, th);
    for y in 0..th {
        for x in 0..tw {
            let checker = ((x / 6 + y / 6) % 2) as u8;
            let val_r = if checker == 0 { 240 } else { 25 } + ((x * 3) % 15) as u8;
            let val_g = if checker == 0 { 40 } else { 210 } + ((y * 2) % 20) as u8;
            let val_b = ((x * 13 + y * 17) % 200) as u8;
            let px = Rgb([val_r, val_g, val_b]);
            tpl.put_pixel(x, y, px);
            bg.put_pixel(target_x + x, target_y + y, px);
        }
    }

    (
        DynamicImage::ImageRgb8(bg),
        DynamicImage::ImageRgb8(tpl),
        target_x,
        target_y,
    )
}

#[test]
fn template_match_synthetic_sprite_roi_and_latency() {
    let (scene, tpl, tx, ty) = synthetic_textured_scene_and_sprite();

    let started = Instant::now();
    let res = match_template(&scene, &tpl, None, 0.99).unwrap().unwrap();
    let elapsed = started.elapsed();

    assert_eq!((res.x, res.y), (tx, ty));
    assert_eq!((res.width, res.height), (48, 48));
    assert!(res.score >= 0.99, "expected score >= 0.99, got {}", res.score);
    // Should be very fast even in debug; check reasonable upper bound in dev and <50ms in opt
    #[cfg(not(debug_assertions))]
    assert!(
        elapsed < Duration::from_millis(50),
        "expected <50ms release latency, took {:?}",
        elapsed
    );
    #[cfg(debug_assertions)]
    assert!(
        elapsed < Duration::from_secs(3),
        "unexpected slow debug latency: {:?}",
        elapsed
    );

    // ROI containing sprite returns full-frame coordinates
    let roi_hit = match_template(&scene, &tpl, Some((380, 700, 140, 140)), 0.99)
        .unwrap()
        .unwrap();
    assert_eq!((roi_hit.x, roi_hit.y), (tx, ty));

    // ROI excluding sprite returns None
    let roi_miss = match_template(&scene, &tpl, Some((0, 0, 200, 200)), 0.95).unwrap();
    assert!(roi_miss.is_none());
}

#[test]
fn template_match_uniform_patch_and_oversized_guards() {
    // Solid uniform search and template -> score == 0.0 (never NaN/inf)
    let solid_search = DynamicImage::ImageLuma8(ImageBuffer::from_pixel(128, 128, Luma([128u8])));
    let solid_tpl = DynamicImage::ImageLuma8(ImageBuffer::from_pixel(24, 24, Luma([128u8])));

    let best = find_best_template_match(&solid_search, &solid_tpl, None)
        .unwrap()
        .unwrap();
    assert!(best.score.is_finite());
    assert_eq!(best.score, 0.0);
    assert!(match_template(&solid_search, &solid_tpl, None, 0.5).unwrap().is_none());

    // Non-uniform template against solid search -> still 0.0 (no NaN)
    let mut grad = ImageBuffer::new(24, 24);
    for (x, y, px) in grad.enumerate_pixels_mut() {
        *px = Luma([((x * 9 + y * 5) % 255) as u8]);
    }
    let grad_tpl = DynamicImage::ImageLuma8(grad);
    let best2 = find_best_template_match(&solid_search, &grad_tpl, None)
        .unwrap()
        .unwrap();
    assert!(best2.score.is_finite());
    assert_eq!(best2.score, 0.0);

    // Oversized template returns Ok(None)
    let small_search = DynamicImage::ImageLuma8(ImageBuffer::from_pixel(20, 20, Luma([50u8])));
    let big_tpl = DynamicImage::ImageLuma8(ImageBuffer::from_pixel(24, 20, Luma([50u8])));
    assert!(match_template(&small_search, &big_tpl, None, 0.5).unwrap().is_none());
}

#[tokio::test]
async fn cron_scheduler_parsing_next_tick_and_unregister() {
    // 5-field Unix cron normalized automatically
    let base = Local.with_ymd_and_hms(2026, 6, 15, 10, 12, 0).unwrap();
    let next_5 = CronScheduler::next_trigger_after("*/5 * * * *", base)
        .unwrap()
        .unwrap();
    assert_eq!(
        next_5,
        Local.with_ymd_and_hms(2026, 6, 15, 10, 15, 0).unwrap()
    );

    // 7-field cron expression
    let next_7 = CronScheduler::next_trigger_after("30 15 10 * * * *", base)
        .unwrap()
        .unwrap();
    assert_eq!(
        next_7,
        Local.with_ymd_and_hms(2026, 6, 15, 10, 15, 30).unwrap()
    );

    assert!(matches!(
        CronScheduler::parse_schedule("not a cron"),
        Err(AutomationError::Cron(_))
    ));

    let scheduler = CronScheduler::new();
    let (tx, _rx) = mpsc::unbounded_channel();
    let adb = Arc::new(AdbClient::new("127.0.0.1", 5037, None));
    let mut wf = Workflow::new("cron-job-1", "Nightly Tap");
    wf.cron = Some("0 0 3 * * *".to_string());

    scheduler
        .register(wf, vec![], adb, 2, tx)
        .unwrap();
    assert_eq!(scheduler.list_registered().len(), 1);
    assert!(scheduler.unregister("cron-job-1"));
    assert!(!scheduler.unregister("cron-job-1"));
    assert!(scheduler.list_registered().is_empty());
    scheduler.shutdown();
}

#[tokio::test]
async fn batch_runner_respects_concurrency_limit_and_cancellation() {
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let seen_cmds = Arc::new(Mutex::new(Vec::<(String, String)>::new()));

    let active_ref = Arc::clone(&active);
    let peak_ref = Arc::clone(&peak);
    let cmds_ref = Arc::clone(&seen_cmds);

    let (port, _srv) = spawn_mock_adb_server(move |mut stream| {
        let active_ref = Arc::clone(&active_ref);
        let peak_ref = Arc::clone(&peak_ref);
        let cmds_ref = Arc::clone(&cmds_ref);
        async move {
            let first = read_adb_packet(&mut stream).await.unwrap();
            if first == "host:version" {
                write_adb_okay_payload(&mut stream, "0029").await.unwrap();
                return;
            }
            if let Some(serial) = first.strip_prefix("host:transport:") {
                let serial = serial.to_string();
                stream.write_all(b"OKAY").await.unwrap();
                let svc = read_adb_packet(&mut stream).await.unwrap();
                stream.write_all(b"OKAY").await.unwrap();
                if let Some(cmd) = svc.strip_prefix("shell:") {
                    let cur = active_ref.fetch_add(1, Ordering::SeqCst) + 1;
                    peak_ref.fetch_max(cur, Ordering::SeqCst);
                    cmds_ref.lock().await.push((serial, cmd.to_string()));
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    active_ref.fetch_sub(1, Ordering::SeqCst);
                    stream.write_all(b"ok\n").await.unwrap();
                }
                let _ = stream.shutdown().await;
            }
        }
    })
    .await;

    let adb = Arc::new(AdbClient::new("127.0.0.1", port, None));
    let wf = Workflow {
        id: "batch-wf".to_string(),
        name: "Batch Tap".to_string(),
        description: String::new(),
        variables: HashMap::new(),
        cron: None,
        steps: vec![WorkflowStep::Tap {
            x: "{{tx}}".to_string(),
            y: "{{ty}}".to_string(),
        }],
    };

    let targets: Vec<BatchVariableRow> = (0..6)
        .map(|i| BatchVariableRow {
            device_serial: format!("dev-{i}"),
            vars: HashMap::from([
                ("tx".to_string(), format!("{}", 100 + i)),
                ("ty".to_string(), "200".to_string()),
            ]),
        })
        .collect();

    let (tx, mut rx) = mpsc::unbounded_channel();
    BatchRunner::run(Arc::clone(&adb), wf.clone(), targets.clone(), 2, CancellationToken::new(), tx)
        .await;

    let mut finished_ok = 0usize;
    while let Ok(ev) = rx.try_recv() {
        if let WorkflowEvent::Finished { ok: true, .. } = ev {
            finished_ok += 1;
        }
    }
    assert_eq!(finished_ok, 6);
    assert!(peak.load(Ordering::SeqCst) <= 2);
    assert_eq!(peak.load(Ordering::SeqCst), 2);
    assert_eq!(seen_cmds.lock().await.len(), 6);

    // Cancellation during Wait aborts promptly
    let cancel_wf = Workflow {
        id: "cancel-wf".to_string(),
        name: "Cancelable".to_string(),
        description: String::new(),
        variables: HashMap::new(),
        cron: None,
        steps: vec![WorkflowStep::Wait { ms: 5000 }],
    };
    let cancel = CancellationToken::new();
    let cancel_trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        cancel_trigger.cancel();
    });

    let (ctx_tx, mut ctx_rx) = mpsc::unbounded_channel();
    let t0 = Instant::now();
    BatchRunner::run(
        adb,
        cancel_wf,
        vec![BatchVariableRow {
            device_serial: "dev-0".to_string(),
            vars: HashMap::new(),
        }],
        1,
        cancel,
        ctx_tx,
    )
    .await;
    assert!(t0.elapsed() < Duration::from_millis(500));

    let mut saw_cancelled = false;
    while let Ok(ev) = ctx_rx.try_recv() {
        if let WorkflowEvent::Finished {
            ok: false,
            error: Some(err),
            ..
        } = ev
            && err.contains("Cancelled")
        {
            saw_cancelled = true;
        }
    }
    assert!(saw_cancelled);

    // Pause/resume sanity check
    let ctrl = ExecutionControl::default();
    assert!(!ctrl.is_paused());
    ctrl.pause();
    assert!(ctrl.is_paused());
    ctrl.resume();
    assert!(!ctrl.is_paused());
}

#[tokio::test]
#[ignore = "Requires live ADB server on 127.0.0.1:5037 and redroid emulator on 127.0.0.1:55555"]
async fn live_redroid_uiautomator_and_template_match_integration() {
    let serial = "127.0.0.1:55555";
    let adb_bin = ["/usr/bin/adb", "/opt/android-sdk/platform-tools/adb"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file());
    let adb = AdbClient::new("127.0.0.1", 5037, adb_bin);

    adb.ensure_server().await.unwrap();
    let _ = adb.connect(serial).await;

    // 1. Live uiautomator dump + quick-xml parse + cleanup verification
    let xml = dump_ui_hierarchy(&adb, serial).await.unwrap();
    let nodes = parse_ui_hierarchy(&xml).unwrap();
    assert!(!nodes.is_empty(), "expected non-empty uiautomator UI nodes");

    // Verify temporary XML was removed cleanly
    assert!(adb.sync_stat(serial, UIAUTOMATOR_TMP_PATH).await.unwrap().is_none());
    assert!(
        adb.sync_stat(serial, UIAUTOMATOR_SDCARD_FALLBACK_PATH)
            .await
            .unwrap()
            .is_none()
    );

    // 2. Capture screencap_png and run self-patch template match (NCC >= 0.99)
    let png_bytes = adb.screencap_png(serial).await.unwrap();
    let full_img = image::load_from_memory(&png_bytes).unwrap();
    let luma = full_img.to_luma8();
    let (w, h) = full_img.dimensions();
    assert!(w >= 64 && h >= 64);

    // Find a 48x48 patch with non-zero variance so NCC isn't on a solid black/white region
    let patch_w = 48u32;
    let patch_h = 48u32;
    let mut chosen = None;
    'outer: for cy in (0..=(h - patch_h)).step_by(32) {
        for cx in (0..=(w - patch_w)).step_by(32) {
            let mut min_v = 255u8;
            let mut max_v = 0u8;
            for py in 0..patch_h {
                for px in 0..patch_w {
                    let v = luma.get_pixel(cx + px, cy + py)[0];
                    min_v = min_v.min(v);
                    max_v = max_v.max(v);
                }
            }
            if max_v.saturating_sub(min_v) >= 20 {
                chosen = Some((cx, cy));
                break 'outer;
            }
        }
    }

    let (px, py) = chosen.expect("expected at least one non-uniform 48x48 patch on screen");
    let patch = full_img.crop_imm(px, py, patch_w, patch_h);

    let matched = match_template(&full_img, &patch, None, 0.99)
        .unwrap()
        .expect("expected self-patch template match >= 0.99");
    assert!(
        matched.score >= 0.99,
        "expected NCC >= 0.99, got {}",
        matched.score
    );
    assert_eq!((matched.width, matched.height), (patch_w, patch_h));

    // Verify base64 round-trip match helper as well
    let mut patch_png = Vec::new();
    patch
        .write_to(
            &mut std::io::Cursor::new(&mut patch_png),
            image::ImageFormat::Png,
        )
        .unwrap();
    let b64 = base64::engine::general_purpose::STANDARD.encode(&patch_png);
    let res_b64 = escrcpy_automation::match_template_base64(&png_bytes, &b64, None, 0.99)
        .unwrap()
        .expect("expected base64 template match >= 0.99");
    assert!(res_b64.score >= 0.99);
}
