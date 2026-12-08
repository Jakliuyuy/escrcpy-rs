use std::collections::HashMap;
use std::io::Cursor;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use image::{DynamicImage, ImageFormat, Luma};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use qrcode::{Color as QrColor, QrCode};
use rand::Rng;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::process::Command;
use tracing::{debug, warn};

use crate::protocol::{connect_and_command, host_query, open_device_service, read_hex_payload, read_status};
use crate::{AdbClient, AdbError, MdnsDeviceCandidate, PairingQrPayload, Result};

pub const MDNS_ADB_TLS_PAIRING: &str = "_adb-tls-pairing._tcp.local.";
pub const MDNS_ADB_TLS_CONNECT: &str = "_adb-tls-connect._tcp.local.";
pub const MDNS_ADB_TCP: &str = "_adb._tcp.local.";

const MDNS_SERVICE_TYPES: &[&str] = &[
    MDNS_ADB_TLS_PAIRING,
    MDNS_ADB_TLS_CONNECT,
    MDNS_ADB_TCP,
];

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl PairingQrPayload {
    /// Generates an Android 11+ wireless debugging pairing QR payload:
    /// `WIFI:T:ADB;S:ADBQR-escrcpy-<rand>;P:<digits>;;`
    pub fn generate(password_len: usize) -> Self {
        let len = password_len.clamp(6, 32);
        let mut rng = rand::rng();
        const ALNUM: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        let suffix: String = (0..6)
            .map(|_| ALNUM[rng.random_range(0..ALNUM.len())] as char)
            .collect();
        let service_name = format!("ADBQR-escrcpy-{suffix}");
        let password: String = (0..len)
            .map(|_| char::from(b'0' + rng.random_range(0..10)))
            .collect();
        Self::from_credentials(service_name, password)
    }

    /// Builds a `PairingQrPayload` deterministically from explicit credentials.
    pub fn from_credentials(
        service_name: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        let service_name = service_name.into();
        let password = password.into();
        let payload_text = format!("WIFI:T:ADB;S:{service_name};P:{password};;");

        let code = QrCode::new(payload_text.as_bytes())
            .expect("ADB QR payload fits within QR code capacity");
        let width = code.width() as u32;
        let modules = code
            .to_colors()
            .into_iter()
            .map(|c| c == QrColor::Dark)
            .collect();

        let img = code
            .render::<Luma<u8>>()
            .min_dimensions(256, 256)
            .quiet_zone(true)
            .build();
        let mut png_bytes = Vec::new();
        let _ = DynamicImage::ImageLuma8(img)
            .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png);

        Self {
            payload_text,
            password,
            service_name,
            png_bytes,
            width,
            modules,
        }
    }

    /// Renders the QR matrix to an SVG string.
    pub fn to_svg(&self) -> String {
        if let Ok(code) = QrCode::new(self.payload_text.as_bytes()) {
            code.render::<qrcode::render::svg::Color>()
                .min_dimensions(256, 256)
                .build()
        } else {
            String::new()
        }
    }
}

/// Parses `adb mdns services` stdout lines into `MdnsDeviceCandidate` items.
pub fn parse_adb_mdns_services(output: &str) -> Vec<MdnsDeviceCandidate> {
    let mut out = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("List of discovered")
            || trimmed.starts_with('*')
        {
            continue;
        }
        // Standard format: `<instance>\t<service_type>\t<ip>:<port>` (or whitespace-separated)
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let name = parts[0].to_string();
        let raw_type = parts[1].trim_end_matches('.');
        let service_type = if raw_type.ends_with(".local") {
            format!("{raw_type}.")
        } else if raw_type.starts_with('_') {
            format!("{raw_type}.local.")
        } else {
            parts[1].to_string()
        };

        let endpoint = parts[2];
        let Some((ip, port)) = parse_ip_port(endpoint) else {
            continue;
        };

        out.push(MdnsDeviceCandidate {
            name,
            address: ip,
            port,
            service_type,
            source: "adb-mdns".to_string(),
            reachable: false,
        });
    }
    out
}

fn parse_ip_port(endpoint: &str) -> Option<(IpAddr, u16)> {
    if let Ok(sock) = endpoint.parse::<SocketAddr>() {
        return Some((sock.ip(), sock.port()));
    }
    let (host, port_str) = endpoint.rsplit_once(':')?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let ip: IpAddr = host.parse().ok()?;
    let port: u16 = port_str.parse().ok()?;
    Some((ip, port))
}

fn normalize_service_type(raw: &str) -> String {
    let trimmed = raw.trim_end_matches('.');
    if trimmed.ends_with(".local") {
        format!("{trimmed}.")
    } else if trimmed.starts_with('_') {
        format!("{trimmed}.local.")
    } else {
        raw.to_string()
    }
}

