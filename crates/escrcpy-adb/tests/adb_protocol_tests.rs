use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use escrcpy_adb::apps::{
    parse_battery, parse_ip_address, parse_package_versions, parse_pm_packages, parse_pm_path,
    parse_rotation, parse_wm_density, parse_wm_size,
};
use escrcpy_adb::{
    AdbClient, AdbError, DeviceState, MdnsDeviceCandidate, PairingQrPayload, ShellOutputChunk,
    TransferProgress, merge_mdns_candidates, parse_adb_mdns_services,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Notify, mpsc};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct MockState {
    files: HashMap<String, Vec<u8>>,
    track_updates: Vec<String>,
    use_v1_sync_fallback: bool,
    use_v1_shell_fallback: bool,
    last_forward: Option<String>,
    last_killforward: Option<String>,
    last_pair: Option<String>,
    last_connect: Option<String>,
    last_tcpip: Option<u16>,
    track_notify: Arc<Notify>,
}

async fn read_adb_packet(stream: &mut TcpStream) -> Option<String> {
    let mut len_buf = [0u8; 4];
    if stream.read_exact(&mut len_buf).await.is_err() {
        return None;
    }
    let len_str = std::str::from_utf8(&len_buf).ok()?;
    let len = usize::from_str_radix(len_str, 16).ok()?;
    let mut buf = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut buf).await.ok()?;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

async fn send_okay_payload(stream: &mut TcpStream, payload: &[u8]) {
    let _ = stream.write_all(b"OKAY").await;
    let hdr = format!("{:04x}", payload.len());
    let _ = stream.write_all(hdr.as_bytes()).await;
    let _ = stream.write_all(payload).await;
    let _ = stream.flush().await;
}

async fn send_fail(stream: &mut TcpStream, msg: &str) {
    let _ = stream.write_all(b"FAIL").await;
    let hdr = format!("{:04x}", msg.len());
    let _ = stream.write_all(hdr.as_bytes()).await;
    let _ = stream.write_all(msg.as_bytes()).await;
    let _ = stream.flush().await;
}

async fn spawn_mock_adb(state: Arc<Mutex<MockState>>) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let st = Arc::clone(&state);
            tokio::spawn(async move {
                handle_mock_conn(&mut stream, st).await;
            });
        }
    });
    (port, handle)
}

