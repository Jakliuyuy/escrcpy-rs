use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use escrcpy_adb::AdbClient;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::broadcast;
use tracing::{debug, info, warn};

use crate::command::parse_extra_args;
use crate::{Result, ScrcpyError};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const GNIREHTET_PACKAGE: &str = "com.genymobile.gnirehtet";
const GNIREHTET_LOG_CAP: usize = 300;

/// Manages the `gnirehtet` reverse-tethering relay daemon, APK installation, and per-device tunnels.
pub struct GnirehtetManager {
    gnirehtet_bin: PathBuf,
    apk_path: PathBuf,
    relay: Option<Child>,
    active_devices: HashSet<String>,
    adb_bin_override: Option<PathBuf>,
    log_tx: broadcast::Sender<String>,
    logs: Arc<Mutex<VecDeque<String>>>,
}

impl GnirehtetManager {
    pub fn new(gnirehtet_bin: PathBuf, apk_path: PathBuf) -> Self {
        let (log_tx, _) = broadcast::channel(256);
        Self {
            gnirehtet_bin,
            apk_path,
            relay: None,
            active_devices: HashSet::new(),
            adb_bin_override: None,
            log_tx,
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(GNIREHTET_LOG_CAP))),
        }
    }

    pub fn gnirehtet_bin(&self) -> &Path {
        &self.gnirehtet_bin
    }

    pub fn apk_path(&self) -> &Path {
        &self.apk_path
    }

    pub fn subscribe_logs(&self) -> broadcast::Receiver<String> {
        self.log_tx.subscribe()
    }

    pub fn recent_logs(&self) -> Vec<String> {
        self.logs
            .lock()
            .map(|buf| buf.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn active_devices(&self) -> Vec<String> {
        let mut out: Vec<String> = self.active_devices.iter().cloned().collect();
        out.sort();
        out
    }

    /// Checks whether the `gnirehtet relay` daemon is currently alive (detects unexpected exits).
    pub fn is_relay_running(&mut self) -> bool {
        if let Some(child) = &mut self.relay {
            match child.try_wait() {
                Ok(None) => true,
                Ok(Some(status)) => {
                    warn!("gnirehtet relay exited with status {status}");
                    self.push_log(format!("[relay] exited with status {status}"));
                    self.relay = None;
                    false
                }
                Err(e) => {
                    warn!("gnirehtet relay status check error: {e}");
                    self.relay = None;
                    false
                }
            }
        } else {
            false
        }
    }

    /// Ensures the `gnirehtet relay` daemon process is running.
    pub async fn ensure_relay(&mut self) -> Result<()> {
        if self.is_relay_running() {
            return Ok(());
        }
        if !self.gnirehtet_bin.is_file() {
            return Err(ScrcpyError::Process(format!(
                "gnirehtet binary not found at {}",
                self.gnirehtet_bin.display()
            )));
        }

        let mut cmd = Command::new(&self.gnirehtet_bin);
        cmd.arg("relay")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(adb) = &self.adb_bin_override {
            cmd.env("ADB", adb);
        }

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            ScrcpyError::Process(format!(
                "failed to spawn gnirehtet relay '{}': {e}",
                self.gnirehtet_bin.display()
            ))
        })?;

        if let Some(stdout) = child.stdout.take() {
            spawn_gnirehtet_log_task("relay:stdout", stdout, self.log_tx.clone(), Arc::clone(&self.logs));
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_gnirehtet_log_task("relay:stderr", stderr, self.log_tx.clone(), Arc::clone(&self.logs));
        }

        // Briefly verify relay didn't immediately crash on bind error
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        if let Ok(Some(status)) = child.try_wait() {
            return Err(ScrcpyError::Process(format!(
                "gnirehtet relay exited immediately with status {status}"
            )));
        }

        info!("gnirehtet relay started (pid={})", child.id().unwrap_or(0));
        self.push_log("[relay] started".to_string());
        self.relay = Some(child);
        Ok(())
    }

    /// Installs/verifies `gnirehtet.apk` on `serial`, starts the relay daemon if needed,
    /// and invokes `gnirehtet run <serial> [extra_args...]`.
    pub async fn start_device(
        &mut self,
        adb: &AdbClient,
        serial: &str,
        force_reinstall: bool,
        extra_args: &str,
    ) -> Result<()> {
        if let Some(adb_bin) = adb.adb_bin() {
            self.adb_bin_override = Some(adb_bin.to_path_buf());
        }

        // 1. Verify/install gnirehtet.apk
        let installed = adb
            .shell_exec(serial, &format!("pm path {GNIREHTET_PACKAGE}"))
            .await
            .map(|out| out.contains("package:"))
            .unwrap_or(false);

        if !installed || force_reinstall {
            if !self.apk_path.is_file() {
                return Err(ScrcpyError::Process(format!(
                    "gnirehtet.apk not found at {}",
                    self.apk_path.display()
                )));
            }
            self.push_log(format!("[{serial}] installing {}", self.apk_path.display()));
            adb.install_apk(serial, &self.apk_path).await?;
        }

        // 2. Ensure relay daemon is up
        self.ensure_relay().await?;

        // 3. Run `gnirehtet run <serial> [extra_args...]`
        let mut args = vec!["run".to_string(), serial.to_string()];
        args.extend(parse_extra_args(extra_args));

        let output = self.run_cli_subcommand(adb.adb_bin(), &args).await?;
        if !output.status.success() {
            let err_msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let out_msg = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let detail = if err_msg.is_empty() { out_msg } else { err_msg };
            return Err(ScrcpyError::Process(format!(
                "gnirehtet run {serial} failed ({}): {detail}",
                output.status
            )));
        }

        self.active_devices.insert(serial.to_string());
        self.push_log(format!("[{serial}] gnirehtet started"));
        Ok(())
    }

    /// Stops reverse tethering on `serial` (`gnirehtet stop <serial>`).
    pub async fn stop_device(&mut self, serial: &str) -> Result<()> {
        if !self.gnirehtet_bin.is_file() {
            self.active_devices.remove(serial);
            return Ok(());
        }
        let args = vec!["stop".to_string(), serial.to_string()];
        let adb_ref = self.adb_bin_override.as_deref();
        let output = self.run_cli_subcommand(adb_ref, &args).await?;
        self.active_devices.remove(serial);
        if !output.status.success() {
            let err_msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
            self.push_log(format!("[{serial}] gnirehtet stop warning: {err_msg}"));
        } else {
            self.push_log(format!("[{serial}] gnirehtet stopped"));
        }
        Ok(())
    }

    /// Stops all active devices and terminates the `gnirehtet relay` daemon.
    pub async fn stop_all(&mut self) -> Result<()> {
        let serials: Vec<String> = self.active_devices.iter().cloned().collect();
        for serial in serials {
            let _ = self.stop_device(&serial).await;
        }
        if let Some(mut child) = self.relay.take() {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            self.push_log("[relay] stopped".to_string());
        }
        Ok(())
    }

    async fn run_cli_subcommand(
        &self,
        adb_bin: Option<&Path>,
        args: &[String],
    ) -> Result<std::process::Output> {
        let mut cmd = Command::new(&self.gnirehtet_bin);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(adb) = adb_bin {
            cmd.env("ADB", adb);
        }

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let output = cmd.output().await.map_err(|e| {
            ScrcpyError::Process(format!(
                "failed to execute gnirehtet {:?}: {e}",
                args
            ))
        })?;

        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if !line.trim().is_empty() {
                self.push_log(format!("[cli] {line}"));
            }
        }
        for line in String::from_utf8_lossy(&output.stderr).lines() {
            if !line.trim().is_empty() {
                self.push_log(format!("[cli:err] {line}"));
            }
        }

        Ok(output)
    }

    fn push_log(&self, line: String) {
        debug!("gnirehtet: {line}");
        if let Ok(mut buf) = self.logs.lock() {
            if buf.len() >= GNIREHTET_LOG_CAP {
                buf.pop_front();
            }
            buf.push_back(line.clone());
        }
        let _ = self.log_tx.send(line);
    }
}

impl Drop for GnirehtetManager {
    fn drop(&mut self) {
        if let Some(mut child) = self.relay.take() {
            let _ = child.start_kill();
        }
    }
}

fn spawn_gnirehtet_log_task<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    tag: &'static str,
    reader: R,
    tx: broadcast::Sender<String>,
    logs: Arc<Mutex<VecDeque<String>>>,
) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let formatted = format!("[{tag}] {line}");
            debug!("gnirehtet: {formatted}");
            if let Ok(mut buf) = logs.lock() {
                if buf.len() >= GNIREHTET_LOG_CAP {
                    buf.pop_front();
                }
                buf.push_back(formatted.clone());
            }
            let _ = tx.send(formatted);
        }
    });
}