async fn browse_native_mdns(timeout: Duration) -> Vec<MdnsDeviceCandidate> {
    let daemon = match ServiceDaemon::new() {
        Ok(d) => d,
        Err(err) => {
            warn!("native mdns-sd daemon unavailable: {err}");
            return Vec::new();
        }
    };

    let mut receivers = Vec::new();
    for &st in MDNS_SERVICE_TYPES {
        match daemon.browse(st) {
            Ok(rx) => receivers.push((st, rx)),
            Err(err) => debug!("mdns-sd browse {st} failed: {err}"),
        }
    }

    let mut found = Vec::new();
    let deadline = tokio::time::Instant::now() + timeout;

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline || receivers.is_empty() {
            break;
        }
        let remaining = deadline - now;
        let step = remaining.min(Duration::from_millis(80));

        for (svc_type, rx) in &receivers {
            while let Ok(event) = rx.try_recv() {
                if let ServiceEvent::ServiceResolved(info) = event {
                    let port = info.get_port();
                    let name = info
                        .get_fullname()
                        .split('.')
                        .next()
                        .unwrap_or(info.get_fullname())
                        .to_string();
                    for scoped_ip in info.get_addresses() {
                        let ip = scoped_ip.to_ip_addr();
                        if ip.is_loopback() {
                            continue;
                        }
                        found.push(MdnsDeviceCandidate {
                            name: name.clone(),
                            address: ip,
                            port,
                            service_type: normalize_service_type(svc_type),
                            source: "mdns-sd".to_string(),
                            reachable: false,
                        });
                    }
                }
            }
        }

        tokio::time::sleep(step).await;
    }

    for &st in MDNS_SERVICE_TYPES {
        let _ = daemon.stop_browse(st);
    }
    let _ = daemon.shutdown();
    found
}

