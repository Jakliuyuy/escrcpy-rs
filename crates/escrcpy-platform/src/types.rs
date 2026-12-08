use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

pub use escrcpy_config::WinBackdropMaterial;
use tokio::sync::mpsc;

pub type BackdropMaterial = WinBackdropMaterial;
pub type Result<T> = std::result::Result<T, PlatformError>;

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("Win32 error: {0}")]
    Win32(String),
    #[error("Target window for PID {0} not found")]
    WindowNotFound(u32),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Platform feature unsupported: {0}")]
    Unsupported(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WindowBounds {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(&self) -> i32 {
        self.x.saturating_add(self.width as i32)
    }

    pub const fn bottom(&self) -> i32 {
        self.y.saturating_add(self.height as i32)
    }

    pub const fn center(&self) -> (i32, i32) {
        (
            self.x.saturating_add((self.width / 2) as i32),
            self.y.saturating_add((self.height / 2) as i32),
        )
    }

    pub const fn contains_point(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    /// Converts physical Win32 pixels to Iced logical coordinates using `dpi` (`96` = 1.0x).
    pub fn to_logical(&self, dpi: u32) -> (f32, f32, f32, f32) {
        let scale = dpi_to_scale(dpi);
        (
            self.x as f32 / scale,
            self.y as f32 / scale,
            self.width as f32 / scale,
            self.height as f32 / scale,
        )
    }

    /// Converts Iced logical coordinates to physical Win32 pixels using `dpi` (`96` = 1.0x).
    pub fn from_logical(x: f32, y: f32, width: f32, height: f32, dpi: u32) -> Self {
        let scale = dpi_to_scale(dpi);
        Self {
            x: (x * scale).round() as i32,
            y: (y * scale).round() as i32,
            width: (width.max(0.0) * scale).round() as u32,
            height: (height.max(0.0) * scale).round() as u32,
        }
    }

    /// Clamps `self` so it stays completely inside `work_area`.
    pub fn clamp_to_work_area(&self, work_area: WindowBounds) -> Self {
        let w = self.width.min(work_area.width);
        let h = self.height.min(work_area.height);
        let max_x = work_area.right().saturating_sub(w as i32);
        let max_y = work_area.bottom().saturating_sub(h as i32);
        Self {
            x: self.x.clamp(work_area.x, max_x.max(work_area.x)),
            y: self.y.clamp(work_area.y, max_y.max(work_area.y)),
            width: w,
            height: h,
        }
    }
}

/// Converts a Win32 DPI value (where `96` is 100% scale) into a scale factor.
pub fn dpi_to_scale(dpi: u32) -> f32 {
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DockEdge {
    Left,
    Right,
    Top,
    #[default]
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowEvent {
    MovedOrResized {
        pid: u32,
        bounds: WindowBounds,
        dpi: u32,
    },
    ForegroundChanged {
        pid: u32,
        is_foreground: bool,
    },
    Closed {
        pid: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LowLevelInputEvent {
    KeyDown { vk_code: u32, scan_code: u32 },
    KeyUp { vk_code: u32, scan_code: u32 },
    MouseMoveDelta { dx: i32, dy: i32 },
    MouseButton { button: u8, pressed: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookDecision {
    PassThrough,
    Consume,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HookFilter {
    pub watched_vks: Vec<u32>,
    pub capture_mouse_look: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutSpec {
    pub name: String,
    pub target: PathBuf,
    pub args: String,
    pub icon: Option<PathBuf>,
    pub working_dir: Option<PathBuf>,
    pub description: Option<String>,
}

impl ShortcutSpec {
    pub fn new(
        name: impl Into<String>,
        target: impl Into<PathBuf>,
        args: impl Into<String>,
        icon: Option<PathBuf>,
    ) -> Self {
        Self {
            name: name.into(),
            target: target.into(),
            args: args.into(),
            icon,
            working_dir: None,
            description: None,
        }
    }
}

/// RAII handle for an active window-watching hook thread.
///
/// Dropping this handle signals the pump thread (`WM_QUIT` on Win32) and joins it
/// so `UnhookWinEvent` always executes on the exact thread that installed the hook.
#[derive(Debug)]
pub struct WatchHandle {
    pub pid: u32,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) thread_id: u32,
    pub(crate) stop_flag: Arc<AtomicBool>,
    pub(crate) join_handle: Option<JoinHandle<()>>,
}

impl WatchHandle {
    pub fn is_active(&self) -> bool {
        !self.stop_flag.load(Ordering::Acquire)
            && self
                .join_handle
                .as_ref()
                .is_some_and(|h| !h.is_finished())
    }

    pub fn stop(&mut self) {
        if self.stop_flag.swap(true, Ordering::AcqRel) {
            if let Some(handle) = self.join_handle.take() {
                let _ = handle.join();
            }
            return;
        }
        #[cfg(windows)]
        if self.thread_id != 0 {
            crate::win32::post_thread_quit(self.thread_id);
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug)]
pub(crate) struct EmbeddedGuard {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) child_hwnd: isize,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) orig_parent: isize,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) orig_style: isize,
    pub(crate) detached: AtomicBool,
}

impl Drop for EmbeddedGuard {
    fn drop(&mut self) {
        if !self.detached.swap(true, Ordering::AcqRel) {
            #[cfg(windows)]
            {
                let _ = crate::win32::restore_embedded_window(
                    self.child_hwnd,
                    self.orig_parent,
                    self.orig_style,
                    None,
                );
            }
        }
    }
}

/// Handle representing a child window reparented into a host `parent_hwnd`.
///
/// Calling `pop_out`, `PlatformWindowHost::detach_window`, or dropping the last clone
/// restores the original window parent and Win32 styles cleanly.
#[derive(Debug, Clone)]
pub struct EmbeddedHandle {
    pub child_hwnd: isize,
    pub parent_hwnd: isize,
    pub orig_style: isize,
    pub(crate) guard: Option<Arc<EmbeddedGuard>>,
}

impl EmbeddedHandle {
    pub fn resize(&self, rect: WindowBounds) -> Result<()> {
        crate::resize_embedded_window(self, rect)
    }

    pub fn pop_out(&self, restore_bounds: Option<WindowBounds>) -> Result<()> {
        if let Some(guard) = &self.guard {
            if guard.detached.swap(true, Ordering::AcqRel) {
                return Ok(());
            }
            #[cfg(windows)]
            {
                return crate::win32::restore_embedded_window(
                    guard.child_hwnd,
                    guard.orig_parent,
                    guard.orig_style,
                    restore_bounds,
                );
            }
            #[cfg(not(windows))]
            {
                let _ = restore_bounds;
                return Err(PlatformError::Unsupported(
                    "embedded window detach requires Windows".to_string(),
                ));
            }
        }
        #[cfg(windows)]
        {
            crate::win32::restore_embedded_window(
                self.child_hwnd,
                0,
                self.orig_style,
                restore_bounds,
            )
        }
        #[cfg(not(windows))]
        {
            let _ = restore_bounds;
            Err(PlatformError::Unsupported(
                "embedded window detach requires Windows".to_string(),
            ))
        }
    }
}

/// RAII handle for an active low-level keyboard/mouse input hook (`WH_KEYBOARD_LL` + `WH_MOUSE_LL`).
///
/// Dropping this handle posts `WM_QUIT` to the hook pump thread and joins it so
/// `UnhookWindowsHookEx` is guaranteed to execute on the hook thread even during unwind.
#[derive(Debug)]
pub struct InputHookHandle {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) thread_id: u32,
    pub(crate) stop_flag: Arc<AtomicBool>,
    pub(crate) join_handle: Option<JoinHandle<()>>,
    pub(crate) is_noop: bool,
}

impl InputHookHandle {
    pub fn noop() -> Self {
        Self {
            thread_id: 0,
            stop_flag: Arc::new(AtomicBool::new(false)),
            join_handle: None,
            is_noop: true,
        }
    }

    pub fn is_noop(&self) -> bool {
        self.is_noop
    }

    pub fn is_active(&self) -> bool {
        !self.stop_flag.load(Ordering::Acquire)
            && (self.is_noop
                || self
                    .join_handle
                    .as_ref()
                    .is_some_and(|h| !h.is_finished()))
    }

    pub fn stop(&mut self) {
        if self.stop_flag.swap(true, Ordering::AcqRel) {
            if let Some(handle) = self.join_handle.take() {
                let _ = handle.join();
            }
            return;
        }
        #[cfg(windows)]
        if self.thread_id != 0 {
            crate::win32::post_thread_quit(self.thread_id);
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for InputHookHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub trait PlatformWindowHost: Send + Sync {
    fn watch_process_window(
        &self,
        pid: u32,
        tx: mpsc::UnboundedSender<WindowEvent>,
    ) -> Result<WatchHandle>;
    fn embed_window(
        &self,
        child_pid: u32,
        parent_hwnd: isize,
        rect: WindowBounds,
    ) -> Result<EmbeddedHandle>;
    fn detach_window(
        &self,
        handle: EmbeddedHandle,
        restore_bounds: WindowBounds,
    ) -> Result<()>;
    fn resize_embedded(&self, handle: EmbeddedHandle, rect: WindowBounds) -> Result<()>;
    fn set_always_on_top(&self, hwnd: isize, on_top: bool) -> Result<()>;
    fn set_click_through(&self, hwnd: isize, enabled: bool) -> Result<()>;
    fn apply_win11_material(
        &self,
        hwnd: isize,
        material: WinBackdropMaterial,
        dark: bool,
    ) -> Result<()>;
    fn install_input_hook(
        &self,
        target_pid: u32,
        overlay_hwnd: isize,
        filter: HookFilter,
        callback: Arc<dyn Fn(LowLevelInputEvent) -> HookDecision + Send + Sync>,
    ) -> Result<InputHookHandle>;
    fn work_areas(&self) -> Vec<WindowBounds>;
    fn create_desktop_shortcut(
        &self,
        name: &str,
        target: &Path,
        args: &str,
        icon: Option<&Path>,
    ) -> Result<PathBuf>;
}
