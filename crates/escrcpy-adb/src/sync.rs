use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::protocol::open_device_service;
use crate::{AdbClient, AdbError, Result, SyncEntry, TransferProgress};

pub const SYNC_CHUNK_SIZE: usize = 64 * 1024;
const S_IFMT: u32 = 0o170000;
const S_IFDIR: u32 = 0o040000;

async fn write_sync_req(stream: &mut TcpStream, id: &[u8; 4], arg: &[u8]) -> Result<()> {
    let len = u32::try_from(arg.len())
        .map_err(|_| AdbError::Protocol("sync argument exceeds u32 length".into()))?;
    stream.write_all(id).await?;
    stream.write_all(&len.to_le_bytes()).await?;
    if !arg.is_empty() {
        stream.write_all(arg).await?;
    }
    stream.flush().await?;
    Ok(())
}

async fn send_sync_quit(stream: &mut TcpStream) {
    let _ = stream.write_all(b"QUIT\0\0\0\0").await;
    let _ = stream.flush().await;
}

async fn read_sync_fail_msg(stream: &mut TcpStream) -> Result<String> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let len = u32::from_le_bytes(len_buf) as usize;
    let mut msg = vec![0u8; len.min(64 * 1024)];
    if !msg.is_empty() {
        stream.read_exact(&mut msg).await?;
    }
    Ok(String::from_utf8_lossy(&msg).into_owned())
}

fn entry_name_from_path(remote_path: &str) -> String {
    remote_path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(remote_path)
        .to_string()
}

fn parse_stat_v2_body(name: String, body: &[u8; 68]) -> Option<SyncEntry> {
    let error = u32::from_le_bytes(body[0..4].try_into().ok()?);
    let mode = u32::from_le_bytes(body[20..24].try_into().ok()?);
    let size = u64::from_le_bytes(body[36..44].try_into().ok()?);
    let mtime = i64::from_le_bytes(body[52..60].try_into().ok()?);

    if error != 0 || mode == 0 {
        return None;
    }

    Some(SyncEntry {
        name,
        mode,
        size,
        mtime: mtime.max(0) as u64,
        is_dir: (mode & S_IFMT) == S_IFDIR,
    })
}

fn parse_stat_v1_body(name: String, body: &[u8; 12]) -> Option<SyncEntry> {
    let mode = u32::from_le_bytes(body[0..4].try_into().ok()?);
    let size = u32::from_le_bytes(body[4..8].try_into().ok()?) as u64;
    let mtime = u32::from_le_bytes(body[8..12].try_into().ok()?) as u64;

    if mode == 0 && size == 0 && mtime == 0 {
        return None;
    }

    Some(SyncEntry {
        name,
        mode,
        size,
        mtime,
        is_dir: (mode & S_IFMT) == S_IFDIR,
    })
}