async fn query_adb_mdns_cli(
    adb_bin: Option<&Path>,
    host: &str,
    port: u16,
) -> Vec<MdnsDeviceCandidate> {
    let Some(bin) = adb_bin else {
        return Vec::new();
    };
    if !bin.is_file() {
        return Vec::new();
    }

    let mut cmd = Command::new(bin);
    if host != "127.0.0.1" && host != "localhost" {
        cmd.arg("-H").arg(host);
    }
    cmd.arg("-P")
        .arg(port.to_string())
        .arg("mdns")
        .arg("services")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    match tokio::time::timeout(Duration::from_secs(3), cmd.output()).await {
        Ok(Ok(output)) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            parse_adb_mdns_services(&stdout)
        }
        Ok(Ok(output)) => {
            debug!(
                "adb mdns services exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// Merges and deduplicates mDNS candidates by `(address, port, service_type)`,
/// preserving `"mdns-sd"` when both sources observe the same endpoint.
pub fn merge_mdns_candidates(
    native: Vec<MdnsDeviceCandidate>,
    cli: Vec<MdnsDeviceCandidate>,
) -> Vec<MdnsDeviceCandidate> {
    let mut map: HashMap<(IpAddr, u16, String), MdnsDeviceCandidate> = HashMap::new();
    for item in native.into_iter().chain(cli) {
        let key = (item.address, item.port, item.service_type.clone());
        map.entry(key)
            .and_modify(|existing| {
                if existing.source != item.source && !existing.source.contains(&item.source) {
                    existing.source = format!("{}+{}", existing.source, item.source);
                }
                existing.reachable |= item.reachable;
                if existing.name.is_empty() && !item.name.is_empty() {
                    existing.name = item.name.clone();
                }
            })
            .or_insert(item);
    }
    let mut out: Vec<MdnsDeviceCandidate> = map.into_values().collect();
    out.sort_by(|a, b| {
        a.service_type
            .cmp(&b.service_type)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.port.cmp(&b.port))
    });
    out
}

async fn probe_candidates(candidates: &mut [MdnsDeviceCandidate]) {
    let futures = candidates.iter().map(|c| {
        let addr = SocketAddr::new(c.address, c.port);
        async move {
            matches!(
                tokio::time::timeout(Duration::from_millis(250), TcpStream::connect(addr)).await,
                Ok(Ok(_))
            )
        }
    });

    let results = futures_join_all_bounded(futures).await;
    for (cand, ok) in candidates.iter_mut().zip(results) {
        cand.reachable = ok;
    }
}

async fn futures_join_all_bounded<I, F>(iter: I) -> Vec<bool>
where
    I: IntoIterator<Item = F>,
    F: std::future::Future<Output = bool> + Send + 'static,
{
    let handles: Vec<_> = iter.into_iter().map(tokio::spawn).collect();
    let mut out = Vec::with_capacity(handles.len());
    for handle in handles {
        out.push(handle.await.unwrap_or(false));
    }
    out
}

impl AdbClient {
    /// Connects to a wireless ADB device (`host:connect:<addr>`).
    pub async fn connect(&self, addr: &str) -> Result<String> {
        self.ensure_server().await?;
        let msg = host_query(&self.host, self.port, &format!("host:connect:{addr}")).await?;
        let lower = msg.to_ascii_lowercase();
        if lower.starts_with("failed to ")
            || lower.starts_with("unable to ")
            || lower.starts_with("cannot ")
        {
            return Err(AdbError::Protocol(msg));
        }
        Ok(msg)
    }

    /// Disconnects a wireless ADB device (`host:disconnect:<addr>` or all if `None`).
    pub async fn disconnect(&self, addr: Option<&str>) -> Result<String> {
        self.ensure_server().await?;
        let cmd = match addr {
            Some(a) if !a.is_empty() => format!("host:disconnect:{a}"),
            _ => "host:disconnect:".to_string(),
        };
        let msg = host_query(&self.host, self.port, &cmd).await?;
        if msg.to_ascii_lowercase().starts_with("error:") {
            return Err(AdbError::Protocol(msg));
        }
        Ok(msg)
    }

    /// Pairs with an Android 11+ wireless debugging endpoint (`host:pair:<code>:<addr>`).
    pub async fn pair(&self, addr: &str, code: &str) -> Result<String> {
        self.ensure_server().await?;
        let msg = host_query(&self.host, self.port, &format!("host:pair:{code}:{addr}")).await?;
        let lower = msg.to_ascii_lowercase();
        if lower.starts_with("failed") || lower.starts_with("error:") {
            return Err(AdbError::Protocol(msg));
        }
        Ok(msg)
    }

    /// Switches a connected USB device to TCP/IP mode on `port` (`tcpip:<port>`).
    pub async fn tcpip(&self, serial: &str, port: u16) -> Result<()> {
        self.ensure_server().await?;
        let mut stream =
            open_device_service(&self.host, self.port, serial, &format!("tcpip:{port}")).await?;
        let mut resp = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut resp)).await;
        let text = String::from_utf8_lossy(&resp);
        if text.to_ascii_lowercase().contains("error") {
            return Err(AdbError::Protocol(text.trim().to_string()));
        }
        Ok(())
    }

    /// Alias for [`AdbClient::tcpip`].
    pub async fn enable_tcpip(&self, serial: &str, port: u16) -> Result<()> {
        self.tcpip(serial, port).await
    }

    /// Sets up an ADB port forward (`host-serial:<serial>:forward:<local>;<remote>`).
    pub async fn forward(&self, serial: &str, local: &str, remote: &str) -> Result<()> {
        self.ensure_server().await?;
        let cmd = format!("host-serial:{serial}:forward:{local};{remote}");
        let mut stream = connect_and_command(&self.host, self.port, &cmd).await?;
        // Real ADB server sends a second OKAY/FAIL from the forward listener,
        // optionally followed by a 4-hex-len bound port string.
        match tokio::time::timeout(Duration::from_millis(500), read_status(&mut stream)).await {
            Ok(Ok(())) => {
                // Drain optional 4-hex-len port string if sent
                let _ = tokio::time::timeout(
                    Duration::from_millis(100),
                    read_hex_payload(&mut stream),
                )
                .await;
                Ok(())
            }
            Ok(Err(AdbError::Io(ref e))) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(()),
            Ok(Err(e)) => Err(e),
            Err(_) => Ok(()),
        }
    }

    /// Removes an ADB port forward (`host-serial:<serial>:killforward:<local>`).
    pub async fn remove_forward(&self, serial: &str, local: &str) -> Result<()> {
        self.ensure_server().await?;
        let cmd = format!("host-serial:{serial}:killforward:{local}");
        let mut stream = connect_and_command(&self.host, self.port, &cmd).await?;
        match tokio::time::timeout(Duration::from_millis(500), read_status(&mut stream)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(AdbError::Io(ref e))) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(()),
            Ok(Err(e)) => Err(e),
            Err(_) => Ok(()),
        }
    }

    /// Generates an Android 11+ wireless debugging pairing QR payload.
    pub fn generate_pairing_qr(password_len: usize) -> PairingQrPayload {
        PairingQrPayload::generate(password_len)
    }

    /// Discovers wireless ADB endpoints via dual-source mDNS:
    /// native Rust `mdns-sd` (`_adb-tls-pairing._tcp.local.`, `_adb-tls-connect._tcp.local.`,
    /// `_adb._tcp.local.`) merged with `adb mdns services` CLI parsing and TCP reachability probes.
    pub async fn discover_mdns(&self, timeout: Duration) -> Result<Vec<MdnsDeviceCandidate>> {
        let (native, cli) = tokio::join!(
            browse_native_mdns(timeout),
            query_adb_mdns_cli(self.adb_bin.as_deref(), &self.host, self.port)
        );
        let mut merged = merge_mdns_candidates(native, cli);
        probe_candidates(&mut merged).await;
        Ok(merged)
    }
}