async fn handle_mock_conn(stream: &mut TcpStream, state: Arc<Mutex<MockState>>) {
    let Some(cmd) = read_adb_packet(stream).await else {
        return;
    };

    if cmd == "host:version" {
        send_okay_payload(stream, b"0029").await;
        return;
    }

    if cmd == "host:devices-l" {
        let body = "emulator-5554 device product:sdk model:Pixel_7 device:emu transport_id:1\n\
                    192.168.1.50:5555 offline product:p model:m device:d transport_id:2\n";
        send_okay_payload(stream, body.as_bytes()).await;
        return;
    }

    if cmd == "host:track-devices-l" {
        let _ = stream.write_all(b"OKAY").await;
        let _ = stream.flush().await;
        let mut idx = 0usize;
        loop {
            let msg_opt = {
                let guard = state.lock().await;
                if idx < guard.track_updates.len() {
                    let s = guard.track_updates[idx].clone();
                    idx += 1;
                    Some(s)
                } else {
                    None
                }
            };
            if let Some(msg) = msg_opt {
                let hdr = format!("{:04x}", msg.len());
                if stream.write_all(hdr.as_bytes()).await.is_err() {
                    break;
                }
                if stream.write_all(msg.as_bytes()).await.is_err() {
                    break;
                }
                let _ = stream.flush().await;
            } else {
                // Wait for notification or client close
                let notify = {
                    let guard = state.lock().await;
                    Arc::clone(&guard.track_notify)
                };
                tokio::select! {
                    _ = notify.notified() => {}
                    _ = tokio::time::sleep(Duration::from_millis(50)) => {
                        // check if client closed
                        let mut peek_buf = [0u8; 1];
                        if let Ok(0) = stream.try_read(&mut peek_buf) {
                            break;
                        }
                    }
                }
            }
        }
        return;
    }

    if let Some(rest) = cmd.strip_prefix("host:connect:") {
        state.lock().await.last_connect = Some(rest.to_string());
        if rest.contains("refused") {
            send_okay_payload(stream, format!("failed to connect to '{rest}'").as_bytes()).await;
        } else {
            send_okay_payload(stream, format!("connected to {rest}").as_bytes()).await;
        }
        return;
    }

    if let Some(rest) = cmd.strip_prefix("host:disconnect:") {
        send_okay_payload(stream, format!("disconnected {rest}").as_bytes()).await;
        return;
    }

    if let Some(rest) = cmd.strip_prefix("host:pair:") {
        state.lock().await.last_pair = Some(rest.to_string());
        send_okay_payload(stream, format!("Successfully paired to {rest}").as_bytes()).await;
        return;
    }

    if let Some(rest) = cmd.strip_prefix("host-serial:") {
        if let Some((_, fwd)) = rest.split_once(":forward:") {
            state.lock().await.last_forward = Some(fwd.to_string());
            let _ = stream.write_all(b"OKAYOKAY00041234").await;
            let _ = stream.flush().await;
            return;
        }
        if let Some((_, kfwd)) = rest.split_once(":killforward:") {
            state.lock().await.last_killforward = Some(kfwd.to_string());
            let _ = stream.write_all(b"OKAYOKAY").await;
            let _ = stream.flush().await;
            return;
        }
    }

    if let Some(serial) = cmd.strip_prefix("host:transport:") {
        if serial == "missing-device" {
            send_fail(stream, "device 'missing-device' not found").await;
            return;
        }
        let _ = stream.write_all(b"OKAY").await;
        let _ = stream.flush().await;

        let Some(svc) = read_adb_packet(stream).await else {
            return;
        };

        if let Some(port_s) = svc.strip_prefix("tcpip:") {
            let p: u16 = port_s.parse().unwrap_or(0);
            state.lock().await.last_tcpip = Some(p);
            let _ = stream.write_all(b"OKAYrestarting in TCP mode").await;
            let _ = stream.flush().await;
            return;
        }

        if svc == "exec:screencap -p" {
            let _ = stream.write_all(b"OKAY").await;
            let fake_png = b"\x89PNG\r\n\x1a\nFAKEPNG\nDATA";
            let _ = stream.write_all(fake_png).await;
            let _ = stream.flush().await;
            return;
        }

        if let Some(shell_cmd) = svc.strip_prefix("shell,v2,TERM=xterm-256color:") {
            if state.lock().await.use_v1_shell_fallback {
                send_fail(stream, "unknown service shell,v2").await;
                return;
            }
            let _ = stream.write_all(b"OKAY").await;
            let _ = stream.flush().await;

            if !shell_cmd.is_empty() {
                let out = format!("v2:{shell_cmd}");
                let mut pkt = vec![1u8];
                pkt.extend_from_slice(&(out.len() as u32).to_le_bytes());
                pkt.extend_from_slice(out.as_bytes());
                let _ = stream.write_all(&pkt).await;
            }

            // Loop reading v2 stdin/resize/close_stdin frames like real adbd
            loop {
                let mut hdr = [0u8; 5];
                if stream.read_exact(&mut hdr).await.is_err() {
                    break;
                }
                let id = hdr[0];
                let len = u32::from_le_bytes(hdr[1..5].try_into().unwrap()) as usize;
                let mut payload = vec![0u8; len];
                if len > 0 && stream.read_exact(&mut payload).await.is_err() {
                    break;
                }
                match id {
                    0 => {
                        let mut out_pkt = vec![1u8];
                        out_pkt.extend_from_slice(&(payload.len() as u32).to_le_bytes());
                        out_pkt.extend_from_slice(&payload);
                        let _ = stream.write_all(&out_pkt).await;

                        let err = b"err-line\n";
                        let mut err_pkt = vec![2u8];
                        err_pkt.extend_from_slice(&(err.len() as u32).to_le_bytes());
                        err_pkt.extend_from_slice(err);
                        let _ = stream.write_all(&err_pkt).await;
                        let _ = stream.flush().await;
                    }
                    4 => {
                        let exit_pkt = [3u8, 1, 0, 0, 0, 42];
                        let _ = stream.write_all(&exit_pkt).await;
                        let _ = stream.flush().await;
                        break;
                    }
                    _ => {} // ignore resize (5) etc.
                }
            }
            return;
        }

        if let Some(shell_cmd) = svc.strip_prefix("shell:") {
            let _ = stream.write_all(b"OKAY").await;
            if !shell_cmd.is_empty() {
                let _ = stream
                    .write_all(format!("raw:{shell_cmd}").as_bytes())
                    .await;
            } else {
                let mut buf = [0u8; 64];
                if let Ok(n) = stream.read(&mut buf).await
                    && n > 0
                {
                    let _ = stream.write_all(&buf[..n]).await;
                }
            }
            let _ = stream.flush().await;
            return;
        }

        if svc == "sync:" {
            let _ = stream.write_all(b"OKAY").await;
            let _ = stream.flush().await;
            handle_mock_sync(stream, state).await;
        }
    }
}

