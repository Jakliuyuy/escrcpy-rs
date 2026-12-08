use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use escrcpy_adb::{AdbClient, ShellOutputChunk, ShellSession};
use rand::Rng;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::protocol::{ControlMessage, DeviceMessage};
use crate::{Result, ScrcpyError};

pub const REMOTE_SCRCPY_SERVER_PATH: &str = "/data/local/tmp/scrcpy-server.jar";
pub const SCRCPY_SERVER_VERSION: &str = "5.0.1";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(4);
const HANDSHAKE_BACKOFF: Duration = Duration::from_millis(50);

/// Cloneable handle to an active `scrcpy-server` control-only TCP session.
#[derive(Debug, Clone)]
pub struct ControlChannelHandle {
    serial: String,
    device_name: String,
    tx: mpsc::Sender<ControlMessage>,
    device_tx: broadcast::Sender<DeviceMessage>,
    shutdown_tx: watch::Sender<bool>,
    closed: Arc<AtomicBool>,
}

impl ControlChannelHandle {
    /// Returns the target device serial.
    pub fn serial(&self) -> &str {
        &self.serial
    }

    /// Returns the 64-byte UTF-8 device name reported during the `scrcpy-server` handshake.
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// Returns `true` if the channel has been closed or its TCP writer exited.
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.tx.is_closed()
    }

    /// Enqueues a [`ControlMessage`] for immediate transmission to `scrcpy-server`.
    pub async fn send(&self, msg: ControlMessage) -> Result<()> {
        if self.is_closed() {
            return Err(ScrcpyError::Protocol("control channel is closed".into()));
        }
        self.tx
            .send(msg)
            .await
            .map_err(|_| ScrcpyError::Protocol("control channel writer closed".into()))
    }

    /// Subscribes to incoming [`DeviceMessage`] events from `scrcpy-server`.
    pub fn subscribe(&self) -> broadcast::Receiver<DeviceMessage> {
        self.device_tx.subscribe()
    }

    /// Gracefully shuts down the control channel and underlying server shell session.
    pub async fn close(&self) -> Result<()> {
        self.closed.store(true, Ordering::Release);
        let _ = self.shutdown_tx.send(true);
        Ok(())
    }
}

/// Establishes and manages control-only `scrcpy-server` v5.0.1 connections.
pub struct ControlChannel;

impl ControlChannel {
    /// Pushes `scrcpy-server` (if missing or size-mismatched), forwards a local TCP port to
    /// `localabstract:scrcpy_<scid>`, launches `scrcpy-server` v5.0.1 in control-only mode
    /// (`video=false audio=false control=true`), performs the dummy-byte + 64-byte device-name
    /// handshake with 50ms retry up to 4s, and returns a [`ControlChannelHandle`].
    pub async fn connect_control_only(
        adb: &AdbClient,
        serial: &str,
        server_jar: &Path,
        display_id: u32,
    ) -> Result<ControlChannelHandle> {
        if !server_jar.is_file() {
            return Err(ScrcpyError::Handshake(format!(
                "scrcpy-server binary not found at {}",
                server_jar.display()
            )));
        }

        // 1. Push scrcpy-server.jar if missing or size differs
        ensure_server_pushed(adb, serial, server_jar).await?;

        // 2. Pick random 31-bit non-negative scid & allocate ephemeral local port
        let scid: u32 = rand::rng().random_range(0..=0x7FFF_FFFF);
        let scid_hex = format!("{scid:08x}");
        let local_port = allocate_local_port()?;
        let local_spec = format!("tcp:{local_port}");
        let remote_spec = format!("localabstract:scrcpy_{scid_hex}");

        // 3. Setup ADB port forward with RAII cleanup guard
        adb.forward(serial, &local_spec, &remote_spec).await?;
        let mut forward_guard = ForwardGuard::new(adb.clone(), serial.to_string(), local_spec);

        // 4. Launch app_process com.genymobile.scrcpy.Server 5.0.1
        let server_cmd = build_control_server_cmd(&scid_hex, display_id);
        let mut shell_session = adb.shell_interactive(serial, Some(&server_cmd)).await?;

        // 5. Connect TCP + dummy byte + 64-byte device name concurrently with app_process crash monitor
        let addr: SocketAddr = ([127, 0, 0, 1], local_port).into();
        let handshake_res = connect_and_handshake_with_shell(addr, Some(&mut shell_session)).await;

        // Forward is no longer needed once the single TCP connection is established (or on error)
        forward_guard.cleanup().await;

        let (stream, device_name) = handshake_res?;
        info!(serial = %serial, device_name = %device_name, scid = %scid_hex, "scrcpy-server control-only channel connected");

        Ok(spawn_channel_tasks(
            serial.to_string(),
            device_name,
            stream,
            Some(shell_session),
        ))
    }

    /// Connects directly to an already-listening `scrcpy-server` TCP endpoint (used for
    /// mock server tests and direct TCP control endpoints), retrying `ConnectionRefused`,
    /// `UnexpectedEof`, and `ConnectionReset` with 50ms backoff up to 4s.
    pub async fn connect_tcp_handshake(
        serial: impl Into<String>,
        addr: SocketAddr,
    ) -> Result<ControlChannelHandle> {
        let (stream, device_name) = connect_and_handshake_with_shell(addr, None).await?;
        Ok(spawn_channel_tasks(
            serial.into(),
            device_name,
            stream,
            None,
        ))
    }
}

