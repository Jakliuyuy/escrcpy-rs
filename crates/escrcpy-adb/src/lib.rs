//! Pure-Rust ADB TCP protocol client (Milestone M2a).

pub mod apps;
pub mod protocol;
pub mod server;
pub mod shell;
pub mod sync;
pub mod wireless;

use std::path::{Path, PathBuf};

use escrcpy_config::{AppPaths, CommonSettings};
use serde::{Deserialize, Serialize};

pub use shell::{ShellOutputChunk, ShellSession};
pub use wireless::{
    MDNS_ADB_TCP, MDNS_ADB_TLS_CONNECT, MDNS_ADB_TLS_PAIRING, merge_mdns_candidates,
    parse_adb_mdns_services,
};

pub fn crate_name() -> &'static str {
    "escrcpy-adb"
}

pub type Result<T> = std::result::Result<T, AdbError>;

#[derive(Debug, thiserror::Error)]
pub enum AdbError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ADB protocol error: {0}")]
    Protocol(String),
    #[error("ADB server unreachable at {0} and no adb binary found")]
    ServerUnavailable(String),
    #[error("Device not found or offline: {0}")]
    DeviceNotFound(String),
    #[error("Transfer cancelled")]
    Cancelled,
    #[error("Timeout: {0}")]
    Timeout(String),
}

#[derive(Debug, Clone)]
pub struct PairingQrPayload {
    pub payload_text: String,
    pub password: String,
    pub service_name: String,
    pub png_bytes: Vec<u8>,
    pub width: u32,
    pub modules: Vec<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DeviceState {
    Device,
    Offline,
    Unauthorized,
    Bootloader,
    Recovery,
    #[default]
    Unknown,
}

impl DeviceState {
    pub fn from_adb_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "device" => Self::Device,
            "offline" => Self::Offline,
            "unauthorized" => Self::Unauthorized,
            "bootloader" => Self::Bootloader,
            "recovery" => Self::Recovery,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AdbDeviceSummary {
    pub serial: String,
    pub state: DeviceState,
    pub is_wifi: bool,
    pub product: Option<String>,
    pub model: Option<String>,
    pub device: Option<String>,
    pub transport_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct DeviceDetails {
    pub serial: String,
    pub manufacturer: String,
    pub model: String,
    pub android_version: String,
    pub sdk_version: u32,
    pub screen_width: u32,
    pub screen_height: u32,
    pub battery_level: Option<u8>,
    pub battery_charging: bool,
    pub ip_address: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct DisplayGeometry {
    pub width: u32,
    pub height: u32,
    pub density: Option<u32>,
    pub rotation: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncEntry {
    pub name: String,
    pub mode: u32,
    pub size: u64,
    pub mtime: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TransferProgress {
    pub transferred_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_sec: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AndroidAppInfo {
    pub package_name: String,
    pub is_system: bool,
    pub version_name: Option<String>,
    pub apk_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MdnsDeviceCandidate {
    pub name: String,
    pub address: std::net::IpAddr,
    pub port: u16,
    pub service_type: String,
    pub source: String,
    pub reachable: bool,
}

#[derive(Debug, Clone)]
pub struct AdbClient {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) adb_bin: Option<PathBuf>,
}

impl AdbClient {
    /// Creates an ADB TCP client targeting `host:port` with an optional `adb` binary
    /// used only when starting or explicitly restarting the local ADB server.
    pub fn new(host: impl Into<String>, port: u16, adb_bin: Option<PathBuf>) -> Self {
        Self {
            host: host.into(),
            port,
            adb_bin,
        }
    }

    /// Creates an [`AdbClient`] from [`CommonSettings`] and [`AppPaths`], resolving the
    /// `adb` binary according to SPEC §2 priority.
    pub fn from_config(common: &CommonSettings, paths: &AppPaths) -> Self {
        let adb_bin = paths.resolve_adb_bin(common.adb_dir.as_deref());
        Self::new(common.adb_host.clone(), common.adb_port, adb_bin)
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn adb_bin(&self) -> Option<&Path> {
        self.adb_bin.as_deref()
    }
}