async fn handle_mock_sync(stream: &mut TcpStream, state: Arc<Mutex<MockState>>) {
    loop {
        let mut id = [0u8; 4];
        if stream.read_exact(&mut id).await.is_err() {
            return;
        }
        let mut len_buf = [0u8; 4];
        if stream.read_exact(&mut len_buf).await.is_err() {
            return;
        }
        let arg_len = u32::from_le_bytes(len_buf) as usize;
        let mut arg = vec![0u8; arg_len];
        if arg_len > 0 && stream.read_exact(&mut arg).await.is_err() {
            return;
        }
        let arg_str = String::from_utf8_lossy(&arg).into_owned();

        match &id {
            b"QUIT" => return,
            b"STA2" => {
                if state.lock().await.use_v1_sync_fallback {
                    let msg = b"STA2 unsupported";
                    let _ = stream.write_all(b"FAIL").await;
                    let _ = stream.write_all(&(msg.len() as u32).to_le_bytes()).await;
                    let _ = stream.write_all(msg).await;
                    let _ = stream.flush().await;
                    continue;
                }
                let guard = state.lock().await;
                let mut body = [0u8; 68];
                if let Some(data) = guard.files.get(&arg_str) {
                    body[20..24].copy_from_slice(&(0o100644u32).to_le_bytes());
                    body[36..44].copy_from_slice(&(data.len() as u64).to_le_bytes());
                    body[52..60].copy_from_slice(&(1_700_000_000i64).to_le_bytes());
                } else {
                    body[0..4].copy_from_slice(&2u32.to_le_bytes()); // ENOENT
                }
                let _ = stream.write_all(b"STA2").await;
                let _ = stream.write_all(&body).await;
                let _ = stream.flush().await;
            }
            b"STAT" => {
                let guard = state.lock().await;
                let _ = stream.write_all(b"STAT").await;
                if let Some(data) = guard.files.get(&arg_str) {
                    let _ = stream.write_all(&(0o100644u32).to_le_bytes()).await;
                    let _ = stream.write_all(&(data.len() as u32).to_le_bytes()).await;
                    let _ = stream.write_all(&1_700_000_000u32.to_le_bytes()).await;
                } else {
                    let _ = stream.write_all(&[0u8; 12]).await;
                }
                let _ = stream.flush().await;
            }
            b"LIS2" => {
                if state.lock().await.use_v1_sync_fallback {
                    let msg = b"LIS2 unsupported";
                    let _ = stream.write_all(b"FAIL").await;
                    let _ = stream.write_all(&(msg.len() as u32).to_le_bytes()).await;
                    let _ = stream.write_all(msg).await;
                    let _ = stream.flush().await;
                    continue;
                }
                let guard = state.lock().await;
                let prefix = format!("{}/", arg_str.trim_end_matches('/'));
                for (path, data) in &guard.files {
                    if let Some(name) = path.strip_prefix(&prefix)
                        && !name.contains('/')
                    {
                        let mut body = [0u8; 68];
                        body[20..24].copy_from_slice(&(0o100644u32).to_le_bytes());
                        body[36..44].copy_from_slice(&(data.len() as u64).to_le_bytes());
                        body[52..60].copy_from_slice(&(1_700_000_000i64).to_le_bytes());
                        let _ = stream.write_all(b"DNT2").await;
                        let _ = stream.write_all(&body).await;
                        let _ = stream.write_all(&(name.len() as u32).to_le_bytes()).await;
                        let _ = stream.write_all(name.as_bytes()).await;
                    }
                }
                let _ = stream.write_all(b"DONE").await;
                let _ = stream.write_all(&[0u8; 72]).await;
                let _ = stream.flush().await;
            }
            b"LIST" => {
                let guard = state.lock().await;
                let prefix = format!("{}/", arg_str.trim_end_matches('/'));
                for (path, data) in &guard.files {
                    if let Some(name) = path.strip_prefix(&prefix)
                        && !name.contains('/')
                    {
                        let _ = stream.write_all(b"DENT").await;
                        let _ = stream.write_all(&(0o100644u32).to_le_bytes()).await;
                        let _ = stream.write_all(&(data.len() as u32).to_le_bytes()).await;
                        let _ = stream.write_all(&1_700_000_000u32.to_le_bytes()).await;
                        let _ = stream.write_all(&(name.len() as u32).to_le_bytes()).await;
                        let _ = stream.write_all(name.as_bytes()).await;
                    }
                }
                let _ = stream.write_all(b"DONE").await;
                let _ = stream.write_all(&[0u8; 16]).await;
                let _ = stream.flush().await;
            }
            b"SEND" => {
                let remote_path = arg_str
                    .rsplit_once(',')
                    .map(|(p, _)| p.to_string())
                    .unwrap_or(arg_str);
                let mut content = Vec::new();
                loop {
                    let mut chunk_id = [0u8; 4];
                    if stream.read_exact(&mut chunk_id).await.is_err() {
                        return;
                    }
                    let mut clen_buf = [0u8; 4];
                    if stream.read_exact(&mut clen_buf).await.is_err() {
                        return;
                    }
                    let clen = u32::from_le_bytes(clen_buf) as usize;
                    match &chunk_id {
                        b"DATA" => {
                            let mut data = vec![0u8; clen];
                            if clen > 0 && stream.read_exact(&mut data).await.is_err() {
                                return;
                            }
                            content.extend_from_slice(&data);
                        }
                        b"DONE" => {
                            state.lock().await.files.insert(remote_path, content);
                            let _ = stream.write_all(b"OKAY\0\0\0\0").await;
                            let _ = stream.flush().await;
                            break;
                        }
                        _ => return,
                    }
                }
            }
            b"RECV" => {
                let data_opt = state.lock().await.files.get(&arg_str).cloned();
                match data_opt {
                    Some(data) => {
                        for chunk in data.chunks(64 * 1024) {
                            let _ = stream.write_all(b"DATA").await;
                            let _ = stream.write_all(&(chunk.len() as u32).to_le_bytes()).await;
                            let _ = stream.write_all(chunk).await;
                        }
                        let _ = stream.write_all(b"DONE\0\0\0\0").await;
                        let _ = stream.flush().await;
                    }
                    None => {
                        let msg = b"No such file";
                        let _ = stream.write_all(b"FAIL").await;
                        let _ = stream.write_all(&(msg.len() as u32).to_le_bytes()).await;
                        let _ = stream.write_all(msg).await;
                        let _ = stream.flush().await;
                    }
                }
            }
            _ => return,
        }
    }
}

