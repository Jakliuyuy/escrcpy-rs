use std::collections::VecDeque;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::broadcast;
use tracing::{debug, warn};

use crate::{Result, ScrcpyError};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const LOG_BUFFER_CAP: usize = 500;

/// Managed `scrcpy` child process with PID tracking, stdout/stderr capture, and clean termination.
pub struct ScrcpyProcess {
    pub serial: String,
    pub pid: u32,
    child: Child,
    log_tx: broadcast::Sender<String>,
    logs: Arc<Mutex<VecDeque<String>>>,
}

impl ScrcpyProcess {
    /// Spawns `scrcpy` (`scrcpy.exe` / `scrcpy`) with explicit arguments and environment overrides
    /// (e.g. `ADB`, `SCRCPY_SERVER_PATH`).
    pub async fn spawn(
        scrcpy_bin: &Path,
        args: &[String],
        env_vars: &[(String, String)],
    ) -> Result<Self> {
        let serial = extract_serial_from_args(args);
        Self::spawn_for_serial(serial, scrcpy_bin, args, env_vars).await
    }

    /// Spawns `scrcpy` with an explicit `serial` tag.
    pub async fn spawn_for_serial(
        serial: impl Into<String>,
        scrcpy_bin: &Path,
        args: &[String],
        env_vars: &[(String, String)],
    ) -> Result<Self> {
        let serial = serial.into();
        let mut cmd = Command::new(scrcpy_bin);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        for (k, v) in env_vars {
            if !k.trim().is_empty() {
                cmd.env(k.trim(), v);
            }
        }

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            ScrcpyError::Process(format!(
                "failed to spawn scrcpy '{}': {e}",
                scrcpy_bin.display()
            ))
        })?;

        let pid = child.id().unwrap_or(0);
        let (log_tx, _) = broadcast::channel(256);
        let logs = Arc::new(Mutex::new(VecDeque::with_capacity(LOG_BUFFER_CAP)));

        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(
                serial.clone(),
                "stdout",
                stdout,
                log_tx.clone(),
                Arc::clone(&logs),
            );
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(
                serial.clone(),
                "stderr",
                stderr,
                log_tx.clone(),
                Arc::clone(&logs),
            );
        }

        Ok(Self {
            serial,
            pid,
            child,
            log_tx,
            logs,
        })
    }

    /// Subscribes to live stdout/stderr lines emitted by the `scrcpy` process.
    pub fn subscribe_logs(&self) -> broadcast::Receiver<String> {
        self.log_tx.subscribe()
    }

    /// Returns a snapshot of recent log lines captured from stdout/stderr.
    pub fn recent_logs(&self) -> Vec<String> {
        self.logs
            .lock()
            .map(|buf| buf.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Non-blocking check for whether the `scrcpy` process has exited.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        self.child
            .try_wait()
            .map_err(|e| ScrcpyError::Process(format!("try_wait failed: {e}")))
    }

    /// Awaits process termination and returns its exit status.
    pub async fn wait(&mut self) -> Result<ExitStatus> {
        self.child
            .wait()
            .await
            .map_err(|e| ScrcpyError::Process(format!("wait failed: {e}")))
    }

    /// Gracefully terminates (on Unix `SIGTERM` before force kill) and reaps the process.
    pub async fn terminate(&mut self) -> Result<()> {
        if self.try_wait()?.is_some() {
            return Ok(());
        }

        #[cfg(unix)]
        if self.pid > 0 {
            let _ = Command::new("kill")
                .args(["-TERM", &self.pid.to_string()])
                .status()
                .await;
            let wait_res =
                tokio::time::timeout(std::time::Duration::from_millis(800), self.child.wait())
                    .await;
            if matches!(wait_res, Ok(Ok(_))) {
                return Ok(());
            }
        }

        self.kill().await
    }

    /// Force-kills and reaps the `scrcpy` process.
    pub async fn kill(&mut self) -> Result<()> {
        if self.try_wait()?.is_some() {
            return Ok(());
        }
        self.child
            .kill()
            .await
            .map_err(|e| ScrcpyError::Process(format!("kill failed: {e}")))?;
        let _ = self.child.wait().await;
        Ok(())
    }
}

/// Builds environment variables for spawning `scrcpy`, setting `ADB`, `SCRCPY_SERVER_PATH`,
/// and parsing `KEY=VALUE` pairs from `CommonSettings::environment_variables`.
pub fn build_scrcpy_env(
    adb_bin: Option<&Path>,
    server_jar: Option<&Path>,
    user_env: &str,
) -> Vec<(String, String)> {
    let mut env = Vec::new();
    if let Some(adb) = adb_bin {
        env.push(("ADB".to_string(), adb.to_string_lossy().into_owned()));
    }
    if let Some(jar) = server_jar {
        env.push((
            "SCRCPY_SERVER_PATH".to_string(),
            jar.to_string_lossy().into_owned(),
        ));
    }
    for line in user_env.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                env.push((key.to_string(), v.trim().to_string()));
            }
        }
    }
    env
}

fn extract_serial_from_args(args: &[String]) -> String {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(s) = arg.strip_prefix("--serial=") {
            return s.to_string();
        }
        if (arg == "-s" || arg == "--serial")
            && let Some(next) = iter.next()
        {
            return next.clone();
        }
    }
    String::new()
}

fn spawn_log_reader<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    serial: String,
    stream_name: &'static str,
    reader: R,
    tx: broadcast::Sender<String>,
    logs: Arc<Mutex<VecDeque<String>>>,
) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let formatted = format!("[{stream_name}] {line}");
            if stream_name == "stderr" {
                warn!(serial = %serial, "scrcpy: {line}");
            } else {
                debug!(serial = %serial, "scrcpy: {line}");
            }
            if let Ok(mut buf) = logs.lock() {
                if buf.len() >= LOG_BUFFER_CAP {
                    buf.pop_front();
                }
                buf.push_back(formatted.clone());
            }
            let _ = tx.send(formatted);
        }
    });
}
