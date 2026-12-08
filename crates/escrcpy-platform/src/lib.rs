//! Win32 & cross-platform window hosting, hooks, tray, hotkeys & shortcuts (Milestone M3c).

pub mod auto_hide;
#[cfg(not(windows))]
mod fallback;
pub mod hotkey;
pub mod tray;
pub mod types;
#[cfg(windows)]
mod win32;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;

pub use auto_hide::{AutoHideConfig, AutoHideState, EdgeAutoHideController};
pub use hotkey::{GlobalHotkeyManager, HotkeyEvent, HotkeySpec};
pub use tray::{TrayConfig, TrayEvent, TrayManager, TrayMenuItemSpec};
pub use types::{
    BackdropMaterial, DockEdge, EmbeddedHandle, HookDecision, HookFilter, InputHookHandle,
    LowLevelInputEvent, PlatformError, PlatformWindowHost, Result, ShortcutSpec, WatchHandle,
    WinBackdropMaterial, WindowBounds, WindowEvent, dpi_to_scale,
};

#[cfg(windows)]
use win32 as imp;
#[cfg(not(windows))]
use fallback as imp;

pub fn crate_name() -> &'static str {
    "escrcpy-platform"
}

pub fn find_scrcpy_window(pid: u32, title_hint: Option<&str>) -> Result<(isize, WindowBounds)> {
    imp::find_scrcpy_window(pid, title_hint)
}

pub fn watch_window<F>(pid: u32, callback: F) -> Result<WatchHandle>
where
    F: FnMut(WindowEvent) + Send + 'static,
{
    imp::watch_window(pid, callback)
}

pub fn embed_child_window(
    child_hwnd: isize,
    parent_hwnd: isize,
    rect: WindowBounds,
) -> Result<EmbeddedHandle> {
    imp::embed_child_window(child_hwnd, parent_hwnd, rect)
}

pub fn resize_embedded_window(handle: &EmbeddedHandle, rect: WindowBounds) -> Result<()> {
    imp::resize_embedded(handle, rect)
}

pub fn set_always_on_top(hwnd: isize, on_top: bool) -> Result<()> {
    imp::set_always_on_top(hwnd, on_top)
}

pub fn set_click_through(hwnd: isize, enabled: bool) -> Result<()> {
    imp::set_click_through(hwnd, enabled)
}

pub fn apply_backdrop_material(
    hwnd: isize,
    material: BackdropMaterial,
    dark: bool,
) -> Result<()> {
    imp::apply_backdrop_material(hwnd, material, dark)
}

pub fn install_input_hook(
    target_pid: u32,
    overlay_hwnd: isize,
    filter: HookFilter,
    callback: Arc<dyn Fn(LowLevelInputEvent) -> HookDecision + Send + Sync>,
) -> Result<InputHookHandle> {
    imp::install_input_hook(target_pid, overlay_hwnd, filter, callback)
}

pub fn get_dpi_for_window(hwnd: isize) -> u32 {
    imp::get_dpi_for_window(hwnd)
}

pub fn get_dpi_scale(hwnd: isize) -> f32 {
    imp::get_dpi_scale(hwnd)
}

pub fn list_monitor_work_areas() -> Vec<WindowBounds> {
    imp::list_monitor_work_areas()
}

pub fn create_desktop_shortcut(spec: &ShortcutSpec) -> Result<PathBuf> {
    imp::create_desktop_shortcut(spec)
}

pub fn create_shortcut_in_dir(dir: &Path, spec: &ShortcutSpec) -> Result<PathBuf> {
    imp::create_shortcut_in_dir(dir, spec)
}

#[cfg(not(windows))]
pub fn format_desktop_entry(spec: &ShortcutSpec) -> String {
    fallback::format_desktop_entry(spec)
}

/// Default platform host implementing [`PlatformWindowHost`] for the active OS.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativePlatformHost;

impl NativePlatformHost {
    pub const fn new() -> Self {
        Self
    }
}

impl PlatformWindowHost for NativePlatformHost {
    fn watch_process_window(
        &self,
        pid: u32,
        tx: mpsc::UnboundedSender<WindowEvent>,
    ) -> Result<WatchHandle> {
        imp::watch_window(pid, move |ev| {
            let _ = tx.send(ev);
        })
    }