pub(crate) fn shell_quote(arg: &str) -> String {
    let mut quoted = String::with_capacity(arg.len() + 2);
    quoted.push('\'');
    for ch in arg.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

impl AdbClient {
    /// Stats a remote path via `sync:` (`STA2`, falling back to `STAT` on older `adbd`).
    /// Returns `Ok(None)` if the remote path does not exist.
    pub async fn sync_stat(&self, serial: &str, remote_path: &str) -> Result<Option<SyncEntry>> {
        self.ensure_server().await?;
        let mut stream = open_device_service(&self.host, self.port, serial, "sync:").await?;
        write_sync_req(&mut stream, b"STA2", remote_path.as_bytes()).await?;

        let mut id = [0u8; 4];
        match stream.read_exact(&mut id).await {
            Ok(_) if &id == b"STA2" => {
                let mut body = [0u8; 68];
                stream.read_exact(&mut body).await?;
                send_sync_quit(&mut stream).await;
                Ok(parse_stat_v2_body(entry_name_from_path(remote_path), &body))
            }
            Ok(_) if &id == b"STAT" => {
                let mut body = [0u8; 12];
                stream.read_exact(&mut body).await?;
                send_sync_quit(&mut stream).await;
                Ok(parse_stat_v1_body(entry_name_from_path(remote_path), &body))
            }
            Ok(_) if &id == b"FAIL" => {
                let _ = read_sync_fail_msg(&mut stream).await;
                drop(stream);
                self.sync_stat_v1(serial, remote_path).await
            }
            Ok(other_n) => {
                let _ = other_n;
                Err(AdbError::Protocol(format!(
                    "unexpected sync stat response header: {:?}",
                    String::from_utf8_lossy(&id)
                )))
            }
            Err(_) => {
                // Older adbd may close on unknown STA2; retry with STAT.
                self.sync_stat_v1(serial, remote_path).await
            }
        }
    }

    async fn sync_stat_v1(&self, serial: &str, remote_path: &str) -> Result<Option<SyncEntry>> {
        let mut stream = open_device_service(&self.host, self.port, serial, "sync:").await?;
        write_sync_req(&mut stream, b"STAT", remote_path.as_bytes()).await?;
        let mut id = [0u8; 4];
        stream.read_exact(&mut id).await?;
        match &id {
            b"STAT" => {
                let mut body = [0u8; 12];
                stream.read_exact(&mut body).await?;
                send_sync_quit(&mut stream).await;
                Ok(parse_stat_v1_body(entry_name_from_path(remote_path), &body))
            }
            b"FAIL" => {
                let msg = read_sync_fail_msg(&mut stream).await?;
                Err(AdbError::Protocol(msg))
            }
            other => Err(AdbError::Protocol(format!(
                "unexpected STAT response: {:?}",
                String::from_utf8_lossy(other)
            ))),
        }
    }

    /// Lists entries in a remote directory via `sync:` (`LIS2`/`DNT2` with `LIST`/`DENT` fallback).
    pub async fn sync_list(&self, serial: &str, remote_dir: &str) -> Result<Vec<SyncEntry>> {
        self.ensure_server().await?;
        match self.sync_list_v2(serial, remote_dir).await {
            Ok(entries) => Ok(entries),
            Err(AdbError::Protocol(_)) | Err(AdbError::Io(_)) => {
                self.sync_list_v1(serial, remote_dir).await
            }
            Err(err) => Err(err),
        }
    }

    async fn sync_list_v2(&self, serial: &str, remote_dir: &str) -> Result<Vec<SyncEntry>> {
        let mut stream = open_device_service(&self.host, self.port, serial, "sync:").await?;
        write_sync_req(&mut stream, b"LIS2", remote_dir.as_bytes()).await?;

        let mut entries = Vec::new();
        loop {
            let mut id = [0u8; 4];
            stream.read_exact(&mut id).await?;
            match &id {
                b"DNT2" => {
                    let mut body = [0u8; 68];
                    stream.read_exact(&mut body).await?;
                    let mut name_len_buf = [0u8; 4];
                    stream.read_exact(&mut name_len_buf).await?;
                    let name_len = u32::from_le_bytes(name_len_buf) as usize;
                    let mut name_bytes = vec![0u8; name_len];
                    if name_len > 0 {
                        stream.read_exact(&mut name_bytes).await?;
                    }
                    let name = String::from_utf8_lossy(&name_bytes).into_owned();
                    if name == "." || name == ".." {
                        continue;
                    }
                    if let Some(entry) = parse_stat_v2_body(name.clone(), &body) {
                        entries.push(entry);
                    } else {
                        // Even if lstat error != 0 on a broken entry, preserve name with 0 metadata
                        let mode = u32::from_le_bytes(body[20..24].try_into().unwrap_or([0; 4]));
                        let size = u64::from_le_bytes(body[36..44].try_into().unwrap_or([0; 8]));
                        let mtime =
                            i64::from_le_bytes(body[52..60].try_into().unwrap_or([0; 8])).max(0)
                                as u64;
                        entries.push(SyncEntry {
                            name,
                            mode,
                            size,
                            mtime,
                            is_dir: (mode & S_IFMT) == S_IFDIR,
                        });
                    }
                }
                b"DONE" => {
                    // DONE in LIS2 has 72 trailing zero bytes (matching DNT2 header size)
                    let mut pad = [0u8; 72];
                    let _ = stream.read_exact(&mut pad).await;
                    send_sync_quit(&mut stream).await;
                    break;
                }
                b"FAIL" => {
                    let msg = read_sync_fail_msg(&mut stream).await?;
                    return Err(AdbError::Protocol(msg));
                }
                other => {
                    return Err(AdbError::Protocol(format!(
                        "unexpected LIS2 entry header: {:?}",
                        String::from_utf8_lossy(other)
                    )));
                }
            }
        }

        sort_sync_entries(&mut entries);
        Ok(entries)
    }

    async fn sync_list_v1(&self, serial: &str, remote_dir: &str) -> Result<Vec<SyncEntry>> {
        let mut stream = open_device_service(&self.host, self.port, serial, "sync:").await?;
        write_sync_req(&mut stream, b"LIST", remote_dir.as_bytes()).await?;

        let mut entries = Vec::new();
        loop {
            let mut id = [0u8; 4];
            stream.read_exact(&mut id).await?;
            match &id {
                b"DENT" => {
                    let mut hdr = [0u8; 16];
                    stream.read_exact(&mut hdr).await?;
                    let mode = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
                    let size = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as u64;
                    let mtime = u32::from_le_bytes(hdr[8..12].try_into().unwrap()) as u64;
                    let name_len = u32::from_le_bytes(hdr[12..16].try_into().unwrap()) as usize;
                    let mut name_bytes = vec![0u8; name_len];
                    if name_len > 0 {
                        stream.read_exact(&mut name_bytes).await?;
                    }
                    let name = String::from_utf8_lossy(&name_bytes).into_owned();
                    if name == "." || name == ".." {
                        continue;
                    }
                    entries.push(SyncEntry {
                        name,
                        mode,
                        size,
                        mtime,
                        is_dir: (mode & S_IFMT) == S_IFDIR,
                    });
                }
                b"DONE" => {
                    let mut pad = [0u8; 16];
                    let _ = stream.read_exact(&mut pad).await;
                    send_sync_quit(&mut stream).await;
                    break;
                }
                b"FAIL" => {
                    let msg = read_sync_fail_msg(&mut stream).await?;
                    return Err(AdbError::Protocol(msg));
                }
                other => {
                    return Err(AdbError::Protocol(format!(
                        "unexpected LIST entry header: {:?}",
                        String::from_utf8_lossy(other)
                    )));
                }
            }
        }

        sort_sync_entries(&mut entries);
        Ok(entries)
    }

    /// Uploads a local file to `remote_path` using 64KiB `DATA` chunks (`SEND` + `DONE`),
    /// emitting optional progress updates and supporting `CancellationToken`.
    pub async fn sync_push(
        &self,
        serial: &str,
        local: &Path,
        remote_path: &str,
        mode: u32,
        progress: Option<mpsc::Sender<TransferProgress>>,
        cancel: CancellationToken,
    ) -> Result<u64> {
        if cancel.is_cancelled() {
            return Err(AdbError::Cancelled);
        }

        let meta = tokio::fs::metadata(local).await?;
        let total_bytes = meta.len();
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as u32)
            .unwrap_or_else(|| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as u32)
                    .unwrap_or(0)
            });

        self.ensure_server().await?;
        let mut stream = open_device_service(&self.host, self.port, serial, "sync:").await?;

        let spec = format!("{remote_path},{mode}");
        write_sync_req(&mut stream, b"SEND", spec.as_bytes()).await?;

        let mut file = tokio::fs::File::open(local).await?;
        let mut buf = vec![0u8; SYNC_CHUNK_SIZE];
        let mut transferred: u64 = 0;
        let started = Instant::now();

        loop {
            if cancel.is_cancelled() {
                drop(stream);
                return Err(AdbError::Cancelled);
            }

            let n = tokio::select! {
                res = file.read(&mut buf) => res?,
                _ = cancel.cancelled() => {
                    drop(stream);
                    return Err(AdbError::Cancelled);
                }
            };
            if n == 0 {
                break;
            }

            let chunk_len = n as u32;
            stream.write_all(b"DATA").await?;
            stream.write_all(&chunk_len.to_le_bytes()).await?;
            stream.write_all(&buf[..n]).await?;
            transferred += n as u64;

            if let Some(tx) = &progress {
                let elapsed = started.elapsed().as_secs_f64().max(1e-6);
                let _ = tx.try_send(TransferProgress {
                    transferred_bytes: transferred,
                    total_bytes,
                    bytes_per_sec: transferred as f64 / elapsed,
                });
            }
        }

        if cancel.is_cancelled() {
            drop(stream);
            return Err(AdbError::Cancelled);
        }

        stream.write_all(b"DONE").await?;
        stream.write_all(&mtime_secs.to_le_bytes()).await?;
        stream.flush().await?;

        let mut status = [0u8; 4];
        stream.read_exact(&mut status).await?;
        match &status {
            b"OKAY" => {
                let mut len_buf = [0u8; 4];
                stream.read_exact(&mut len_buf).await?;
                let extra_len = u32::from_le_bytes(len_buf) as usize;
                if extra_len > 0 {
                    let mut extra = vec![0u8; extra_len];
                    stream.read_exact(&mut extra).await?;
                }
                send_sync_quit(&mut stream).await;
                Ok(transferred)
            }
            b"FAIL" => {
                let msg = read_sync_fail_msg(&mut stream).await?;
                Err(AdbError::Protocol(msg))
            }
            other => Err(AdbError::Protocol(format!(
                "unexpected SEND completion header: {:?}",
                String::from_utf8_lossy(other)
            ))),
        }
    }

    /// Downloads `remote_path` to `local` using `sync: RECV`, streaming 64KiB chunks
    /// with optional progress updates and `CancellationToken`.
    pub async fn sync_pull(
        &self,
        serial: &str,
        remote_path: &str,
        local: &Path,
        progress: Option<mpsc::Sender<TransferProgress>>,
        cancel: CancellationToken,
    ) -> Result<u64> {
        if cancel.is_cancelled() {
            return Err(AdbError::Cancelled);
        }

        self.ensure_server().await?;
        let total_bytes = self
            .sync_stat(serial, remote_path)
            .await
            .ok()
            .flatten()
            .map(|e| e.size)
            .unwrap_or(0);

        if let Some(parent) = local.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent).await?;
        }

        let mut stream = open_device_service(&self.host, self.port, serial, "sync:").await?;
        write_sync_req(&mut stream, b"RECV", remote_path.as_bytes()).await?;

        let mut file = tokio::fs::File::create(local).await?;
        let mut transferred: u64 = 0;
        let started = Instant::now();
        let mut buf = Vec::new();

        loop {
            if cancel.is_cancelled() {
                drop(file);
                let _ = tokio::fs::remove_file(local).await;
                return Err(AdbError::Cancelled);
            }

            let mut id = [0u8; 4];
            let read_id = tokio::select! {
                res = stream.read_exact(&mut id) => res,
                _ = cancel.cancelled() => {
                    drop(file);
                    let _ = tokio::fs::remove_file(local).await;
                    return Err(AdbError::Cancelled);
                }
            };
            read_id?;

            match &id {
                b"DATA" => {
                    let mut len_buf = [0u8; 4];
                    stream.read_exact(&mut len_buf).await?;
                    let len = u32::from_le_bytes(len_buf) as usize;
                    buf.resize(len, 0);
                    if len > 0 {
                        tokio::select! {
                            res = stream.read_exact(&mut buf) => { res?; }
                            _ = cancel.cancelled() => {
                                drop(file);
                                let _ = tokio::fs::remove_file(local).await;
                                return Err(AdbError::Cancelled);
                            }
                        }
                        file.write_all(&buf).await?;
                        transferred += len as u64;
                    }

                    if let Some(tx) = &progress {
                        let elapsed = started.elapsed().as_secs_f64().max(1e-6);
                        let _ = tx.try_send(TransferProgress {
                            transferred_bytes: transferred,
                            total_bytes: total_bytes.max(transferred),
                            bytes_per_sec: transferred as f64 / elapsed,
                        });
                    }
                }
                b"DONE" => {
                    let mut pad = [0u8; 4];
                    let _ = stream.read_exact(&mut pad).await;
                    file.flush().await?;
                    send_sync_quit(&mut stream).await;
                    return Ok(transferred);
                }
                b"FAIL" => {
                    let msg = read_sync_fail_msg(&mut stream).await?;
                    drop(file);
                    let _ = tokio::fs::remove_file(local).await;
                    return Err(AdbError::Protocol(msg));
                }
                other => {
                    drop(file);
                    let _ = tokio::fs::remove_file(local).await;
                    return Err(AdbError::Protocol(format!(
                        "unexpected RECV packet header: {:?}",
                        String::from_utf8_lossy(other)
                    )));
                }
            }
        }
    }

    /// Creates a remote directory (`mkdir -p`) and verifies exit status.
    pub async fn sync_mkdir(&self, serial: &str, remote_dir: &str) -> Result<()> {
        let cmd = format!("mkdir -p -- {}", shell_quote(remote_dir));
        self.shell_checked(serial, &cmd).await
    }

    /// Removes a remote file or directory (`rm -rf` when `recursive == true`).
    pub async fn sync_remove(
        &self,
        serial: &str,
        remote_path: &str,
        recursive: bool,
    ) -> Result<()> {
        let flag = if recursive { "-rf" } else { "-f" };
        let cmd = format!("rm {flag} -- {}", shell_quote(remote_path));
        self.shell_checked(serial, &cmd).await
    }

    /// Renames or moves a remote file or directory (`mv`).
    pub async fn sync_rename(&self, serial: &str, from: &str, to: &str) -> Result<()> {
        let cmd = format!("mv -- {} {}", shell_quote(from), shell_quote(to));
        self.shell_checked(serial, &cmd).await
    }

    /// Alias for [`AdbClient::sync_rename`] to support move semantics cleanly.
    pub async fn sync_move(&self, serial: &str, from: &str, to: &str) -> Result<()> {
        self.sync_rename(serial, from, to).await
    }

    pub(crate) async fn shell_checked(&self, serial: &str, cmd: &str) -> Result<()> {
        let wrapped = format!("({cmd}) 2>&1; printf '\\n__ESCRCPY_EC:%d' $?");
        let out = self.shell_exec(serial, &wrapped).await?;
        let trimmed = out.trim_end();
        if let Some((body, code_str)) = trimmed.rsplit_once("__ESCRCPY_EC:") {
            let code: i32 = code_str.trim().parse().unwrap_or(1);
            if code == 0 {
                return Ok(());
            }
            let msg = body.trim();
            return Err(AdbError::Protocol(if msg.is_empty() {
                format!("command '{cmd}' exited with code {code}")
            } else {
                msg.to_string()
            }));
        }
        Ok(())
    }
}

fn sort_sync_entries(entries: &mut [SyncEntry]) {
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}