fn unique_temp_file(name: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("escrcpy-adb-test-{name}-{}-{nanos}", std::process::id()))
}

#[tokio::test]
async fn mock_host_commands_devices_and_track_devices() {
    let state = Arc::new(Mutex::new(MockState {
        track_updates: vec![
            "emulator-5554 device product:sdk model:Pixel_7 device:emu transport_id:1\n"
                .to_string(),
        ],
        ..Default::default()
    }));
    let (port, handle) = spawn_mock_adb(Arc::clone(&state)).await;
    let client = AdbClient::new("127.0.0.1", port, None);

    // Smart reuse: reachable mock server passes with adb_bin = None
    client.ensure_server().await.unwrap();
    assert_eq!(client.host_version().await.unwrap(), 0x29);

    let devs = client.devices().await.unwrap();
    assert_eq!(devs.len(), 2);
    assert_eq!(devs[0].serial, "emulator-5554");
    assert_eq!(devs[0].state, DeviceState::Device);
    assert!(!devs[0].is_wifi);
    assert_eq!(devs[0].model.as_deref(), Some("Pixel_7"));
    assert_eq!(devs[1].serial, "192.168.1.50:5555");
    assert_eq!(devs[1].state, DeviceState::Offline);
    assert!(devs[1].is_wifi);

    // track_devices receives initial snapshot and subsequent updates
    let mut rx = client.track_devices().await.unwrap();
    let initial = rx.recv().await.unwrap();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].serial, "emulator-5554");

    {
        let mut guard = state.lock().await;
        guard.track_updates.push(
            "emulator-5554 device product:sdk model:Pixel_7 device:emu transport_id:1\n\
             192.168.1.99:5555 device product:a model:b device:c transport_id:2\n"
                .to_string(),
        );
        guard.track_notify.notify_waiters();
    }

    let updated = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.len(), 2);
    assert_eq!(updated[1].serial, "192.168.1.99:5555");
    assert!(updated[1].is_wifi);

    // Missing device error classification
    let err = client.shell_exec("missing-device", "id").await.unwrap_err();
    assert!(matches!(err, AdbError::DeviceNotFound(_)));

    handle.abort();
}

