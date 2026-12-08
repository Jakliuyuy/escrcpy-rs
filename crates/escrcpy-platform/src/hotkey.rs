use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::types::{PlatformError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeySpec {
    pub id: String,
    pub accelerator: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyEvent {
    pub id: String,
    pub pressed: bool,
}

/// Global hotkey manager:
/// - On Windows: backed by `global-hotkey` 0.11 on a dedicated Win32 message-pump thread.
/// - On Linux/macOS: clean in-memory no-op fallback (avoids `libxdo` dependency).
pub struct GlobalHotkeyManager {
    #[cfg(windows)]
    inner: windows_impl::WinHotkeyWorker,
    #[cfg(not(windows))]
    registered: Arc<Mutex<HashMap<String, String>>>,
}

impl GlobalHotkeyManager {
    pub fn new() -> Result<Self> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: windows_impl::WinHotkeyWorker::spawn()?,
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self {
                registered: Arc::new(Mutex::new(HashMap::new())),
            })
        }
    }

    pub fn register(&self, id: impl Into<String>, accelerator: impl Into<String>) -> Result<()> {
        let id = id.into();
        let accelerator = accelerator.into();
        if id.trim().is_empty() || accelerator.trim().is_empty() {
            return Err(PlatformError::Win32(
                "hotkey id and accelerator must be non-empty".to_string(),
            ));
        }

        #[cfg(windows)]
        {
            self.inner.register(id, accelerator)
        }
        #[cfg(not(windows))]
        {
            let mut map = self
                .registered
                .lock()
                .map_err(|_| PlatformError::Win32("hotkey mutex poisoned".to_string()))?;
            map.insert(id, accelerator);
            Ok(())
        }
    }

    pub fn unregister(&self, id: &str) -> Result<()> {
        #[cfg(windows)]
        {
            self.inner.unregister(id)
        }
        #[cfg(not(windows))]
        {
            let mut map = self
                .registered
                .lock()
                .map_err(|_| PlatformError::Win32("hotkey mutex poisoned".to_string()))?;
            map.remove(id);
            Ok(())
        }
    }

    pub fn list_registered(&self) -> Vec<HotkeySpec> {
        #[cfg(windows)]
        {
            self.inner.list_registered()
        }
        #[cfg(not(windows))]
        {
            self.registered
                .lock()
                .map(|m| {
                    m.iter()
                        .map(|(id, accelerator)| HotkeySpec {
                            id: id.clone(),
                            accelerator: accelerator.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
    }

    pub fn try_recv_event(&self) -> Option<HotkeyEvent> {
        #[cfg(windows)]
        {
            self.inner.try_recv_event()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use global_hotkey::hotkey::HotKey;
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use std::str::FromStr;
    use std::sync::mpsc::{self, Sender};
    use std::thread::JoinHandle;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, TranslateMessage, WM_USER,
    };

    enum Cmd {
        Register {
            id: String,
            accel: String,
            reply: Sender<Result<()>>,
        },
        Unregister {
            id: String,
            reply: Sender<Result<()>>,
        },
        Shutdown,
    }

    pub(super) struct WinHotkeyWorker {
        thread_id: u32,
        cmd_tx: Sender<Cmd>,
        join: Option<JoinHandle<()>>,
        registry: Arc<Mutex<HashMap<String, String>>>,
        id_map: Arc<Mutex<HashMap<u32, String>>>,
    }

    impl WinHotkeyWorker {
        pub(super) fn spawn() -> Result<Self> {
            let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32>>(1);
            let registry = Arc::new(Mutex::new(HashMap::new()));
            let id_map = Arc::new(Mutex::new(HashMap::new()));
            let registry_clone = Arc::clone(&registry);
            let id_map_clone = Arc::clone(&id_map);

            let join = std::thread::Builder::new()
                .name("escrcpy-hotkey".to_string())
                .spawn(move || {
                    let tid = unsafe { GetCurrentThreadId() };
                    let mut dummy = MSG::default();
                    unsafe {
                        let _ = PeekMessageW(&mut dummy, None, WM_USER, WM_USER, PM_NOREMOVE);
                    }

                    let manager = match GlobalHotKeyManager::new() {
                        Ok(m) => m,
                        Err(e) => {
                            let _ = ready_tx.send(Err(PlatformError::Win32(e.to_string())));
                            return;
                        }
                    };
                    let _ = ready_tx.send(Ok(tid));

                    let mut hotkeys: HashMap<String, HotKey> = HashMap::new();
                    let mut msg = MSG::default();
                    loop {
                        while let Ok(cmd) = cmd_rx.try_recv() {
                            match cmd {
                                Cmd::Register { id, accel, reply } => {
                                    let res = (|| {
                                        let hk = HotKey::from_str(&accel).map_err(|e| {
                                            PlatformError::Win32(format!(
                                                "invalid hotkey '{accel}': {e}"
                                            ))
                                        })?;
                                        if let Some(prev) = hotkeys.remove(&id) {
                                            let _ = manager.unregister(prev);
                                            if let Ok(mut im) = id_map_clone.lock() {
                                                im.remove(&prev.id());
                                            }
                                        }
                                        manager
                                            .register(hk)
                                            .map_err(|e| PlatformError::Win32(e.to_string()))?;
                                        if let Ok(mut im) = id_map_clone.lock() {
                                            im.insert(hk.id(), id.clone());
                                        }
                                        if let Ok(mut reg) = registry_clone.lock() {
                                            reg.insert(id.clone(), accel);
                                        }
                                        hotkeys.insert(id, hk);
                                        Ok(())
                                    })();
                                    let _ = reply.send(res);
                                }
                                Cmd::Unregister { id, reply } => {
                                    let res = if let Some(hk) = hotkeys.remove(&id) {
                                        if let Ok(mut im) = id_map_clone.lock() {
                                            im.remove(&hk.id());
                                        }
                                        if let Ok(mut reg) = registry_clone.lock() {
                                            reg.remove(&id);
                                        }
                                        manager
                                            .unregister(hk)
                                            .map_err(|e| PlatformError::Win32(e.to_string()))
                                    } else {
                                        Ok(())
                                    };
                                    let _ = reply.send(res);
                                }
                                Cmd::Shutdown => {
                                    for (_, hk) in hotkeys.drain() {
                                        let _ = manager.unregister(hk);
                                    }
                                    return;
                                }
                            }
                        }

                        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                        if ret.0 <= 0 {
                            break;
                        }
                        unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }

                    for (_, hk) in hotkeys.drain() {
                        let _ = manager.unregister(hk);
                    }
                })
                .map_err(PlatformError::Io)?;

            let thread_id = match ready_rx.recv() {
                Ok(Ok(tid)) => tid,
                Ok(Err(e)) => {
                    let _ = join.join();
                    return Err(e);
                }
                Err(_) => {
                    let _ = join.join();
                    return Err(PlatformError::Win32(
                        "hotkey worker exited during startup".to_string(),
                    ));
                }
            };

            Ok(Self {
                thread_id,
                cmd_tx,
                join: Some(join),
                registry,
                id_map,
            })
        }

        pub(super) fn register(&self, id: String, accel: String) -> Result<()> {
            let (tx, rx) = mpsc::channel();
            self.cmd_tx
                .send(Cmd::Register {
                    id,
                    accel,
                    reply: tx,
                })
                .map_err(|_| PlatformError::Win32("hotkey thread closed".to_string()))?;
            crate::win32::post_thread_wake(self.thread_id);
            rx.recv()
                .map_err(|_| PlatformError::Win32("hotkey reply lost".to_string()))?
        }

        pub(super) fn unregister(&self, id: &str) -> Result<()> {
            let (tx, rx) = mpsc::channel();
            self.cmd_tx
                .send(Cmd::Unregister {
                    id: id.to_string(),
                    reply: tx,
                })
                .map_err(|_| PlatformError::Win32("hotkey thread closed".to_string()))?;
            crate::win32::post_thread_wake(self.thread_id);
            rx.recv()
                .map_err(|_| PlatformError::Win32("hotkey reply lost".to_string()))?
        }

        pub(super) fn list_registered(&self) -> Vec<HotkeySpec> {
            self.registry
                .lock()
                .map(|m| {
                    m.iter()
                        .map(|(id, accelerator)| HotkeySpec {
                            id: id.clone(),
                            accelerator: accelerator.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default()
        }

        pub(super) fn try_recv_event(&self) -> Option<HotkeyEvent> {
            while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
                let id_opt = self
                    .id_map
                    .lock()
                    .ok()
                    .and_then(|map| map.get(&ev.id()).cloned());
                if let Some(id) = id_opt {
                    return Some(HotkeyEvent {
                        id,
                        pressed: ev.state() == HotKeyState::Pressed,
                    });
                }
            }
            None
        }
    }

    impl Drop for WinHotkeyWorker {
        fn drop(&mut self) {
            let _ = self.cmd_tx.send(Cmd::Shutdown);
            if self.thread_id != 0 {
                crate::win32::post_thread_quit(self.thread_id);
            }
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }
}