    fn embed_window(
        &self,
        child_pid: u32,
        parent_hwnd: isize,
        rect: WindowBounds,
    ) -> Result<EmbeddedHandle> {
        imp::embed_window(child_pid, parent_hwnd, rect)
    }

    fn detach_window(
        &self,
        handle: EmbeddedHandle,
        restore_bounds: WindowBounds,
    ) -> Result<()> {
        imp::detach_window(handle, restore_bounds)
    }

    fn resize_embedded(&self, handle: EmbeddedHandle, rect: WindowBounds) -> Result<()> {
        imp::resize_embedded(&handle, rect)
    }

    fn set_always_on_top(&self, hwnd: isize, on_top: bool) -> Result<()> {
        imp::set_always_on_top(hwnd, on_top)
    }

    fn set_click_through(&self, hwnd: isize, enabled: bool) -> Result<()> {
        imp::set_click_through(hwnd, enabled)
    }

    fn apply_win11_material(
        &self,
        hwnd: isize,
        material: WinBackdropMaterial,
        dark: bool,
    ) -> Result<()> {
        imp::apply_backdrop_material(hwnd, material, dark)
    }

    fn install_input_hook(
        &self,
        target_pid: u32,
        overlay_hwnd: isize,
        filter: HookFilter,
        callback: Arc<dyn Fn(LowLevelInputEvent) -> HookDecision + Send + Sync>,
    ) -> Result<InputHookHandle> {
        imp::install_input_hook(target_pid, overlay_hwnd, filter, callback)
    }

    fn work_areas(&self) -> Vec<WindowBounds> {
        imp::list_monitor_work_areas()
    }

