use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::types::{PlatformError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayMenuItemSpec {
    Action {
        id: String,
        label: String,
        enabled: bool,
    },
    Separator,
}

#[derive(Debug, Clone)]
pub struct TrayConfig {
    pub tooltip: String,
    pub icon_rgba: Option<(Vec<u8>, u32, u32)>,
    pub menu_items: Vec<TrayMenuItemSpec>,
}

impl Default for TrayConfig {
    fn default() -> Self {
        Self {
            tooltip: "escrcpy-rs".to_string(),
            icon_rgba: None,
            menu_items: vec![
                TrayMenuItemSpec::Action {
                    id: "show".to_string(),
                    label: "Show Window".to_string(),
                    enabled: true,
                },
                TrayMenuItemSpec::Separator,
                TrayMenuItemSpec::Action {
                    id: "quit".to_string(),
                    label: "Quit".to_string(),
                    enabled: true,
                },
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEvent {
    Activate,
    DoubleClick,
    MenuAction(String),
}

enum TrayCommand {
    SetTooltip(String),
    SetVisible(bool),
    SetMenu(Vec<TrayMenuItemSpec>),
    Shutdown,
}

/// Cross-platform system tray manager wrapping `tray-icon` 0.28
/// (`ksni` on Linux, `muda-common-controls-v6` on Windows).
///
/// Runs on a dedicated worker thread so it is `Send + Sync` and gracefully degrades
/// to an inactive no-op state in headless environments (e.g. missing D-Bus tray).
pub struct TrayManager {
    active: Arc<AtomicBool>,
    cmd_tx: Option<Sender<TrayCommand>>,
    #[cfg(windows)]
    thread_id: u32,
    worker: Option<JoinHandle<()>>,
}

impl TrayManager {
    /// Creates a tray manager, gracefully degrading to an inactive no-op handle if
    /// the host environment has no system tray / D-Bus session.
    pub fn new(config: TrayConfig) -> Self {
        match Self::try_new(config) {
            Ok(mgr) => mgr,
            Err(err) => {
                tracing::warn!("System tray unavailable (running headless/fallback): {err}");
                Self::inactive()
            }
        }
    }

    /// Creates an explicitly inactive tray manager (useful in tests or `--mcp-stdio` mode).
    pub fn inactive() -> Self {
        Self {
            active: Arc::new(AtomicBool::new(false)),
            cmd_tx: None,
            #[cfg(windows)]
            thread_id: 0,
            worker: None,
        }
    }

    /// Attempts to initialize the native tray icon, returning `Err` if the tray backend fails.
    pub fn try_new(config: TrayConfig) -> Result<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<TrayCommand>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<std::result::Result<u32, String>>(1);
        let active = Arc::new(AtomicBool::new(false));
        let active_clone = Arc::clone(&active);

        let worker = std::thread::Builder::new()
            .name("escrcpy-tray".to_string())
            .spawn(move || {
                run_tray_thread(config, cmd_rx, ready_tx, active_clone);
            })
            .map_err(PlatformError::Io)?;

        match ready_rx.recv() {
            Ok(Ok(_tid)) => Ok(Self {
                active,
                cmd_tx: Some(cmd_tx),
                #[cfg(windows)]
                thread_id: _tid,
                worker: Some(worker),
            }),
            Ok(Err(msg)) => {
                let _ = worker.join();
                Err(PlatformError::Win32(msg))
            }
            Err(_) => {
                let _ = worker.join();
                Err(PlatformError::Win32(
                    "tray worker exited before initialization".to_string(),
                ))
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn set_tooltip(&self, tooltip: impl Into<String>) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(TrayCommand::SetTooltip(tooltip.into()));
            self.wake_worker();
        }
    }

    pub fn set_visible(&self, visible: bool) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(TrayCommand::SetVisible(visible));
            self.wake_worker();
        }
    }

    pub fn set_menu(&self, items: Vec<TrayMenuItemSpec>) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(TrayCommand::SetMenu(items));
            self.wake_worker();
        }
    }

    /// Drains one pending tray or menu event without blocking.
    pub fn try_recv_event(&self) -> Option<TrayEvent> {
        if !self.is_active() {
            return None;
        }
        if let Ok(ev) = MenuEvent::receiver().try_recv() {
            return Some(TrayEvent::MenuAction(ev.id().0.clone()));
        }
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            match ev {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    ..
                } => return Some(TrayEvent::Activate),
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => return Some(TrayEvent::DoubleClick),
                _ => {}
            }
        }
        None
    }

    pub fn shutdown(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(TrayCommand::Shutdown);
        }
        #[cfg(windows)]
        if self.thread_id != 0 {
            crate::win32::post_thread_quit(self.thread_id);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.active.store(false, Ordering::Release);
    }

    fn wake_worker(&self) {
        #[cfg(windows)]
        if self.thread_id != 0 {
            crate::win32::post_thread_wake(self.thread_id);
        }
    }
}

