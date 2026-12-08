use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use escrcpy_adb::AdbClient;
use escrcpy_automation::{Workflow, WorkflowStep};
use escrcpy_config::{CopilotProviderConfig, CopilotProviderKind, McpPermissionTier};
use escrcpy_mcp::{
    ConfirmFn, CopilotClient, CopilotMessage, CopilotStreamEvent, JSONRPC_INVALID_PARAMS,
    JSONRPC_INVALID_REQUEST, JSONRPC_METHOD_NOT_FOUND, JSONRPC_PARSE_ERROR,
    JSONRPC_PERMISSION_DENIED, MCP_PROTOCOL_VERSION, McpError, McpServer, ToolContext, ToolRegistry,
};
use futures::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const SAMPLE_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15c4\x89\x00\x00\x00\nIDATx\x9cc\x00\x01\x00\x00\x05\x00\x01\r\n-\xb4\x00\x00\x00\x00IEND\xaeB`\x82";

#[derive(Default)]
struct MockAdbState {
    commands: Mutex<Vec<String>>,
    files: Mutex<HashMap<String, Vec<u8>>>,
}

async fn read_adb_packet(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let len_str = std::str::from_utf8(&len_buf).unwrap_or("0000");
    let len = usize::from_str_radix(len_str, 16).unwrap_or(0);
    let mut buf = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut buf).await?;
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

async fn write_adb_hex_str(stream: &mut TcpStream, s: &str) -> std::io::Result<()> {
    let header = format!("OKAY{:04x}", s.len());
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(s.as_bytes()).await?;
    stream.flush().await
}

async fn spawn_mock_adb_server() -> (u16, Arc<MockAdbState>, CancellationToken) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state = Arc::new(MockAdbState::default());
    let cancel = CancellationToken::new();

    let state_bg = Arc::clone(&state);
    let cancel_bg = cancel.clone();
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                res = listener.accept() => res,
                _ = cancel_bg.cancelled() => break,
            };
            let Ok((mut stream, _)) = accepted else {
                break;
            };
            let st = Arc::clone(&state_bg);
            tokio::spawn(async move {
                let Ok(cmd) = read_adb_packet(&mut stream).await else {
                    return;
                };
                match cmd.as_str() {
                    "host:version" => {
                        let _ = write_adb_hex_str(&mut stream, "0029").await;
                    }
                    "host:devices-l" => {
                        let _ = write_adb_hex_str(
                            &mut stream,
                            "emulator-5554          device product:sdk model:Pixel_6 device:oriole transport_id:1\n",
                        )
                        .await;
                    }
                    c if c.starts_with("host:transport:") => {
                        let _ = stream.write_all(b"OKAY").await;
                        let Ok(service) = read_adb_packet(&mut stream).await else {
                            return;
                        };
                        let _ = stream.write_all(b"OKAY").await;

                        if let Some(shell_cmd) = service.strip_prefix("shell:") {
                            st.commands.lock().await.push(shell_cmd.to_string());
                            let reply = mock_shell_reply(shell_cmd);
                            let _ = stream.write_all(reply.as_bytes()).await;
                            let _ = stream.shutdown().await;
                        } else if let Some(exec_cmd) = service.strip_prefix("exec:") {
                            st.commands.lock().await.push(format!("exec:{exec_cmd}"));
                            if exec_cmd == "screencap -p" {
                                let _ = stream.write_all(SAMPLE_PNG).await;
                            } else if exec_cmd.starts_with("cat ") {
                                let xml = r#"<?xml version="1.0" encoding="UTF-8"?><hierarchy rotation="0"><node text="Settings" resource-id="com.android:id/title" class="android.widget.TextView" content-desc="" bounds="[10,20][110,120]" /></hierarchy>"#;
                                let _ = stream.write_all(xml.as_bytes()).await;
                            }
                            let _ = stream.shutdown().await;
                        } else if service == "sync:" {
                            handle_mock_sync(&mut stream, &st).await;
                        }
                    }
                    _ => {
                        let msg = format!("unknown cmd {cmd}");
                        let hdr = format!("FAIL{:04x}{msg}", msg.len());
                        let _ = stream.write_all(hdr.as_bytes()).await;
                    }
                }
            });
        }
    });

    (port, state, cancel)
}

fn mock_shell_reply(cmd: &str) -> String {
    if cmd.contains("echo __MANUF__") {
        return "\
__MANUF__\nGoogle\n\
__BRAND__\nGoogle\n\
__MODEL__\nPixel 6\n\
__REL__\n11\n\
__SDK__\n30\n\
__WMSIZE__\nPhysical size: 1080x2400\n\
__BATT__\n  AC powered: false\n  USB powered: true\n  level: 88\n  scale: 100\n  status: 2\n\
__IP__\n2: wlan0    inet 192.168.1.42/24 brd 192.168.1.255 scope global wlan0\n"
            .to_string();
    }
    if cmd.starts_with("pm list packages -f -3") {
        return "package:/data/app/demo/base.apk=com.example.demo\n".to_string();
    }
    if cmd.starts_with("pm list packages -f -s") {
        return "package:/system/app/Settings/Settings.apk=com.android.settings\n".to_string();
    }
    if cmd.starts_with("dumpsys package packages") {
        return "Package [com.example.demo]\n  versionName=1.2.3\n".to_string();
    }
    if cmd.starts_with("settings get system user_rotation") {
        return "1\n".to_string();
    }
    if cmd.starts_with("pm install") || cmd.starts_with("pm uninstall") {
        return "Success\n".to_string();
    }
    if cmd.contains("__ESCRCPY_EC:") {
        return "\n__ESCRCPY_EC:0".to_string();
    }
    if cmd.starts_with("uiautomator dump") {
        return "UI hierchary dumped to: /data/local/tmp/.escrcpy_ui.xml\n".to_string();
    }
    "ok\n".to_string()
}

async fn handle_mock_sync(stream: &mut TcpStream, state: &MockAdbState) {
    loop {
        let mut id = [0u8; 4];
        if stream.read_exact(&mut id).await.is_err() {
            break;
        }
        let mut len_buf = [0u8; 4];
        if stream.read_exact(&mut len_buf).await.is_err() {
            break;
        }
        let len = u32::from_le_bytes(len_buf) as usize;
        let mut arg = vec![0u8; len];
        if len > 0 && stream.read_exact(&mut arg).await.is_err() {
            break;
        }

        match &id {
            b"QUIT" => break,
            b"LIS2" => {
                // One DNT2 file entry "hello.txt" + DONE
                let mut body = [0u8; 68];
                body[20..24].copy_from_slice(&0o100644u32.to_le_bytes()); // mode
                body[36..44].copy_from_slice(&42u64.to_le_bytes()); // size
                body[52..60].copy_from_slice(&1700000000i64.to_le_bytes()); // mtime
                let name = b"hello.txt";
                let _ = stream.write_all(b"DNT2").await;
                let _ = stream.write_all(&body).await;
                let _ = stream.write_all(&(name.len() as u32).to_le_bytes()).await;
                let _ = stream.write_all(name).await;
                let _ = stream.write_all(b"DONE").await;
                let _ = stream.write_all(&[0u8; 72]).await;
                let _ = stream.flush().await;
            }
            b"STA2" => {
                let path = String::from_utf8_lossy(&arg).into_owned();
                let size = state
                    .files
                    .lock()
                    .await
                    .get(&path)
                    .map(|v| v.len() as u64)
                    .unwrap_or(11);
                let mut body = [0u8; 68];
                body[20..24].copy_from_slice(&0o100644u32.to_le_bytes());
                body[36..44].copy_from_slice(&size.to_le_bytes());
                body[52..60].copy_from_slice(&1700000000i64.to_le_bytes());
                let _ = stream.write_all(b"STA2").await;
                let _ = stream.write_all(&body).await;
                let _ = stream.flush().await;
            }
            b"SEND" => {
                let spec = String::from_utf8_lossy(&arg).into_owned();
                let remote_path = spec.split(',').next().unwrap_or("").to_string();
                let mut data = Vec::new();
                loop {
                    let mut pkt_id = [0u8; 4];
                    if stream.read_exact(&mut pkt_id).await.is_err() {
                        return;
                    }
                    let mut pkt_len_buf = [0u8; 4];
                    if stream.read_exact(&mut pkt_len_buf).await.is_err() {
                        return;
                    }
                    let pkt_len = u32::from_le_bytes(pkt_len_buf) as usize;
                    match &pkt_id {
                        b"DATA" => {
                            let mut chunk = vec![0u8; pkt_len];
                            if pkt_len > 0 && stream.read_exact(&mut chunk).await.is_err() {
                                return;
                            }
                            data.extend_from_slice(&chunk);
                        }
                        b"DONE" => {
                            state.files.lock().await.insert(remote_path, data);
                            let _ = stream.write_all(b"OKAY\0\0\0\0").await;
                            let _ = stream.flush().await;
                            break;
                        }
                        _ => return,
                    }
                }
            }
            b"RECV" => {
                let path = String::from_utf8_lossy(&arg).into_owned();
                let payload = state
                    .files
                    .lock()
                    .await
                    .get(&path)
                    .cloned()
                    .unwrap_or_else(|| b"pulled-data".to_vec());
                let _ = stream.write_all(b"DATA").await;
                let _ = stream.write_all(&(payload.len() as u32).to_le_bytes()).await;
                let _ = stream.write_all(&payload).await;
                let _ = stream.write_all(b"DONE\0\0\0\0").await;
                let _ = stream.flush().await;
            }
            _ => break,
        }
    }
}

fn make_ctx(port: u16, tier: McpPermissionTier, headless: bool) -> Arc<ToolContext> {
    Arc::new(ToolContext {
        adb: Arc::new(AdbClient::new("127.0.0.1", port, None)),
        permission_tier: tier,
        headless,
        confirm_prompt: None,
        cancel: CancellationToken::new(),
    })
}

#[test]
fn registry_exposes_all_21_tools_with_expected_tiers() {
    let schemas = ToolRegistry::list_schemas();
    assert_eq!(schemas.len(), 21);

    let readonly: Vec<&str> = schemas
        .iter()
        .filter(|s| s.required_tier == McpPermissionTier::ReadOnly)
        .map(|s| s.name.as_str())
        .collect();
    let interactive: Vec<&str> = schemas
        .iter()
        .filter(|s| s.required_tier == McpPermissionTier::Interactive)
        .map(|s| s.name.as_str())
        .collect();
    let full: Vec<&str> = schemas
        .iter()
        .filter(|s| s.required_tier == McpPermissionTier::FullControl)
        .map(|s| s.name.as_str())
        .collect();

    assert_eq!(
        readonly,
        vec![
            "list_devices",
            "get_device_details",
            "screenshot",
            "dump_ui_hierarchy",
            "list_packages",
            "list_files",
        ]
    );
    assert_eq!(
        interactive,
        vec![
            "tap",
            "swipe",
            "press_key",
            "input_text",
            "launch_app",
            "rotate_device",
            "set_clipboard",
        ]
    );
    assert_eq!(
        full,
        vec![
            "adb_shell",
            "push_file",
            "pull_file",
            "delete_file",
            "install_apk",
            "uninstall_package",
            "force_stop_app",
            "run_workflow",
        ]
    );

    for schema in &schemas {
        assert_eq!(schema.input_schema["type"], "object");
        assert!(!schema.description.is_empty());
    }
}

#[tokio::test]
async fn permission_gate_headless_fails_closed_and_copilot_confirm_selects_with_cancel() {
    let (port, _state, cancel_srv) = spawn_mock_adb_server().await;

    // 1. Headless ReadOnly fails closed even if confirm_prompt is Some
    let mut ctx_ro = (*make_ctx(port, McpPermissionTier::ReadOnly, true)).clone();
    let always_yes: ConfirmFn = Arc::new(|_, _| {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(true);
        rx
    });
    ctx_ro.confirm_prompt = Some(always_yes);

    let err = ToolRegistry::invoke(&ctx_ro, "tap", json!({"serial": "emulator-5554", "x": 10, "y": 20}))
        .await
        .unwrap_err();
    assert!(matches!(err, McpError::PermissionDenied(ref n, McpPermissionTier::ReadOnly) if n == "tap"));

    let err = ToolRegistry::invoke(
        &ctx_ro,
        "adb_shell",
        json!({"serial": "emulator-5554", "command": "id"}),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, McpError::PermissionDenied(ref n, McpPermissionTier::ReadOnly) if n == "adb_shell"));

    // 2. Headless Interactive allows Interactive, denies FullControl
    let ctx_int = make_ctx(port, McpPermissionTier::Interactive, true);
    let ok_tap = ToolRegistry::invoke(&ctx_int, "tap", json!({"serial": "emulator-5554", "x": 5, "y": 6}))
        .await
        .unwrap();
    assert!(!ok_tap.is_error);
    let err_fc = ToolRegistry::invoke(
        &ctx_int,
        "adb_shell",
        json!({"serial": "emulator-5554", "command": "id"}),
    )
    .await
    .unwrap_err();
    assert!(matches!(err_fc, McpError::PermissionDenied(_, McpPermissionTier::Interactive)));

    // 3. Copilot non-headless without confirm_prompt fails closed
    let ctx_copilot_none = make_ctx(port, McpPermissionTier::ReadOnly, false);
    let err = ToolRegistry::invoke(&ctx_copilot_none, "tap", json!({"serial": "emulator-5554", "x": 1, "y": 2}))
        .await
        .unwrap_err();
    assert!(matches!(err, McpError::PermissionDenied(_, _)));

    // 4. Copilot confirm returns false -> PermissionDenied
    let deny_fn: ConfirmFn = Arc::new(|_, _| {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(false);
        rx
    });
    let mut ctx_deny = (*ctx_copilot_none).clone();
    ctx_deny.confirm_prompt = Some(deny_fn);
    let err = ToolRegistry::invoke(&ctx_deny, "tap", json!({"serial": "emulator-5554", "x": 1, "y": 2}))
        .await
        .unwrap_err();
    assert!(matches!(err, McpError::PermissionDenied(_, _)));

    // 5. Copilot confirm returns true -> allowed
    let allow_fn: ConfirmFn = Arc::new(|_, _| {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(true);
        rx
    });
    let mut ctx_allow = (*ctx_copilot_none).clone();
    ctx_allow.confirm_prompt = Some(allow_fn);
    let res = ToolRegistry::invoke(&ctx_allow, "tap", json!({"serial": "emulator-5554", "x": 1, "y": 2}))
        .await
        .unwrap();
    assert!(res.content_text.contains("Tapped") || res.content_text.contains("ok"));

    // 6. Copilot confirm hangs while cancel token fires -> select! returns Cancelled without deadlock
    let pending_tx_holder = Arc::new(Mutex::new(None::<oneshot::Sender<bool>>));
    let holder_clone = Arc::clone(&pending_tx_holder);
    let hang_fn: ConfirmFn = Arc::new(move |_, _| {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut guard) = holder_clone.try_lock() {
            *guard = Some(tx);
        }
        rx
    });
    let mut ctx_cancel = (*ctx_copilot_none).clone();
    ctx_cancel.confirm_prompt = Some(hang_fn);
    let cancel_token = ctx_cancel.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        cancel_token.cancel();
    });
    let err = ToolRegistry::invoke(&ctx_cancel, "adb_shell", json!({"serial": "emulator-5554", "command": "id"}))
        .await
        .unwrap_err();
    assert!(matches!(err, McpError::Cancelled));

    cancel_srv.cancel();
}

#[tokio::test]
async fn all_21_tools_execute_against_mock_adb_server() {
    let (port, state, cancel_srv) = spawn_mock_adb_server().await;
    let ctx = make_ctx(port, McpPermissionTier::FullControl, true);
    let serial = "emulator-5554";

    let tmp_dir = std::env::temp_dir().join(format!("escrcpy-mcp-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let local_push = tmp_dir.join("push.bin");
    let local_pull = tmp_dir.join("pull.bin");
    let local_apk = tmp_dir.join("app.apk");
    std::fs::write(&local_push, b"hello-push-payload").unwrap();
    std::fs::write(&local_apk, b"fake-apk-bytes").unwrap();

    // ReadOnly
    let devs = ToolRegistry::invoke(&ctx, "list_devices", json!({})).await.unwrap();
    assert!(devs.content_text.contains("emulator-5554"));

    let details = ToolRegistry::invoke(&ctx, "get_device_details", json!({"serial": serial}))
        .await
        .unwrap();
    assert!(details.content_text.contains("Pixel 6"));

    let shot = ToolRegistry::invoke(&ctx, "screenshot", json!({"serial": serial}))
        .await
        .unwrap();
    assert_eq!(shot.image_base64_png.as_deref(), Some(BASE64_STANDARD.encode(SAMPLE_PNG).as_str()));

    let xml = ToolRegistry::invoke(&ctx, "dump_ui_hierarchy", json!({"serial": serial}))
        .await
        .unwrap();
    assert!(xml.content_text.contains("Settings"));

    let pkgs = ToolRegistry::invoke(&ctx, "list_packages", json!({"serial": serial, "include_system": true}))
        .await
        .unwrap();
    assert!(pkgs.content_text.contains("com.example.demo"));
    assert!(pkgs.content_text.contains("com.android.settings"));

    let files = ToolRegistry::invoke(&ctx, "list_files", json!({"serial": serial, "path": "/sdcard"}))
        .await
        .unwrap();
    assert!(files.content_text.contains("hello.txt"));

    // Interactive
    ToolRegistry::invoke(&ctx, "tap", json!({"serial": serial, "x": 100, "y": 200}))
        .await
        .unwrap();
    ToolRegistry::invoke(&ctx, "swipe", json!({"serial": serial, "x1": 10, "y1": 20, "x2": 30, "y2": 40, "duration_ms": 250}))
        .await
        .unwrap();
    ToolRegistry::invoke(&ctx, "press_key", json!({"serial": serial, "keycode": "HOME"}))
        .await
        .unwrap();
    ToolRegistry::invoke(&ctx, "input_text", json!({"serial": serial, "text": "hello world"}))
        .await
        .unwrap();
    ToolRegistry::invoke(&ctx, "launch_app", json!({"serial": serial, "package": "com.example.demo"}))
        .await
        .unwrap();
    let rot = ToolRegistry::invoke(&ctx, "rotate_device", json!({"serial": serial}))
        .await
        .unwrap();
    assert!(rot.content_text.contains("2"));
    ToolRegistry::invoke(&ctx, "set_clipboard", json!({"serial": serial, "text": "clip-val", "paste": true}))
        .await
        .unwrap();

    // FullControl
    ToolRegistry::invoke(&ctx, "adb_shell", json!({"serial": serial, "command": "uname -a"}))
        .await
        .unwrap();
    ToolRegistry::invoke(
        &ctx,
        "push_file",
        json!({"serial": serial, "local_path": local_push.to_string_lossy(), "remote_path": "/data/local/tmp/push.bin"}),
    )
    .await
    .unwrap();
    ToolRegistry::invoke(
        &ctx,
        "pull_file",
        json!({"serial": serial, "remote_path": "/data/local/tmp/push.bin", "local_path": local_pull.to_string_lossy()}),
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(&local_pull).unwrap(), b"hello-push-payload");

    ToolRegistry::invoke(
        &ctx,
        "delete_file",
        json!({"serial": serial, "remote_path": "/data/local/tmp/push.bin", "recursive": false}),
    )
    .await
    .unwrap();
    ToolRegistry::invoke(
        &ctx,
        "install_apk",
        json!({"serial": serial, "apk_path": local_apk.to_string_lossy()}),
    )
    .await
    .unwrap();
    ToolRegistry::invoke(
        &ctx,
        "uninstall_package",
        json!({"serial": serial, "package": "com.example.demo"}),
    )
    .await
    .unwrap();
    ToolRegistry::invoke(
        &ctx,
        "force_stop_app",
        json!({"serial": serial, "package": "com.example.demo"}),
    )
    .await
    .unwrap();

    let wf = Workflow {
        id: "wf-1".into(),
        name: "Test".into(),
        description: "".into(),
        steps: vec![WorkflowStep::Tap {
            x: "50".into(),
            y: "60".into(),
        }],
        variables: HashMap::new(),
        cron: None,
    };
    let wf_res = ToolRegistry::invoke(
        &ctx,
        "run_workflow",
        json!({"serial": serial, "workflow": wf}),
    )
    .await
    .unwrap();
    assert!(wf_res.content_text.contains("wf-1"));

    let cmds = state.commands.lock().await;
    assert!(cmds.iter().any(|c| c == "input tap 100 200"));
    assert!(cmds.iter().any(|c| c == "input swipe 10 20 30 40 250"));
    assert!(cmds.iter().any(|c| c == "input keyevent 3"));
    assert!(cmds.iter().any(|c| c == "input text 'hello%sworld'"));
    assert!(cmds.iter().any(|c| c == "input tap 50 60"));

    let _ = std::fs::remove_dir_all(&tmp_dir);
    cancel_srv.cancel();
}

#[tokio::test]
async fn mcp_stdio_jsonrpc_roundtrip_and_errors() {
    let (port, _state, cancel_srv) = spawn_mock_adb_server().await;
    let ctx = make_ctx(port, McpPermissionTier::ReadOnly, true);

    let input_lines = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}).to_string(),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "screenshot", "arguments": {"serial": "emulator-5554"}}}).to_string(),
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "adb_shell", "arguments": {"serial": "emulator-5554", "command": "id"}}}).to_string(),
        json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "no_such_tool", "arguments": {}}}).to_string(),
        json!({"jsonrpc": "2.0", "id": 7, "method": "unknown/method"}).to_string(),
        json!({"jsonrpc": "1.0", "id": 8, "method": "ping"}).to_string(),
        "{malformed json".to_string(),
    ]
    .join("\n")
        + "\n";

    let mut output_buf: Vec<u8> = Vec::new();
    McpServer::run_stdio_with_io(ctx, input_lines.as_bytes(), &mut output_buf)
        .await
        .unwrap();

    let out_str = String::from_utf8(output_buf).unwrap();
    let responses: Vec<Value> = out_str
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect();

    // 10 lines with 1 notification -> 9 responses
    assert_eq!(responses.len(), 9);

    // id 1: initialize
    assert_eq!(responses[0]["id"], 1);
    assert_eq!(responses[0]["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

    // id 2: ping
    assert_eq!(responses[1]["id"], 2);
    assert_eq!(responses[1]["result"], json!({}));

    // id 3: tools/list
    assert_eq!(responses[2]["id"], 3);
    assert_eq!(responses[2]["result"]["tools"].as_array().unwrap().len(), 21);

    // id 4: screenshot returns image content item
    assert_eq!(responses[3]["id"], 4);
    assert_eq!(responses[3]["result"]["isError"], false);
    let content = responses[3]["result"]["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["mimeType"], "image/png");
    assert_eq!(content[0]["data"], BASE64_STANDARD.encode(SAMPLE_PNG));

    // id 5: adb_shell denied under ReadOnly
    assert_eq!(responses[4]["id"], 5);
    assert_eq!(responses[4]["error"]["code"], JSONRPC_PERMISSION_DENIED);

    // id 6: unknown tool -> -32602
    assert_eq!(responses[5]["id"], 6);
    assert_eq!(responses[5]["error"]["code"], JSONRPC_INVALID_PARAMS);

    // id 7: unknown method -> -32601
    assert_eq!(responses[6]["id"], 7);
    assert_eq!(responses[6]["error"]["code"], JSONRPC_METHOD_NOT_FOUND);

    // id 8: invalid jsonrpc -> -32600
    assert_eq!(responses[7]["id"], 8);
    assert_eq!(responses[7]["error"]["code"], JSONRPC_INVALID_REQUEST);

    // id null: parse error -> -32700
    assert_eq!(responses[8]["id"], Value::Null);
    assert_eq!(responses[8]["error"]["code"], JSONRPC_PARSE_ERROR);

    cancel_srv.cancel();
}

#[tokio::test]
async fn mcp_http_sse_roundtrip_and_host_origin_guard() {
    let (adb_port, _state, cancel_adb) = spawn_mock_adb_server().await;
    let ctx = make_ctx(adb_port, McpPermissionTier::ReadOnly, true);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = CancellationToken::new();

    let srv_shutdown = shutdown.clone();
    let srv_handle = tokio::spawn(async move {
        McpServer::serve_http_with_listener(ctx, listener, srv_shutdown)
            .await
            .unwrap();
    });

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");

    // 1. Security guard: reject evil Host header with 403 Forbidden (via raw TCP so Host isn't overwritten)
    let mut evil_stream = TcpStream::connect(addr).await.unwrap();
    evil_stream
        .write_all(b"POST /mcp HTTP/1.1\r\nHost: evil.attacker.com:80\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
        .await
        .unwrap();
    let mut evil_resp = String::new();
    evil_stream.read_to_string(&mut evil_resp).await.unwrap();
    assert!(evil_resp.starts_with("HTTP/1.1 403"), "unexpected: {evil_resp}");

    // 2. Security guard: reject evil Origin header with 403 Forbidden
    let bad_origin_resp = client
        .post(format!("{base}/mcp"))
        .header("Origin", "https://evil.example.com")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_origin_resp.status(), reqwest::StatusCode::FORBIDDEN);

    // 3. Direct POST /mcp with valid localhost Origin succeeds
    let direct_resp = client
        .post(format!("{base}/mcp"))
        .header("Origin", "http://localhost:3000")
        .json(&json!({"jsonrpc": "2.0", "id": 10, "method": "ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(direct_resp.status(), reqwest::StatusCode::OK);
    let direct_json: Value = direct_resp.json().await.unwrap();
    assert_eq!(direct_json["id"], 10);
    assert_eq!(direct_json["result"], json!({}));

    // 4. SSE GET /sse -> endpoint event -> POST /message?sessionId=... -> SSE message event
    let sse_resp = client.get(format!("{base}/sse")).send().await.unwrap();
    assert_eq!(sse_resp.status(), reqwest::StatusCode::OK);
    let mut stream = sse_resp.bytes_stream();

    let mut sse_buf = String::new();
    let endpoint_path = loop {
        let chunk = tokio::time::timeout(Duration::from_secs(3), stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        sse_buf.push_str(&String::from_utf8_lossy(&chunk));
        if let Some(pos) = sse_buf.find("\n\n") {
            let event_block = sse_buf[..pos].to_string();
            sse_buf.drain(..pos + 2);
            assert!(event_block.contains("event: endpoint"));
            let data_line = event_block
                .lines()
                .find_map(|l| l.strip_prefix("data:"))
                .unwrap()
                .trim()
                .to_string();
            break data_line;
        }
    };
    assert!(endpoint_path.starts_with("/message?sessionId="));

    let post_resp = client
        .post(format!("{base}{endpoint_path}"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "screenshot",
                "arguments": { "serial": "emulator-5554" }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(post_resp.status(), reqwest::StatusCode::ACCEPTED);

    let msg_json: Value = loop {
        if let Some(pos) = sse_buf.find("\n\n") {
            let event_block = sse_buf[..pos].to_string();
            sse_buf.drain(..pos + 2);
            if let Some(data_line) = event_block.lines().find_map(|l| l.strip_prefix("data:")) {
                break serde_json::from_str(data_line.trim()).unwrap();
            }
        }
        let chunk = tokio::time::timeout(Duration::from_secs(3), stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        sse_buf.push_str(&String::from_utf8_lossy(&chunk));
    };

    assert_eq!(msg_json["id"], 99);
    assert_eq!(msg_json["result"]["content"][0]["type"], "image");

    // Verify shutdown terminates active SSE stream cleanly without stalling serve_http
    shutdown.cancel();
    let eof = tokio::time::timeout(Duration::from_secs(3), stream.next())
        .await
        .expect("SSE stream should terminate on shutdown");
    assert!(eof.is_none());
    drop(stream);
    drop(client);

    tokio::time::timeout(Duration::from_secs(3), srv_handle)
        .await
        .expect("serve_http should shut down cleanly")
        .unwrap();
    cancel_adb.cancel();
}

#[derive(Clone)]
struct MockLlmState {
    turns: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<(HeaderMap, Value)>>>,
    forever_tools: bool,
}

async fn spawn_mock_llm_server(
    kind: CopilotProviderKind,
    forever_tools: bool,
) -> (SocketAddr, MockLlmState, CancellationToken) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = MockLlmState {
        turns: Arc::new(AtomicUsize::new(0)),
        requests: Arc::new(Mutex::new(Vec::new())),
        forever_tools,
    };
    let cancel = CancellationToken::new();

    let path = match kind {
        CopilotProviderKind::OpenAi => "/v1/chat/completions",
        CopilotProviderKind::Anthropic => "/v1/messages",
        CopilotProviderKind::Ollama => "/api/chat",
    };

    let router = Router::new()
        .route(
            path,
            post(
                move |State((st, k)): State<(MockLlmState, CopilotProviderKind)>,
                      headers: HeaderMap,
                      axum::Json(body): axum::Json<Value>| async move {
                    let turn = st.turns.fetch_add(1, Ordering::SeqCst);
                    st.requests.lock().await.push((headers, body));

                    let resp = if turn == 0 || st.forever_tools {
                        match k {
                            CopilotProviderKind::OpenAi => json!({
                                "choices": [{
                                    "message": {
                                        "role": "assistant",
                                        "content": "Checking devices first.",
                                        "tool_calls": [{
                                            "id": "call_1",
                                            "type": "function",
                                            "function": {
                                                "name": "list_devices",
                                                "arguments": "{}"
                                            }
                                        }]
                                    }
                                }]
                            }),
                            CopilotProviderKind::Anthropic => json!({
                                "id": "msg_1",
                                "type": "message",
                                "role": "assistant",
                                "content": [
                                    {"type": "text", "text": "Listing devices."},
                                    {"type": "tool_use", "id": "toolu_1", "name": "list_devices", "input": {}}
                                ]
                            }),
                            CopilotProviderKind::Ollama => json!({
                                "model": "qwen2.5",
                                "message": {
                                    "role": "assistant",
                                    "content": "",
                                    "tool_calls": [{
                                        "function": {
                                            "name": "list_devices",
                                            "arguments": {}
                                        }
                                    }]
                                },
                                "done": true
                            }),
                        }
                    } else {
                        match k {
                            CopilotProviderKind::OpenAi => json!({
                                "choices": [{
                                    "message": {
                                        "role": "assistant",
                                        "content": "Found emulator-5554 online."
                                    }
                                }]
                            }),
                            CopilotProviderKind::Anthropic => json!({
                                "id": "msg_2",
                                "type": "message",
                                "role": "assistant",
                                "content": [
                                    {"type": "text", "text": "Anthropic found emulator-5554 online."}
                                ]
                            }),
                            CopilotProviderKind::Ollama => json!({
                                "model": "qwen2.5",
                                "message": {
                                    "role": "assistant",
                                    "content": "Ollama found emulator-5554 online."
                                },
                                "done": true
                            }),
                        }
                    };
                    axum::Json(resp)
                },
            ),
        )
        .with_state((state.clone(), kind));

    let cancel_bg = cancel.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { cancel_bg.cancelled().await })
            .await;
    });

    (addr, state, cancel)
}

#[tokio::test]
async fn copilot_client_executes_openai_anthropic_ollama_tool_loops() {
    let (adb_port, _adb_state, cancel_adb) = spawn_mock_adb_server().await;
    let copilot = CopilotClient::new();

    for (kind, expected_text) in [
        (CopilotProviderKind::OpenAi, "Found emulator-5554 online."),
        (CopilotProviderKind::Anthropic, "Anthropic found emulator-5554 online."),
        (CopilotProviderKind::Ollama, "Ollama found emulator-5554 online."),
    ] {
        let (llm_addr, llm_state, cancel_llm) = spawn_mock_llm_server(kind, false).await;
        let provider = CopilotProviderConfig {
            id: "test".into(),
            name: "Mock".into(),
            kind,
            base_url: format!("http://{llm_addr}"),
            api_key: "secret-key".into(),
            model: "test-model".into(),
        };

        let ctx = make_ctx(adb_port, McpPermissionTier::ReadOnly, false);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let history = vec![
            CopilotMessage::system("You control Android devices."),
            CopilotMessage::user("Which devices are connected?"),
        ];

        let out_history = copilot
            .run_turn(&provider, history, ctx, tx)
            .await
            .unwrap();

        let mut events = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            events.push(ev);
        }

        assert!(events.iter().any(|e| matches!(e, CopilotStreamEvent::ToolCalling { name, .. } if name == "list_devices")));
        assert!(events.iter().any(|e| matches!(e, CopilotStreamEvent::ToolFinished { name, ok: true, .. } if name == "list_devices")));
        assert!(events.iter().any(|e| matches!(e, CopilotStreamEvent::DeltaText(t) if t == expected_text)));
        assert!(matches!(events.last(), Some(CopilotStreamEvent::Done)));
        assert_eq!(out_history.last().unwrap().content, expected_text);

        let reqs = llm_state.requests.lock().await;
        assert_eq!(reqs.len(), 2);
        if kind == CopilotProviderKind::Anthropic {
            assert_eq!(reqs[0].0.get("x-api-key").unwrap(), "secret-key");
            assert_eq!(reqs[0].0.get("anthropic-version").unwrap(), "2023-06-01");
            assert_eq!(reqs[0].1["system"], "You control Android devices.");
            assert_eq!(reqs[1].1["messages"][2]["content"][0]["type"], "tool_result");
        } else if kind == CopilotProviderKind::OpenAi {
            assert_eq!(reqs[0].0.get("authorization").unwrap(), "Bearer secret-key");
            assert_eq!(reqs[1].1["messages"][3]["role"], "tool");
        }

        cancel_llm.cancel();
    }

    cancel_adb.cancel();
}

#[tokio::test]
async fn copilot_client_enforces_12_turn_cap_and_cancellation() {
    let (adb_port, _adb_state, cancel_adb) = spawn_mock_adb_server().await;
    let (llm_addr, llm_state, cancel_llm) =
        spawn_mock_llm_server(CopilotProviderKind::OpenAi, true).await;

    let provider = CopilotProviderConfig {
        id: "loop".into(),
        name: "Loop".into(),
        kind: CopilotProviderKind::OpenAi,
        base_url: format!("http://{llm_addr}"),
        api_key: String::new(),
        model: "test-model".into(),
    };
    let copilot = CopilotClient::new();

    // 1. 12-turn cap
    let ctx = make_ctx(adb_port, McpPermissionTier::ReadOnly, false);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let err = copilot
        .run_turn(
            &provider,
            vec![CopilotMessage::user("Loop forever")],
            ctx,
            tx,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, McpError::Execution(_)));
    assert_eq!(llm_state.turns.load(Ordering::SeqCst), 12);
    let mut saw_error_event = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, CopilotStreamEvent::Error(_)) {
            saw_error_event = true;
        }
    }
    assert!(saw_error_event);

    // 2. CancellationToken aborts cleanly
    let ctx_cancel = make_ctx(adb_port, McpPermissionTier::ReadOnly, false);
    ctx_cancel.cancel.cancel();
    let (tx2, _rx2) = mpsc::unbounded_channel();
    let err2 = copilot
        .run_turn(
            &provider,
            vec![CopilotMessage::user("Cancelled before start")],
            ctx_cancel,
            tx2,
        )
        .await
        .unwrap_err();
    assert!(matches!(err2, McpError::Cancelled));

    cancel_llm.cancel();
    cancel_adb.cancel();
}
