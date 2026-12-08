use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tracing::{debug, warn};

use crate::{AdbClient, AdbDeviceSummary, AdbError, DeviceState, Result};

const DEFAULT_IO_TIMEOUT: Duration = Duration::from_secs(10);

/// Formats and writes an ADB length-prefixed request (`{:04x}{payload}`).
pub async fn send_packet(stream: &mut TcpStream, cmd: &str) -> Result<()> {
    let bytes = cmd.as_bytes();
    if bytes.len() > 0xFFFF {
        return Err(AdbError::Protocol(format!(
            "ADB command exceeds 64KiB limit ({} bytes)",
            bytes.len()
        )));
    }
    let header = format!("{:04x}", bytes.len());
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(bytes).await?;
    stream.flush().await?;
    Ok(())
}

/// Reads a 4-byte ADB status (`OKAY` or `FAIL`). On `FAIL`, reads the length-prefixed error message.
pub async fn read_status(stream: &mut TcpStream) -> Result<()> {
    let mut status = [0u8; 4];
    stream.read_exact(&mut status).await?;
    match &status {
        b"OKAY" => Ok(()),
        b"FAIL" => {
            let msg = read_hex_payload(stream).await?;
            Err(classify_fail_message(msg))
        }
        other => Err(AdbError::Protocol(format!(
            "unexpected ADB status header: {:?}",
            String::from_utf8_lossy(other)
        ))),
    }
}

/// Reads a 4-hex-digit length prefix followed by that many UTF-8 bytes.
pub async fn read_hex_payload(stream: &mut TcpStream) -> Result<String> {
    let bytes = read_hex_payload_bytes(stream).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads a 4-hex-digit length prefix followed by that many raw bytes.
pub async fn read_hex_payload_bytes(stream: &mut TcpStream) -> Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let len_str = std::str::from_utf8(&len_buf).map_err(|_| {
        AdbError::Protocol(format!("invalid UTF-8 hex length prefix: {len_buf:?}"))
    })?;
    let len = usize::from_str_radix(len_str, 16).map_err(|_| {
        AdbError::Protocol(format!("invalid hex length prefix: {len_str:?}"))
    })?;
    let mut payload = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut payload).await?;
    }
    Ok(payload)
}

/// Opens a TCP connection to the ADB server and sends a command, checking `OKAY`/`FAIL`.
pub async fn connect_and_command(host: &str, port: u16, cmd: &str) -> Result<TcpStream> {
    let addr = format!("{host}:{port}");
    let mut stream = tokio::time::timeout(DEFAULT_IO_TIMEOUT, TcpStream::connect(&addr))
        .await
        .map_err(|_| AdbError::Timeout(format!("connecting to ADB server at {addr}")))??;
    let _ = stream.set_nodelay(true);
    send_packet(&mut stream, cmd).await?;
    read_status(&mut stream).await?;
    Ok(stream)
}

/// Sends a host command expecting `OKAY` followed by a 4-hex-len string payload.
pub async fn host_query(host: &str, port: u16, cmd: &str) -> Result<String> {
    let mut stream = connect_and_command(host, port, cmd).await?;
    read_hex_payload(&mut stream).await
}

/// Opens a direct device transport stream (`host:transport:<serial>` -> `OKAY`).
pub async fn open_transport(host: &str, port: u16, serial: &str) -> Result<TcpStream> {
    let cmd = format!("host:transport:{serial}");
    match connect_and_command(host, port, &cmd).await {
        Ok(stream) => Ok(stream),
        Err(AdbError::DeviceNotFound(_)) => Err(AdbError::DeviceNotFound(serial.to_string())),
        Err(err) => Err(err),
    }
}

/// Opens a device transport and starts a device service (`sync:`, `shell:...`, `tcpip:...`, etc.).
pub async fn open_device_service(
    host: &str,
    port: u16,
    serial: &str,
    service: &str,
) -> Result<TcpStream> {
    let mut stream = open_transport(host, port, serial).await?;
    send_packet(&mut stream, service).await?;
    read_status(&mut stream).await?;
    Ok(stream)
}

pub(crate) fn classify_fail_message(msg: String) -> AdbError {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("not found")
        || lower.contains("offline")
        || lower.contains("unauthorized")
        || lower.contains("no devices")
    {
        AdbError::DeviceNotFound(msg)
    } else {
        AdbError::Protocol(msg)
    }
}

