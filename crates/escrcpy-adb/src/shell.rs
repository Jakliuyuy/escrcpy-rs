use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

use crate::protocol::open_device_service;
use crate::{AdbClient, AdbError, Result};

const SHELL_V2_ID_STDIN: u8 = 0;
const SHELL_V2_ID_STDOUT: u8 = 1;
const SHELL_V2_ID_STDERR: u8 = 2;
const SHELL_V2_ID_EXIT: u8 = 3;
const SHELL_V2_ID_CLOSE_STDIN: u8 = 4;
const SHELL_V2_ID_WINDOW_SIZE_CHANGE: u8 = 5;

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellOutputChunk {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    Exit(i32),
}

/// Interactive bidirectional ADB shell session (`shell,v2,TERM=xterm-256color:` with raw `shell:` fallback).
pub struct ShellSession {
    pub is_v2: bool,
    reader: OwnedReadHalf,
    writer: OwnedWriteHalf,
}

impl ShellSession {
    /// Writes bytes to remote stdin (`kIdStdin = 0` in v2, raw bytes in v1).
    pub async fn write_bytes(&mut self, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        if self.is_v2 {
            for chunk in data.chunks(64 * 1024) {
                let len = chunk.len() as u32;
                let mut hdr = [0u8; 5];
                hdr[0] = SHELL_V2_ID_STDIN;
                hdr[1..5].copy_from_slice(&len.to_le_bytes());
                self.writer.write_all(&hdr).await?;
                self.writer.write_all(chunk).await?;
            }
        } else {
            self.writer.write_all(data).await?;
        }
        self.writer.flush().await?;
        Ok(())
    }

    /// Sends a terminal window resize event (`kIdWindowSizeChange = 5`) when running `shell,v2`.
    pub async fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        if !self.is_v2 {
            return Ok(());
        }
        let payload = format!("{rows}x{cols},0x0\0");
        let bytes = payload.as_bytes();
        let len = bytes.len() as u32;
        let mut hdr = [0u8; 5];
        hdr[0] = SHELL_V2_ID_WINDOW_SIZE_CHANGE;
        hdr[1..5].copy_from_slice(&len.to_le_bytes());
        self.writer.write_all(&hdr).await?;
        self.writer.write_all(bytes).await?;
        self.writer.flush().await?;
        Ok(())
    }

    /// Closes remote stdin (`kIdCloseStdin = 4` in v2, TCP write-half shutdown in v1).
    pub async fn close_stdin(&mut self) -> Result<()> {
        if self.is_v2 {
            let hdr = [SHELL_V2_ID_CLOSE_STDIN, 0, 0, 0, 0];
            self.writer.write_all(&hdr).await?;
            self.writer.flush().await?;
        } else {
            self.writer.shutdown().await?;
        }
        Ok(())
    }

    /// Reads the next output or exit chunk from the session, or `Ok(None)` on EOF.
    pub async fn read_chunk(&mut self) -> Result<Option<ShellOutputChunk>> {
        if self.is_v2 {
            loop {
                let mut first = [0u8; 1];
                let n = self.reader.read(&mut first).await?;
                if n == 0 {
                    return Ok(None);
                }
                let mut len_buf = [0u8; 4];
                self.reader.read_exact(&mut len_buf).await?;
                let id = first[0];
                let len = u32::from_le_bytes(len_buf) as usize;
                let mut payload = vec![0u8; len];
                if len > 0 {
                    self.reader.read_exact(&mut payload).await?;
                }

                match id {
                    SHELL_V2_ID_STDOUT => return Ok(Some(ShellOutputChunk::Stdout(payload))),
                    SHELL_V2_ID_STDERR => return Ok(Some(ShellOutputChunk::Stderr(payload))),
                    SHELL_V2_ID_EXIT => {
                        let code = if payload.len() >= 4 {
                            i32::from_le_bytes(payload[0..4].try_into().unwrap())
                        } else if let Some(&b) = payload.first() {
                            b as i32
                        } else {
                            0
                        };
                        return Ok(Some(ShellOutputChunk::Exit(code)));
                    }
                    _ => continue,
                }
            }
        } else {
            let mut buf = vec![0u8; 8192];
            let n = self.reader.read(&mut buf).await?;
            if n == 0 {
                return Ok(None);
            }
            buf.truncate(n);
            Ok(Some(ShellOutputChunk::Stdout(buf)))
        }
    }
}

impl AdbClient {
    /// Executes a non-interactive shell command (`shell:<cmd>`) and returns UTF-8 stdout.
    pub async fn shell_exec(&self, serial: &str, cmd: &str) -> Result<String> {
        self.ensure_server().await?;
        let service = format!("shell:{cmd}");
        let mut stream = open_device_service(&self.host, self.port, serial, &service).await?;
        let mut out = Vec::new();
        stream.read_to_end(&mut out).await?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// Alias for [`AdbClient::shell_exec`].
    pub async fn shell(&self, serial: &str, cmd: &str) -> Result<String> {
        self.shell_exec(serial, cmd).await
    }

    /// Executes a command over raw binary `exec:<cmd>` service without CRLF translation.
    pub async fn shell_bytes(&self, serial: &str, cmd: &str) -> Result<Vec<u8>> {
        self.ensure_server().await?;
        let service = format!("exec:{cmd}");
        let mut stream = open_device_service(&self.host, self.port, serial, &service).await?;
        let mut out = Vec::new();
        stream.read_to_end(&mut out).await?;
        Ok(out)
    }

    /// Captures the device screen as raw PNG bytes via `exec:screencap -p`.
    pub async fn screencap_png(&self, serial: &str) -> Result<Vec<u8>> {
        let bytes = self.shell_bytes(serial, "screencap -p").await?;
        if bytes.len() < PNG_MAGIC.len() || &bytes[..PNG_MAGIC.len()] != PNG_MAGIC {
            return Err(AdbError::Protocol(format!(
                "screencap -p did not return a valid PNG image ({} bytes)",
                bytes.len()
            )));
        }
        Ok(bytes)
    }

    /// Opens an interactive shell session using `shell,v2,TERM=xterm-256color:`
    /// with transparent fallback to raw `shell:` on older devices.
    pub async fn shell_interactive(
        &self,
        serial: &str,
        initial_cmd: Option<&str>,
    ) -> Result<ShellSession> {
        self.ensure_server().await?;
        let suffix = initial_cmd.unwrap_or("");
        let v2_service = format!("shell,v2,TERM=xterm-256color:{suffix}");
        match open_device_service(&self.host, self.port, serial, &v2_service).await {
            Ok(stream) => {
                let (reader, writer) = stream.into_split();
                Ok(ShellSession {
                    is_v2: true,
                    reader,
                    writer,
                })
            }
            Err(AdbError::DeviceNotFound(msg)) => Err(AdbError::DeviceNotFound(msg)),
            Err(_) => {
                let v1_service = format!("shell:{suffix}");
                let stream =
                    open_device_service(&self.host, self.port, serial, &v1_service).await?;
                let (reader, writer) = stream.into_split();
                Ok(ShellSession {
                    is_v2: false,
                    reader,
                    writer,
                })
            }
        }
    }
}