/// Builds the exact `app_process` command line for `scrcpy-server` v5.0.1 control-only mode.
pub fn build_control_server_cmd(scid_hex: &str, display_id: u32) -> String {
    format!(
        "CLASSPATH={REMOTE_SCRCPY_SERVER_PATH} app_process / com.genymobile.scrcpy.Server {SCRCPY_SERVER_VERSION} \
         scid={scid_hex} log_level=info video=false audio=false control=true \
         tunnel_forward=true send_dummy_byte=true send_device_meta=true \
         cleanup=true power_on=false display_id={display_id}"
    )
}

async fn ensure_server_pushed(adb: &AdbClient, serial: &str, server_jar: &Path) -> Result<()> {
    let local_len = tokio::fs::metadata(server_jar).await?.len();
    let needs_push = match adb.sync_stat(serial, REMOTE_SCRCPY_SERVER_PATH).await {
        Ok(Some(entry)) => entry.size != local_len,
        _ => true,
    };

    if needs_push {
        debug!(
            serial = %serial,
            local = %server_jar.display(),
            bytes = local_len,
            "pushing scrcpy-server to device"
        );
        adb.sync_push(
            serial,
            server_jar,
            REMOTE_SCRCPY_SERVER_PATH,
            0o100644,
            None,
            CancellationToken::new(),
        )
        .await?;
    }
    Ok(())
}

fn allocate_local_port() -> Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}

struct ForwardGuard {
    adb: AdbClient,
    serial: String,
    local_spec: String,
    cleaned: bool,
}

impl ForwardGuard {
    fn new(adb: AdbClient, serial: String, local_spec: String) -> Self {
        Self {
            adb,
            serial,
            local_spec,
            cleaned: false,
        }
    }

    async fn cleanup(&mut self) {
        if !self.cleaned {
            self.cleaned = true;
            let _ = self.adb.remove_forward(&self.serial, &self.local_spec).await;
        }
    }
}

impl Drop for ForwardGuard {
    fn drop(&mut self) {
        if !self.cleaned {
            self.cleaned = true;
            let adb = self.adb.clone();
            let serial = self.serial.clone();
            let local_spec = self.local_spec.clone();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let _ = adb.remove_forward(&serial, &local_spec).await;
                });
            }
        }
    }
}

async fn connect_and_handshake_with_shell(
    addr: SocketAddr,
    mut shell: Option<&mut ShellSession>,
) -> Result<(TcpStream, String)> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let mut server_output = String::new();

    loop {
        match try_single_handshake(addr).await {
            Ok(pair) => return Ok(pair),
            Err(HandshakeAttemptError::Retryable(reason)) => {
                let now = Instant::now();
                if now >= deadline {
                    let detail = if server_output.trim().is_empty() {
                        reason
                    } else {
                        format!("{reason}; server output: {}", server_output.trim())
                    };
                    return Err(ScrcpyError::Handshake(format!(
                        "timed out connecting to scrcpy-server at {addr}: {detail}"
                    )));
                }
                let sleep_for = HANDSHAKE_BACKOFF.min(deadline - now);
                if let Some(sess) = shell.as_deref_mut() {
                    tokio::select! {
                        _ = tokio::time::sleep(sleep_for) => {}
                        chunk_res = sess.read_chunk() => {
                            match chunk_res {
                                Ok(Some(ShellOutputChunk::Stdout(bytes)))
                                | Ok(Some(ShellOutputChunk::Stderr(bytes))) => {
                                    server_output.push_str(&String::from_utf8_lossy(&bytes));
                                }
                                Ok(Some(ShellOutputChunk::Exit(code))) => {
                                    return Err(ScrcpyError::Handshake(format!(
                                        "scrcpy-server exited early with code {code}: {}",
                                        server_output.trim()
                                    )));
                                }
                                Ok(None) => {
                                    return Err(ScrcpyError::Handshake(format!(
                                        "scrcpy-server shell closed before handshake: {}",
                                        server_output.trim()
                                    )));
                                }
                                Err(e) => {
                                    return Err(ScrcpyError::Handshake(format!(
                                        "scrcpy-server shell read error: {e}"
                                    )));
                                }
                            }
                        }
                    }
                } else {
                    tokio::time::sleep(sleep_for).await;
                }
            }
            Err(HandshakeAttemptError::Fatal(err)) => return Err(err),
        }
    }
}

enum HandshakeAttemptError {
    Retryable(String),
    Fatal(ScrcpyError),
}