#[tokio::test]
async fn mock_sync_send_recv_64k_chunked_list_stat_and_fallback() {
    let state = Arc::new(Mutex::new(MockState::default()));
    let (port, handle) = spawn_mock_adb(Arc::clone(&state)).await;
    let client = AdbClient::new("127.0.0.1", port, None);

    // Build 150 KiB deterministic payload (>2x 64 KiB chunks)
    let src_path = unique_temp_file("push_src");
    let dst_path = unique_temp_file("pull_dst");
    let payload: Vec<u8> = (0..(150 * 1024 + 37)).map(|i| (i % 251) as u8).collect();
    std::fs::write(&src_path, &payload).unwrap();

    let (prog_tx, mut prog_rx) = mpsc::channel::<TransferProgress>(16);
    let sent = client
        .sync_push(
            "emu-1",
            &src_path,
            "/data/local/tmp/blob.bin",
            0o100644,
            Some(prog_tx),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(sent, payload.len() as u64);

    let mut progress_events = Vec::new();
    while let Ok(p) = prog_rx.try_recv() {
        progress_events.push(p);
    }
    assert!(progress_events.len() >= 3);
    assert_eq!(progress_events.last().unwrap().transferred_bytes, payload.len() as u64);

    // STA2 + LIS2
    let st = client
        .sync_stat("emu-1", "/data/local/tmp/blob.bin")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(st.size, payload.len() as u64);
    assert!(!st.is_dir);

    assert!(
        client
            .sync_stat("emu-1", "/data/local/tmp/nonexistent")
            .await
            .unwrap()
            .is_none()
    );

    let listed = client.sync_list("emu-1", "/data/local/tmp").await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "blob.bin");
    assert_eq!(listed[0].size, payload.len() as u64);

    // RECV byte-exact check
    let pulled = client
        .sync_pull(
            "emu-1",
            "/data/local/tmp/blob.bin",
            &dst_path,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(pulled, payload.len() as u64);
    assert_eq!(std::fs::read(&dst_path).unwrap(), payload);

    // V1 STAT / LIST fallback
    state.lock().await.use_v1_sync_fallback = true;
    let st_v1 = client
        .sync_stat("emu-1", "/data/local/tmp/blob.bin")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(st_v1.size, payload.len() as u64);
    let list_v1 = client.sync_list("emu-1", "/data/local/tmp").await.unwrap();
    assert_eq!(list_v1.len(), 1);
    assert_eq!(list_v1[0].name, "blob.bin");

    // Pre-cancelled transfer returns Cancelled
    let cancel = CancellationToken::new();
    cancel.cancel();
    let cancel_err = client
        .sync_push(
            "emu-1",
            &src_path,
            "/data/local/tmp/cancel.bin",
            0o100644,
            None,
            cancel,
        )
        .await
        .unwrap_err();
    assert!(matches!(cancel_err, AdbError::Cancelled));

    let _ = std::fs::remove_file(&src_path);
    let _ = std::fs::remove_file(&dst_path);
    handle.abort();
}

#[tokio::test]
async fn mock_shell_v2_fallback_screencap_and_wireless_forward() {
    let state = Arc::new(Mutex::new(MockState::default()));
    let (port, handle) = spawn_mock_adb(Arc::clone(&state)).await;
    let client = AdbClient::new("127.0.0.1", port, None);

    // shell_exec
    let out = client.shell_exec("emu-1", "uname -a").await.unwrap();
    assert_eq!(out, "raw:uname -a");

    // screencap_png preserves \r\n bytes
    let png = client.screencap_png("emu-1").await.unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    // shell_interactive v2
    let mut sess = client.shell_interactive("emu-1", Some("sh")).await.unwrap();
    assert!(sess.is_v2);
    let first = sess.read_chunk().await.unwrap().unwrap();
    assert_eq!(first, ShellOutputChunk::Stdout(b"v2:sh".to_vec()));
    sess.write_bytes(b"echo ok\n").await.unwrap();
    sess.resize(120, 40).await.unwrap();
    let echoed = sess.read_chunk().await.unwrap().unwrap();
    assert_eq!(echoed, ShellOutputChunk::Stdout(b"echo ok\n".to_vec()));
    let stderr_c = sess.read_chunk().await.unwrap().unwrap();
    assert_eq!(stderr_c, ShellOutputChunk::Stderr(b"err-line\n".to_vec()));
    sess.close_stdin().await.unwrap();
    let exit_c = sess.read_chunk().await.unwrap().unwrap();
    assert_eq!(exit_c, ShellOutputChunk::Exit(42));
    assert!(sess.read_chunk().await.unwrap().is_none());

    // shell_interactive fallback to v1 when v2 returns FAIL
    state.lock().await.use_v1_shell_fallback = true;
    let mut sess_v1 = client.shell_interactive("emu-1", None).await.unwrap();
    assert!(!sess_v1.is_v2);
    sess_v1.write_bytes(b"ping").await.unwrap();
    let v1_chunk = sess_v1.read_chunk().await.unwrap().unwrap();
    assert_eq!(v1_chunk, ShellOutputChunk::Stdout(b"ping".to_vec()));

    // wireless + forward
    assert!(client.connect("192.168.1.20:5555").await.unwrap().contains("connected"));
    assert!(client.connect("192.168.1.20:refused").await.is_err());
    assert!(client.pair("192.168.1.20:37123", "123456").await.unwrap().contains("paired"));
    client.tcpip("emu-1", 5555).await.unwrap();
    client
        .forward("emu-1", "tcp:27183", "localabstract:scrcpy_00000001")
        .await
        .unwrap();
    client.remove_forward("emu-1", "tcp:27183").await.unwrap();

    let guard = state.lock().await;
    assert_eq!(
        guard.last_forward.as_deref(),
        Some("tcp:27183;localabstract:scrcpy_00000001")
    );
    assert_eq!(guard.last_killforward.as_deref(), Some("tcp:27183"));
    assert_eq!(guard.last_pair.as_deref(), Some("123456:192.168.1.20:37123"));
    assert_eq!(guard.last_tcpip, Some(5555));

    handle.abort();
}

#[tokio::test]
async fn smart_reuse_unreachable_without_adb_bin_returns_server_unavailable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let unused_port = listener.local_addr().unwrap().port();
    drop(listener);

    let client = AdbClient::new("127.0.0.1", unused_port, None);
    let err = client.ensure_server().await.unwrap_err();
    assert!(matches!(err, AdbError::ServerUnavailable(_)));
}