impl Drop for TrayManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn default_tray_rgba() -> (Vec<u8>, u32, u32) {
    let w = 16u32;
    let h = 16u32;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let border = x == 0 || y == 0 || x == w - 1 || y == h - 1;
            if border {
                rgba.extend_from_slice(&[255, 255, 255, 230]);
            } else {
                rgba.extend_from_slice(&[10, 132, 255, 240]);
            }
        }
    }
    (rgba, w, h)
}

fn build_menu(items: &[TrayMenuItemSpec]) -> std::result::Result<Menu, String> {
    let menu = Menu::new();
    for spec in items {
        match spec {
            TrayMenuItemSpec::Action { id, label, enabled } => {
                let item = MenuItem::with_id(id.clone(), label.clone(), *enabled, None);
                menu.append(&item).map_err(|e| e.to_string())?;
            }
            TrayMenuItemSpec::Separator => {
                let sep = PredefinedMenuItem::separator();
                menu.append(&sep).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(menu)
}

fn build_tray_icon(config: &TrayConfig) -> std::result::Result<TrayIcon, String> {
    let (rgba, w, h) = config.icon_rgba.clone().unwrap_or_else(default_tray_rgba);
    let icon = Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?;
    let menu = build_menu(&config.menu_items)?;

    TrayIconBuilder::new()
        .with_tooltip(&config.tooltip)
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .build()
        .map_err(|e| e.to_string())
}

fn apply_command(tray: &TrayIcon, cmd: TrayCommand) -> bool {
    match cmd {
        TrayCommand::SetTooltip(tip) => {
            let _ = tray.set_tooltip(Some(tip));
            true
        }
        TrayCommand::SetVisible(vis) => {
            let _ = tray.set_visible(vis);
            true
        }
        TrayCommand::SetMenu(items) => {
            if let Ok(menu) = build_menu(&items) {
                tray.set_menu(Some(Box::new(menu)));
            }
            true
        }
        TrayCommand::Shutdown => false,
    }
}

#[cfg(not(windows))]
fn run_tray_thread(
    config: TrayConfig,
    cmd_rx: Receiver<TrayCommand>,
    ready_tx: mpsc::SyncSender<std::result::Result<u32, String>>,
    active: Arc<AtomicBool>,
) {
    let tray = match build_tray_icon(&config) {
        Ok(t) => t,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };
    active.store(true, Ordering::Release);
    let _ = ready_tx.send(Ok(0));

    while let Ok(cmd) = cmd_rx.recv() {
        if !apply_command(&tray, cmd) {
            break;
        }
    }
    active.store(false, Ordering::Release);
}

#[cfg(windows)]
fn run_tray_thread(
    config: TrayConfig,
    cmd_rx: Receiver<TrayCommand>,
    ready_tx: mpsc::SyncSender<std::result::Result<u32, String>>,
    active: Arc<AtomicBool>,
) {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, TranslateMessage, WM_USER,
    };

    let tid = unsafe { GetCurrentThreadId() };
    let mut dummy = MSG::default();
    unsafe {
        let _ = PeekMessageW(&mut dummy, None, WM_USER, WM_USER, PM_NOREMOVE);
    }

    let tray = match build_tray_icon(&config) {
        Ok(t) => t,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };
    active.store(true, Ordering::Release);
    let _ = ready_tx.send(Ok(tid));

    let mut msg = MSG::default();
    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            if !apply_command(&tray, cmd) {
                active.store(false, Ordering::Release);
                return;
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
    active.store(false, Ordering::Release);
}