/// Parses `host:devices-l` / `host:track-devices-l` payload text into structured summaries.
pub fn parse_devices_l(raw: &str) -> Vec<AdbDeviceSummary> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state_str) = parts.next() else {
            continue;
        };
        let state = DeviceState::from_adb_str(state_str);

        let mut product = None;
        let mut model = None;
        let mut device = None;
        let mut transport_id = None;

        for token in parts {
            if let Some((k, v)) = token.split_once(':') {
                match k {
                    "product" => product = Some(v.to_string()),
                    "model" => model = Some(v.to_string()),
                    "device" => device = Some(v.to_string()),
                    "transport_id" => transport_id = Some(v.to_string()),
                    _ => {}
                }
            }
        }

        let is_wifi = serial.contains(':') || serial.contains("_adb-tls-connect._tcp");
        out.push(AdbDeviceSummary {
            serial: serial.to_string(),
            state,
            is_wifi,
            product,
            model,
            device,
            transport_id,
        });
    }
    out
}

impl AdbClient {
    /// Queries the ADB server protocol version (`host:version`).
    pub async fn host_version(&self) -> Result<u32> {
        self.ensure_server().await?;
        let hex_ver = host_query(&self.host, self.port, "host:version").await?;
        let trimmed = hex_ver.trim();
        u32::from_str_radix(trimmed, 16)
            .map_err(|e| AdbError::Protocol(format!("invalid host:version '{trimmed}': {e}")))
    }

    /// Lists currently attached devices (`host:devices-l`).
    pub async fn devices(&self) -> Result<Vec<AdbDeviceSummary>> {
        self.ensure_server().await?;
        let raw = host_query(&self.host, self.port, "host:devices-l").await?;
        Ok(parse_devices_l(&raw))
    }

    /// Alias for [`AdbClient::devices`].
    pub async fn list_devices(&self) -> Result<Vec<AdbDeviceSummary>> {
        self.devices().await
    }

    /// Streams zero-polling device list snapshots via `host:track-devices-l`.
    ///
    /// Performs an initial connection (waiting for the first snapshot before returning)
    /// and automatically reconnects with exponential backoff if the ADB server restarts
    /// until the returned receiver is dropped.
    pub async fn track_devices(&self) -> Result<mpsc::Receiver<Vec<AdbDeviceSummary>>> {
        self.ensure_server().await?;
        let mut stream =
            connect_and_command(&self.host, self.port, "host:track-devices-l").await?;

        let (tx, rx) = mpsc::channel(32);

        // Read initial snapshot before returning so callers immediately receive device state
        // or detect immediate protocol errors.
        let initial_raw = read_hex_payload(&mut stream).await?;
        let initial = parse_devices_l(&initial_raw);
        let _ = tx.send(initial).await;

        let client = self.clone();
        tokio::spawn(async move {
            let mut active_stream = Some(stream);
            let mut backoff = Duration::from_millis(250);
            let max_backoff = Duration::from_secs(5);

            loop {
                if tx.is_closed() {
                    break;
                }

                let mut s = match active_stream.take() {
                    Some(existing) => existing,
                    None => {
                        if let Err(err) = client.ensure_server().await {
                            warn!("track-devices ensure_server failed: {err}");
                            tokio::select! {
                                _ = tokio::time::sleep(backoff) => {}
                                _ = tx.closed() => break,
                            }
                            backoff = (backoff * 2).min(max_backoff);
                            continue;
                        }
                        match connect_and_command(
                            &client.host,
                            client.port,
                            "host:track-devices-l",
                        )
                        .await
                        {
                            Ok(reconnected) => {
                                debug!("track-devices reconnected to {}:{}", client.host, client.port);
                                backoff = Duration::from_millis(250);
                                reconnected
                            }
                            Err(err) => {
                                warn!("track-devices reconnect error: {err}");
                                tokio::select! {
                                    _ = tokio::time::sleep(backoff) => {}
                                    _ = tx.closed() => break,
                                }
                                backoff = (backoff * 2).min(max_backoff);
                                continue;
                            }
                        }
                    }
                };

                loop {
                    let read_res = tokio::select! {
                        res = read_hex_payload(&mut s) => res,
                        _ = tx.closed() => return,
                    };
                    match read_res {
                        Ok(payload) => {
                            backoff = Duration::from_millis(250);
                            let list = parse_devices_l(&payload);
                            if tx.send(list).await.is_err() {
                                return;
                            }
                        }
                        Err(err) => {
                            warn!("track-devices stream disconnected: {err}");
                            break;
                        }
                    }
                }

                tokio::select! {
                    _ = tokio::time::sleep(backoff) => {}
                    _ = tx.closed() => break,
                }
                backoff = (backoff * 2).min(max_backoff);
            }
        });

        Ok(rx)
    }
}