#[test]
fn pairing_qr_payload_and_mdns_parsers() {
    let qr: PairingQrPayload = AdbClient::generate_pairing_qr(8);
    assert!(qr.payload_text.starts_with("WIFI:T:ADB;S:ADBQR-escrcpy-"));
    assert!(qr.payload_text.ends_with(";;"));
    assert_eq!(qr.password.len(), 8);
    assert!(qr.width >= 21);
    assert_eq!(qr.modules.len(), (qr.width * qr.width) as usize);
    assert!(qr.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(qr.to_svg().contains("<svg"));

    let mdns_text = "\
List of discovered mdns services
adb-123456-abc\t_adb-tls-connect._tcp\t192.168.1.42:41235
pair-999\t_adb-tls-pairing._tcp.\t192.168.1.42:37891
";
    let cli_cands = parse_adb_mdns_services(mdns_text);
    assert_eq!(cli_cands.len(), 2);
    assert_eq!(cli_cands[0].service_type, "_adb-tls-connect._tcp.local.");
    assert_eq!(cli_cands[0].port, 41235);
    assert_eq!(cli_cands[1].service_type, "_adb-tls-pairing._tcp.local.");

    let native = vec![MdnsDeviceCandidate {
        name: "adb-123456-abc".into(),
        address: "192.168.1.42".parse::<IpAddr>().unwrap(),
        port: 41235,
        service_type: "_adb-tls-connect._tcp.local.".into(),
        source: "mdns-sd".into(),
        reachable: false,
    }];
    let merged = merge_mdns_candidates(native, cli_cands);
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].source, "mdns-sd+adb-mdns");
}