async fn try_single_handshake(
    addr: SocketAddr,
) -> std::result::Result<(TcpStream, String), HandshakeAttemptError> {
    let mut stream = match TcpStream::connect(addr).await {
        Ok(s) => s,
        Err(e) if is_retryable_io(&e) => {
            return Err(HandshakeAttemptError::Retryable(e.to_string()));
        }
        Err(e) => return Err(HandshakeAttemptError::Fatal(ScrcpyError::Io(e))),
    };

    let _ = stream.set_nodelay(true);

    // Read 1-byte dummy byte (0x00)
    let mut dummy = [0u8; 1];
    match tokio::time::timeout(Duration::from_millis(800), stream.read_exact(&mut dummy)).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) if is_retryable_io(&e) => {
            return Err(HandshakeAttemptError::Retryable(format!(
                "dummy byte read failed: {e}"
            )));
        }
        Ok(Err(e)) => return Err(HandshakeAttemptError::Fatal(ScrcpyError::Io(e))),
        Err(_) => {
            return Err(HandshakeAttemptError::Retryable(
                "timed out waiting for dummy byte".into(),
            ));
        }
    }

    if dummy[0] != 0x00 {
        return Err(HandshakeAttemptError::Fatal(ScrcpyError::Handshake(
            format!("expected dummy byte 0x00, got 0x{:02x}", dummy[0]),
        )));
    }

    // Read 64-byte UTF-8 null-padded device name
    let mut name_buf = [0u8; 64];
    stream
        .read_exact(&mut name_buf)
        .await
        .map_err(|e| HandshakeAttemptError::Fatal(ScrcpyError::Handshake(format!(
            "failed to read 64-byte device name: {e}"
        ))))?;

    let end = name_buf
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(name_buf.len());
    let device_name = String::from_utf8_lossy(&name_buf[..end]).into_owned();

    Ok((stream, device_name))
}

fn is_retryable_io(err: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    matches!(
        err.kind(),
        ErrorKind::ConnectionRefused
            | ErrorKind::UnexpectedEof
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
    )
}

fn spawn_channel_tasks(
    serial: String,
    device_name: String,
    stream: TcpStream,
    shell_session: Option<ShellSession>,
) -> ControlChannelHandle {
    let (mut reader, mut writer) = stream.into_split();
    let (tx, mut rx) = mpsc::channel::<ControlMessage>(256);
    let (device_tx, _) = broadcast::channel::<DeviceMessage>(64);
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let closed = Arc::new(AtomicBool::new(false));

    // Writer task
    let writer_closed = Arc::clone(&closed);
    let mut writer_shutdown = shutdown_tx.subscribe();
    let writer_serial = serial.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = writer_shutdown.changed() => {
                    if *writer_shutdown.borrow() {
                        break;
                    }
                }
                maybe_msg = rx.recv() => {
                    let Some(msg) = maybe_msg else {
                        break;
                    };
                    match msg.encode_packets() {
                        Ok(packets) => {
                            for pkt in packets {
                                if let Err(e) = writer.write_all(&pkt).await {
                                    warn!(serial = %writer_serial, "control writer error: {e}");
                                    writer_closed.store(true, Ordering::Release);
                                    return;
                                }
                            }
                            if let Err(e) = writer.flush().await {
                                warn!(serial = %writer_serial, "control flush error: {e}");
                                writer_closed.store(true, Ordering::Release);
                                return;
                            }
                        }
                        Err(e) => {
                            warn!(serial = %writer_serial, "control encode error: {e}");
                        }
                    }
                }
            }
        }
        let _ = writer.shutdown().await;
        writer_closed.store(true, Ordering::Release);
    });

    // Reader task
    let reader_closed = Arc::clone(&closed);
    let reader_device_tx = device_tx.clone();
    let reader_serial = serial.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                res = DeviceMessage::read_from(&mut reader) => {
                    match res {
                        Ok(Some(msg)) => {
                            let _ = reader_device_tx.send(msg);
                        }
                        Ok(None) => {
                            debug!(serial = %reader_serial, "scrcpy-server device stream EOF");
                            break;
                        }
                        Err(e) => {
                            warn!(serial = %reader_serial, "scrcpy-server device read error: {e}");
                            break;
                        }
                    }
                }
            }
        }
        reader_closed.store(true, Ordering::Release);
    });

    // Optional server shell drain task (keeps app_process stdin open until close)
    if let Some(mut sess) = shell_session {
        let mut shell_shutdown = shutdown_tx.subscribe();
        let shell_serial = serial.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shell_shutdown.changed() => {
                        if *shell_shutdown.borrow() {
                            let _ = sess.close_stdin().await;
                            break;
                        }
                    }
                    chunk = sess.read_chunk() => {
                        match chunk {
                            Ok(Some(ShellOutputChunk::Stdout(b)))
                            | Ok(Some(ShellOutputChunk::Stderr(b))) => {
                                let text = String::from_utf8_lossy(&b);
                                let trimmed = text.trim();
                                if !trimmed.is_empty() {
                                    debug!(serial = %shell_serial, "scrcpy-server: {trimmed}");
                                }
                            }
                            Ok(Some(ShellOutputChunk::Exit(code))) => {
                                debug!(serial = %shell_serial, code, "scrcpy-server shell exited");
                                break;
                            }
                            Ok(None) | Err(_) => break,
                        }
                    }
                }
            }
        });
    }

    ControlChannelHandle {
        serial,
        device_name,
        tx,
        device_tx,
        shutdown_tx,
        closed,
    }
}
