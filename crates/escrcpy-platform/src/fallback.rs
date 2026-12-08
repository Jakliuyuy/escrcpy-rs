use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::types::{
    EmbeddedHandle, HookDecision, HookFilter, InputHookHandle, LowLevelInputEvent, PlatformError,
    Result, ShortcutSpec, WatchHandle, WinBackdropMaterial, WindowBounds, WindowEvent,
};

pub fn find_scrcpy_window(pid: u32, _title_hint: Option<&str>) -> Result<(isize, WindowBounds)> {
    let _ = pid;
    Err(PlatformError::Unsupported(
        "Win32 HWND window enumeration is only supported on Windows".to_string(),
    ))
}

pub fn watch_window<F>(_pid: u32, _callback: F) -> Result<WatchHandle>
where
    F: FnMut(WindowEvent) + Send + 'static,
{
    Err(PlatformError::Unsupported(
        "SetWinEventHook window tracking is only supported on Windows".to_string(),
    ))
}

pub fn embed_child_window(
    _child_hwnd: isize,
    _parent_hwnd: isize,
    _rect: WindowBounds,
) -> Result<EmbeddedHandle> {
    Err(PlatformError::Unsupported(
        "Win32 SetParent child embedding is only supported on Windows".to_string(),
    ))
}

pub fn embed_window(
    _child_pid: u32,
    _parent_hwnd: isize,
    _rect: WindowBounds,
) -> Result<EmbeddedHandle> {
    Err(PlatformError::Unsupported(
        "Win32 SetParent child embedding is only supported on Windows".to_string(),
    ))
}

pub fn detach_window(_handle: EmbeddedHandle, _restore_bounds: WindowBounds) -> Result<()> {
    Err(PlatformError::Unsupported(
        "Win32 SetParent child detach is only supported on Windows".to_string(),
    ))
}

pub fn resize_embedded(_handle: &EmbeddedHandle, _rect: WindowBounds) -> Result<()> {
    Err(PlatformError::Unsupported(
        "Win32 SetParent child resize is only supported on Windows".to_string(),
    ))
}

pub fn set_always_on_top(_hwnd: isize, _on_top: bool) -> Result<()> {
    // Non-Windows windows manage always-on-top via Iced window::Level.
    Ok(())
}

pub fn set_click_through(_hwnd: isize, _enabled: bool) -> Result<()> {
    // Non-Windows HUD overlays use in-window event routing fallback.
    Ok(())
}

pub fn apply_backdrop_material(
    _hwnd: isize,
    _material: WinBackdropMaterial,
    _dark: bool,
) -> Result<()> {
    // Win11 Mica/Acrylic is Windows-only; no-op elsewhere.
    Ok(())
}

pub fn install_input_hook(
    _target_pid: u32,
    _overlay_hwnd: isize,
    _filter: HookFilter,
    _callback: Arc<dyn Fn(LowLevelInputEvent) -> HookDecision + Send + Sync>,
) -> Result<InputHookHandle> {
    // Non-Windows returns a clean in-window fallback handle.
    Ok(InputHookHandle::noop())
}

pub fn get_dpi_for_window(_hwnd: isize) -> u32 {
    96
}

pub fn get_dpi_scale(_hwnd: isize) -> f32 {
    1.0
}

pub fn list_monitor_work_areas() -> Vec<WindowBounds> {
    vec![WindowBounds::new(0, 0, 1920, 1040)]
}

fn desktop_dir() -> Result<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_DESKTOP_DIR")
        && !xdg.trim().is_empty()
    {
        return Ok(PathBuf::from(xdg.trim()));
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return Ok(PathBuf::from(home).join("Desktop"));
    }
    Err(PlatformError::Unsupported(
        "could not resolve Desktop directory (HOME/XDG_DESKTOP_DIR unset)".to_string(),
    ))
}

fn sanitize_desktop_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | '\0' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "escrcpy-shortcut".to_string()
    } else {
        trimmed.to_string()
    }
}

fn quote_exec_arg(s: &str) -> String {
    if s.chars().any(|c| c.is_whitespace() || c == '"' || c == '\\') {
        let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        s.to_string()
    }
}

pub fn format_desktop_entry(spec: &ShortcutSpec) -> String {
    let name = spec.name.replace(['\r', '\n'], " ");
    let target_str = quote_exec_arg(&spec.target.to_string_lossy());
    let exec_line = if spec.args.trim().is_empty() {
        target_str
    } else {
        format!("{target_str} {}", spec.args.trim())
    };

    let mut out = String::new();
    out.push_str("[Desktop Entry]\n");
    out.push_str("Version=1.0\n");
    out.push_str("Type=Application\n");
    out.push_str(&format!("Name={name}\n"));
    out.push_str(&format!("Exec={exec_line}\n"));
    if let Some(wd) = spec
        .working_dir
        .as_deref()
        .or_else(|| spec.target.parent())
        .filter(|p| !p.as_os_str().is_empty())
    {
        let wd_clean = wd.to_string_lossy().replace(['\r', '\n'], "");
        out.push_str(&format!("Path={wd_clean}\n"));
    }
    if let Some(icon) = &spec.icon {
        let icon_clean = icon.to_string_lossy().replace(['\r', '\n'], "");
        out.push_str(&format!("Icon={icon_clean}\n"));
    }
    if let Some(desc) = &spec.description {
        let desc_clean = desc.replace(['\r', '\n'], " ");
        out.push_str(&format!("Comment={desc_clean}\n"));
    }
    out.push_str("Terminal=false\n");
    out.push_str("Categories=Utility;\n");
    out
}

pub fn create_shortcut_in_dir(dir: &Path, spec: &ShortcutSpec) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stem = sanitize_desktop_filename(&spec.name);
    let path = dir.join(format!("{stem}.desktop"));
    let content = format_desktop_entry(spec);
    std::fs::write(&path, content.as_bytes())?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&path)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms)?;
    }

    Ok(path)
}

pub fn create_desktop_shortcut(spec: &ShortcutSpec) -> Result<PathBuf> {
    let dir = desktop_dir()?;
    create_shortcut_in_dir(&dir, spec)
}