#[test]
fn device_property_and_package_parsers() {
    assert_eq!(parse_wm_size("Physical size: 720x1280\n"), (720, 1280));
    assert_eq!(
        parse_wm_size("Physical size: 1080x2400\nOverride size: 720x1600\n"),
        (720, 1600)
    );
    assert_eq!(parse_wm_density("Physical density: 320\n"), Some(320));
    assert_eq!(
        parse_rotation("mCurrentRotation=ROTATION_90\n"),
        1
    );
    assert_eq!(parse_rotation("Orientation: 2\n"), 2);

    let (lvl, chg) = parse_battery("  USB powered: true\n  level: 84\n  scale: 100\n");
    assert_eq!(lvl, Some(84));
    assert!(chg);

    let ip = parse_ip_address(
        "1: lo    inet 127.0.0.1/8 scope host lo\n\
         2: eth0  inet 192.168.32.3/20 brd 192.168.47.255 scope global eth0\n\
         3: wlan0 inet 192.168.1.15/24 brd 192.168.1.255 scope global wlan0\n",
    );
    assert_eq!(ip.as_deref(), Some("192.168.1.15"));

    let pkgs = parse_pm_packages("package:/data/app/base.apk=com.example.app\n");
    assert_eq!(
        pkgs,
        vec![("com.example.app".into(), Some("/data/app/base.apk".into()))]
    );
    let vers = parse_package_versions("  Package [com.example.app] (abc):\n    versionName=2.4.1\n");
    assert_eq!(vers.get("com.example.app").map(String::as_str), Some("2.4.1"));
    assert_eq!(
        parse_pm_path("package:/data/app/split.apk\npackage:/data/app/base.apk\n").as_deref(),
        Some("/data/app/base.apk")
    );
}

