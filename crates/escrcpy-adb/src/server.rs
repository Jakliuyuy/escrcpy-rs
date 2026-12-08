use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::net::TcpStream;
use tokio::process::Command;
use tracing::{debug, info};

use crate::protocol::host_query;
use crate::{AdbClient, AdbError, Result};

const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
const STARTUP_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

async fn probe_tcp(host: &str, port: u16) -> bool {
    let addr = format!("{host}:{port}");
    matches!(
        tokio::time::timeout(PROBE_TIMEOUT, TcpStream::connect(&addr)).await,
        Ok(Ok(_))
    )
}

fn build_adb_command(adb_bin: &Path, host: &str, port: u16, subcommand: &str) -> Command {
    let mut cmd = Command::new(adb_bin);
    if host != "127.0.0.1" && host != "localhost" {
        cmd.arg("-H").arg(host);
    }
    cmd.arg("-P")
        .arg(port.to_string())
        .arg(subcommand)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd
}

async fn wait_for_server_ready(host: &str, port: u16, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        if host_query(host, port, "host:version").await.is_ok() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(AdbError::Timeout(format!(
                "ADB server at {host}:{port} did not accept host:version within {}s",
                timeout.as_secs()
            )));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

impl AdbClient {
    /// Smart ADB server reuse:
    /// 1. Probes TCP connect to `host:port`. If reachable, returns `Ok(())` immediately
    ///    and NEVER kills or restarts the existing ADB server.
    /// 2. Only if unreachable AND `adb_bin` is configured and exists, spawns
    ///    `<adb_bin> -P <port> start-server` and waits up to 5s for `host:version`.
    pub async fn ensure_server(&self) -> Result<()> {
        if probe_tcp(&self.host, self.port).await {
            return Ok(());
        }

        let addr = format!("{}:{}", self.host, self.port);
        let Some(adb_bin) = self.adb_bin.as_deref() else {
            return Err(AdbError::ServerUnavailable(addr));
        };
        if !adb_bin.is_file() {
            return Err(AdbError::ServerUnavailable(format!(
                "{addr} (missing adb binary at {})",
                adb_bin.display()
            )));
        }

        info!(
            "ADB server unreachable at {addr}; starting bundled adb from {}",
            adb_bin.display()
        );
        let output = build_adb_command(adb_bin, &self.host, self.port, "start-server")
            .output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            debug!("adb start-server exited with {}: {stderr}", output.status);
        }

        wait_for_server_ready(&self.host, self.port, STARTUP_WAIT_TIMEOUT).await
    }

    /// Alias for [`AdbClient::ensure_server`].
    pub async fn ensure_server_running(&self) -> Result<()> {
        self.ensure_server().await
    }

    /// Explicitly kills and restarts the ADB server (only call on explicit user action).
    pub async fn restart_server(&self) -> Result<()> {
        let addr = format!("{}:{}", self.host, self.port);
        let Some(adb_bin) = self.adb_bin.as_deref() else {
            return Err(AdbError::ServerUnavailable(addr));
        };
        if !adb_bin.is_file() {
            return Err(AdbError::ServerUnavailable(format!(
                "{addr} (missing adb binary at {})",
                adb_bin.display()
            )));
        }

        info!("Explicitly restarting ADB server at {addr}");
        let _ = build_adb_command(adb_bin, &self.host, self.port, "kill-server")
            .output()
            .await;

        tokio::time::sleep(Duration::from_millis(150)).await;

        let output = build_adb_command(adb_bin, &self.host, self.port, "start-server")
            .output()
            .await?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(AdbError::Protocol(format!(
                "adb start-server failed: {stderr}"
            )));
        }

        wait_for_server_ready(&self.host, self.port, STARTUP_WAIT_TIMEOUT).await
    }
}