    fn create_desktop_shortcut(
        &self,
        name: &str,
        target: &Path,
        args: &str,
        icon: Option<&Path>,
    ) -> Result<PathBuf> {
        let spec = ShortcutSpec::new(name, target, args, icon.map(Path::to_path_buf));
        imp::create_desktop_shortcut(&spec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "escrcpy-platform-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn dpi_and_coordinate_conversions() {
        assert!((dpi_to_scale(0) - 1.0).abs() < f32::EPSILON);
        assert!((dpi_to_scale(96) - 1.0).abs() < f32::EPSILON);
        assert!((dpi_to_scale(144) - 1.5).abs() < f32::EPSILON);
        assert!((dpi_to_scale(192) - 2.0).abs() < f32::EPSILON);

        let physical = WindowBounds::new(300, 150, 900, 1800);
        let (lx, ly, lw, lh) = physical.to_logical(144);
        assert!((lx - 200.0).abs() < 0.01);
        assert!((ly - 100.0).abs() < 0.01);
        assert!((lw - 600.0).abs() < 0.01);
        assert!((lh - 1200.0).abs() < 0.01);

        let round_trip = WindowBounds::from_logical(lx, ly, lw, lh, 144);
        assert_eq!(round_trip, physical);

        let work = WindowBounds::new(0, 0, 1920, 1040);
        let offscreen = WindowBounds::new(1800, 900, 400, 300).clamp_to_work_area(work);
        assert_eq!(offscreen, WindowBounds::new(1520, 740, 400, 300));
    }

    #[test]
    fn edge_auto_hide_detects_edges_and_transitions() {
        let work = WindowBounds::new(0, 0, 1920, 1040);
        assert_eq!(
            EdgeAutoHideController::detect_dock_edge(WindowBounds::new(8, 200, 64, 420), work, 10),
            DockEdge::Left
        );
        assert_eq!(
            EdgeAutoHideController::detect_dock_edge(
                WindowBounds::new(1852, 200, 64, 420),
                work,
                10
            ),
            DockEdge::Right
        );
        assert_eq!(
            EdgeAutoHideController::detect_dock_edge(WindowBounds::new(500, 6, 480, 56), work, 10),
            DockEdge::Top
        );
        assert_eq!(
            EdgeAutoHideController::detect_dock_edge(
                WindowBounds::new(400, 300, 64, 420),
                work,
                10
            ),
            DockEdge::None
        );

        let t0 = Instant::now();
        let mut ctrl = EdgeAutoHideController::new(AutoHideConfig {
            snap_threshold_px: 10,
            visible_lip_px: 2,
            slide_duration: Duration::from_millis(200),
            hover_dwell: Duration::from_millis(100),
            leave_cooldown: Duration::from_millis(300),
            reduce_motion: false,
        });

        let docked = WindowBounds::new(0, 200, 60, 400);
        assert_eq!(ctrl.update_dock_from_bounds(docked, work, t0), DockEdge::Left);
        assert_eq!(ctrl.state(), AutoHideState::Visible);

        // Pointer leaves -> stays visible until cooldown expires, then slides to Hidden with 2px lip
        ctrl.on_pointer_leave(t0);
        assert_eq!(ctrl.tick(t0 + Duration::from_millis(200)), AutoHideState::Visible);
        assert_eq!(ctrl.tick(t0 + Duration::from_millis(300)), AutoHideState::Hidden);

        // Mid-animation at +100ms (50% of 200ms slide)
        let mid = ctrl.compute_bounds(docked, work, t0 + Duration::from_millis(400));
        assert!(mid.x < docked.x && mid.x > -58);

        // End of slide animation at +200ms -> only 2px lip exposed (x = 0 - 60 + 2 = -58)
        let hidden = ctrl.compute_bounds(docked, work, t0 + Duration::from_millis(550));
        assert_eq!(hidden.x, -58);
        assert_eq!(hidden.width, 60);

        // Hover enters -> Peeking, then after dwell -> Visible
        let t_enter = t0 + Duration::from_millis(600);
        ctrl.on_pointer_enter(t_enter);
        assert_eq!(ctrl.state(), AutoHideState::Peeking);
        assert_eq!(
            ctrl.tick(t_enter + Duration::from_millis(100)),
            AutoHideState::Visible
        );
        let restored = ctrl.compute_bounds(docked, work, t_enter + Duration::from_millis(350));
        assert_eq!(restored, docked);
    }

    #[test]
    fn edge_auto_hide_reduce_motion_and_pinned() {
        let work = WindowBounds::new(0, 0, 1920, 1040);
        let docked = WindowBounds::new(1860, 150, 60, 400);
        let t0 = Instant::now();

        let mut ctrl = EdgeAutoHideController::new(AutoHideConfig {
            reduce_motion: true,
            leave_cooldown: Duration::from_millis(100),
            ..Default::default()
        });
        ctrl.update_dock_from_bounds(docked, work, t0);
        ctrl.on_pointer_leave(t0);
        let hidden = ctrl.compute_bounds(docked, work, t0 + Duration::from_millis(100));
        // Instant snap without animation: x = 1920 - 2 = 1918
        assert_eq!(hidden.x, 1918);
        assert!(!ctrl.is_animating());

        // Pinning forces immediate Visible restoration
        ctrl.set_pinned(true, t0 + Duration::from_millis(120));
        let pinned_bounds = ctrl.compute_bounds(docked, work, t0 + Duration::from_millis(120));
        assert_eq!(ctrl.state(), AutoHideState::Visible);
        assert_eq!(pinned_bounds, docked);
    }

    #[test]
    fn edge_auto_hide_unpin_while_pointer_outside_resumes_auto_hide() {
        let work = WindowBounds::new(0, 0, 1920, 1040);
        let docked = WindowBounds::new(0, 200, 60, 400);
        let t0 = Instant::now();

        let mut ctrl = EdgeAutoHideController::new(AutoHideConfig {
            leave_cooldown: Duration::from_millis(300),
            slide_duration: Duration::from_millis(200),
            reduce_motion: false,
            ..Default::default()
        });
        ctrl.update_dock_from_bounds(docked, work, t0);

        // Pin -> tick clears leave_since while pointer is outside
        let t1 = t0 + Duration::from_millis(50);
        ctrl.set_pinned(true, t1);
        assert_eq!(ctrl.tick(t1 + Duration::from_millis(500)), AutoHideState::Visible);

        // Unpin while !pointer_inside -> schedules leave_since and hides after leave_cooldown
        let t2 = t1 + Duration::from_millis(600);
        ctrl.set_pinned(false, t2);
        assert_eq!(
            ctrl.tick(t2 + Duration::from_millis(299)),
            AutoHideState::Visible
        );
        assert_eq!(
            ctrl.tick(t2 + Duration::from_millis(300)),
            AutoHideState::Hidden
        );

        let hidden = ctrl.compute_bounds(docked, work, t2 + Duration::from_millis(500));
        assert_eq!(hidden.x, -58);

        // Also verify reduce_motion unpin snaps to Hidden immediately once cooldown elapses
        let mut rm_ctrl = EdgeAutoHideController::new(AutoHideConfig {
            leave_cooldown: Duration::from_millis(100),
            reduce_motion: true,
            ..Default::default()
        });
        rm_ctrl.update_dock_from_bounds(docked, work, t0);
        rm_ctrl.set_pinned(true, t1);
        assert_eq!(rm_ctrl.tick(t1 + Duration::from_millis(200)), AutoHideState::Visible);
        rm_ctrl.set_pinned(false, t2);
        let rm_hidden = rm_ctrl.compute_bounds(docked, work, t2 + Duration::from_millis(100));
        assert_eq!(rm_ctrl.state(), AutoHideState::Hidden);
        assert_eq!(rm_hidden.x, -58);
    }

    #[cfg(not(windows))]
    #[test]
    fn desktop_shortcut_generation_on_unix() {
        let dir = unique_temp_dir("shortcut");
        let spec = ShortcutSpec {
            name: "WeChat/Android:1".to_string(),
            target: PathBuf::from("/opt/escrcpy/escrcpy-rs"),
            args: "--start-app com.tencent.mm".to_string(),
            icon: Some(PathBuf::from("/opt/escrcpy/app.png")),
            working_dir: Some(PathBuf::from("/opt/escrcpy")),
            description: Some("Launch WeChat via scrcpy".to_string()),
        };
        let path = create_shortcut_in_dir(&dir, &spec).unwrap();
        assert!(path.is_file());
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("desktop"));

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[Desktop Entry]"));
        assert!(text.contains("Name=WeChat/Android:1"));
        assert!(text.contains("Exec=/opt/escrcpy/escrcpy-rs --start-app com.tencent.mm"));
        assert!(text.contains("Icon=/opt/escrcpy/app.png"));
        assert!(text.contains("Comment=Launch WeChat via scrcpy"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_fallbacks_behave_cleanly() {
        let host = NativePlatformHost::new();
        let (tx, _rx) = mpsc::unbounded_channel();

        assert!(matches!(
            host.watch_process_window(1234, tx),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            host.embed_window(1234, 99, WindowBounds::new(0, 0, 400, 800)),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            find_scrcpy_window(1234, None),
            Err(PlatformError::Unsupported(_))
        ));

        host.set_always_on_top(1, true).unwrap();
        host.set_click_through(1, true).unwrap();
        host.apply_win11_material(1, WinBackdropMaterial::Mica, true)
            .unwrap();

        let hook = host
            .install_input_hook(
                1234,
                0,
                HookFilter::default(),
                Arc::new(|_| HookDecision::PassThrough),
            )
            .unwrap();
        assert!(hook.is_noop());

        let areas = host.work_areas();
        assert!(!areas.is_empty());
        assert!(areas[0].width > 0 && areas[0].height > 0);
        assert_eq!(get_dpi_for_window(0), 96);
        assert!((get_dpi_scale(0) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn tray_and_hotkey_managers_are_headless_safe() {
        let mut tray = TrayManager::new(TrayConfig::default());
        tray.set_tooltip("escrcpy-rs test");
        tray.set_visible(true);
        let _ = tray.try_recv_event();
        tray.shutdown();
        assert!(!tray.is_active());

        let hotkeys = GlobalHotkeyManager::new().unwrap();
        hotkeys.register("toggle_hud", "Ctrl+Shift+H").unwrap();
        let list = hotkeys.list_registered();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "toggle_hud");
        hotkeys.unregister("toggle_hud").unwrap();
        assert!(hotkeys.list_registered().is_empty());
    }
}