#[tokio::test]
#[ignore = "Requires live ADB server on 127.0.0.1:5037 and redroid emulator on 127.0.0.1:55555"]
async fn live_redroid_end_to_end_integration() {
    let serial = "127.0.0.1:55555";
    let adb_bin = ["/usr/bin/adb", "/opt/android-sdk/platform-tools/adb"]
        .iter()
        .map(std::path::PathBuf::from)
        .find(|p| p.is_file());
    let client = AdbClient::new("127.0.0.1", 5037, adb_bin);

    // 1. Smart ADB server reuse (must not kill existing server)
    client.ensure_server().await.unwrap();
    let ver = client.host_version().await.unwrap();
    assert!(ver >= 0x20, "unexpected ADB server version {ver}");

    let _ = client.connect(serial).await;
    let devices = client.devices().await.unwrap();
    assert!(
        devices
            .iter()
            .any(|d| d.serial == serial && d.state == DeviceState::Device),
        "expected {serial} online in {devices:?}"
    );

    // 2. Zero-polling track-devices-l initial snapshot
    let mut rx = client.track_devices().await.unwrap();
    let snap = tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(snap.iter().any(|d| d.serial == serial));

    // 3. sync: push / stat / list / pull byte-exact round-trip + cleanup
    let src = unique_temp_file("live_src");
    let dst = unique_temp_file("live_dst");
    let payload: Vec<u8> = (0..(160 * 1024 + 19)).map(|i| ((i * 7) % 256) as u8).collect();
    std::fs::write(&src, &payload).unwrap();

    let remote_dir = format!("/data/local/tmp/escrcpy_live_test_{}", std::process::id());
    let remote_file = format!("{remote_dir}/payload.bin");
    let remote_renamed = format!("{remote_dir}/payload_renamed.bin");

    client.sync_mkdir(serial, &remote_dir).await.unwrap();
    let pushed = client
        .sync_push(
            serial,
            &src,
            &remote_file,
            0o100644,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(pushed, payload.len() as u64);

    let stat = client.sync_stat(serial, &remote_file).await.unwrap().unwrap();
    assert_eq!(stat.size, payload.len() as u64);

    let entries = client.sync_list(serial, &remote_dir).await.unwrap();
    assert!(entries.iter().any(|e| e.name == "payload.bin"));

    client.sync_rename(serial, &remote_file, &remote_renamed).await.unwrap();
    let pulled = client
        .sync_pull(
            serial,
            &remote_renamed,
            &dst,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(pulled, payload.len() as u64);
    assert_eq!(std::fs::read(&dst).unwrap(), payload);

    client.sync_remove(serial, &remote_dir, true).await.unwrap();
    assert!(client.sync_stat(serial, &remote_dir).await.unwrap().is_none());
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);

    // 4. shell + shell_interactive (v2) + details + packages + screencap_png
    let uname = client.shell_exec(serial, "getprop ro.build.version.release").await.unwrap();
    assert_eq!(uname.trim(), "11");

    let mut sess = client
        .shell_interactive(serial, Some("echo live_v2_ok; exit 0"))
        .await
        .unwrap();
    let mut collected = Vec::new();
    while let Some(chunk) = sess.read_chunk().await.unwrap() {
        match chunk {
            ShellOutputChunk::Stdout(b) => collected.extend_from_slice(&b),
            ShellOutputChunk::Exit(code) => {
                assert_eq!(code, 0);
                break;
            }
            ShellOutputChunk::Stderr(_) => {}
        }
    }
    assert!(String::from_utf8_lossy(&collected).contains("live_v2_ok"));

    let details = client.device_details(serial).await.unwrap();
    assert_eq!(details.android_version, "11");
    assert_eq!(details.sdk_version, 30);
    assert_eq!(details.screen_width, 720);
    assert_eq!(details.screen_height, 1280);
    assert!(details.ip_address.is_some());

    let geom = client.display_geometry(serial).await.unwrap();
    assert_eq!((geom.width, geom.height), (720, 1280));

    let pkgs = client.list_packages(serial, true).await.unwrap();
    assert!(!pkgs.is_empty());

    let png = client.screencap_png(serial).await.unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(png.len() > 1000);
}
