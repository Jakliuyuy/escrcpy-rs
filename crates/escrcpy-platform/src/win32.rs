use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as std_mpsc;

use windows::Win32::Foundation::{
    BOOL, HWND, LPARAM, LRESULT, RECT, RPC_E_CHANGED_MODE, S_FALSE, S_OK, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CallNextHookEx, DispatchMessageW, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, EnumWindows, GA_PARENT,
    GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetForegroundWindow, GetMessageW,
    GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, HHOOK,
    HWND_NOTOPMOST, HWND_TOPMOST, IsWindow, IsWindowVisible, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
    LLMHF_INJECTED, MONITORINFOF_PRIMARY, MSG, MSLLHOOKSTRUCT, MoveWindow, OBJID_WINDOW,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetParent, SetWindowLongPtrW, SetWindowPos,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WINEVENT_OUTOFCONTEXT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_USER, WM_XBUTTONDOWN, WM_XBUTTONUP, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN,
    WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW,
    WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
};
use windows::core::{HSTRING, Interface};

use crate::types::{
    EmbeddedGuard, EmbeddedHandle, HookDecision, HookFilter, InputHookHandle, LowLevelInputEvent,
    PlatformError, Result, ShortcutSpec, WatchHandle, WinBackdropMaterial, WindowBounds,
    WindowEvent, dpi_to_scale,
};

const WM_APP_WAKE: u32 = WM_USER + 0x42;

#[inline]
fn hwnd_from_isize(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

#[inline]
fn hwnd_to_isize(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

fn last_win32_error(context: &str) -> PlatformError {
    PlatformError::Win32(format!(
        "{context}: {}",
        std::io::Error::last_os_error()
    ))
}

pub(crate) fn post_thread_quit(thread_id: u32) {
    if thread_id != 0 {
        unsafe {
            let _ = PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

pub(crate) fn post_thread_wake(thread_id: u32) {
    if thread_id != 0 {
        unsafe {
            let _ = PostThreadMessageW(thread_id, WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

struct EnumWindowSearch<'a> {
    pid: u32,
    title_hint: Option<&'a str>,
    best: Option<(isize, WindowBounds)>,
}

unsafe extern "system" fn enum_scrcpy_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = unsafe { &mut *(lparam.0 as *mut EnumWindowSearch<'_>) };
    let mut win_pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
    }
    if win_pid != state.pid {
        return BOOL(1);
    }
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    // Prefer unowned top-level windows
    let owner = unsafe { GetWindow(hwnd, GW_OWNER) };
    if let Ok(owner_hwnd) = owner
        && !owner_hwnd.0.is_null()
    {
        return BOOL(1);
    }

    if let Some(hint) = state.title_hint {
        let mut buf = [0u16; 512];
        let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
        let title = if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        };
        if !title.starts_with(hint) {
            return BOOL(1);
        }
    }

    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
        let w = (rect.right - rect.left).max(0) as u32;
        let h = (rect.bottom - rect.top).max(0) as u32;
        if w > 0 && h > 0 {
            state.best = Some((
                hwnd_to_isize(hwnd),
                WindowBounds {
                    x: rect.left,
                    y: rect.top,
                    width: w,
                    height: h,
                },
            ));
            return BOOL(0);
        }
    }
    BOOL(1)
}

pub fn find_scrcpy_window(pid: u32, title_hint: Option<&str>) -> Result<(isize, WindowBounds)> {
    let mut search = EnumWindowSearch {
        pid,
        title_hint,
        best: None,
    };
    let _ = unsafe {
        EnumWindows(
            Some(enum_scrcpy_window_proc),
            LPARAM(&mut search as *mut EnumWindowSearch<'_> as isize),
        )
    };
    search.best.ok_or(PlatformError::WindowNotFound(pid))
}

struct WatchThreadState {
    pid: u32,
    tracked_hwnd: Option<isize>,
    last_bounds: Option<(WindowBounds, u32)>,
    last_foreground: Option<bool>,
    callback: Box<dyn FnMut(WindowEvent) + Send>,
}

thread_local! {
    static WATCH_TLS: RefCell<Option<WatchThreadState>> = const { RefCell::new(None) };
}

fn read_hwnd_bounds_and_dpi(hwnd: HWND) -> Option<(WindowBounds, u32)> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    let width = (rect.right - rect.left).max(0) as u32;
    let height = (rect.bottom - rect.top).max(0) as u32;
    let dpi = get_dpi_for_window(hwnd_to_isize(hwnd));
    Some((
        WindowBounds {
            x: rect.left,
            y: rect.top,
            width,
            height,
        },
        dpi,
    ))
}

fn is_primary_top_level_for_pid(hwnd: HWND, pid: u32) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let mut win_pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
    }
    if win_pid != pid {
        return false;
    }
    if let Ok(owner) = unsafe { GetWindow(hwnd, GW_OWNER) }
        && !owner.0.is_null()
    {
        return false;
    }
    true
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    WATCH_TLS.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(state) = borrow.as_mut() else {
            return;
        };

        if event == EVENT_SYSTEM_FOREGROUND {
            let mut fg_pid = 0u32;
            if !hwnd.0.is_null() {
                unsafe {
                    GetWindowThreadProcessId(hwnd, Some(&mut fg_pid));
                }
            }
            let is_fg = fg_pid == state.pid;
            if state.last_foreground != Some(is_fg) {
                state.last_foreground = Some(is_fg);
                (state.callback)(WindowEvent::ForegroundChanged {
                    pid: state.pid,
                    is_foreground: is_fg,
                });
            }
            return;
        }

        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
            return;
        }

        let raw = hwnd_to_isize(hwnd);
        match event {
            EVENT_OBJECT_SHOW | EVENT_OBJECT_LOCATIONCHANGE => {
                if !is_primary_top_level_for_pid(hwnd, state.pid) {
                    return;
                }
                if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
                    return;
                }
                if let Some((bounds, dpi)) = read_hwnd_bounds_and_dpi(hwnd)
                    && bounds.width > 0
                    && bounds.height > 0
                {
                    state.tracked_hwnd = Some(raw);
                    let current = (bounds, dpi);
                    if state.last_bounds != Some(current) {
                        state.last_bounds = Some(current);
                        (state.callback)(WindowEvent::MovedOrResized {
                            pid: state.pid,
                            bounds,
                            dpi,
                        });
                    }
                }
            }
            EVENT_OBJECT_DESTROY | EVENT_OBJECT_HIDE => {
                if state.tracked_hwnd == Some(raw) {
                    state.tracked_hwnd = None;
                    state.last_bounds = None;
                    (state.callback)(WindowEvent::Closed { pid: state.pid });
                }
            }
            _ => {}
        }
    });
}

pub fn watch_window<F>(pid: u32, callback: F) -> Result<WatchHandle>
where
    F: FnMut(WindowEvent) + Send + 'static,
{
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop_flag);
    let (ready_tx, ready_rx) = std_mpsc::sync_channel::<Result<u32>>(1);

    let join_handle = std::thread::Builder::new()
        .name(format!("escrcpy-win-watch-{pid}"))
        .spawn(move || {
            let tid = unsafe { GetCurrentThreadId() };
            let mut dummy = MSG::default();
            unsafe {
                let _ = PeekMessageW(&mut dummy, None, WM_USER, WM_USER, PM_NOREMOVE);
            }

            let mut state = WatchThreadState {
                pid,
                tracked_hwnd: None,
                last_bounds: None,
                last_foreground: None,
                callback: Box::new(callback),
            };

            // Emit initial window snapshot if scrcpy window already exists before hook installation.
            if let Ok((hwnd_raw, bounds)) = find_scrcpy_window(pid, None) {
                let dpi = get_dpi_for_window(hwnd_raw);
                state.tracked_hwnd = Some(hwnd_raw);
                state.last_bounds = Some((bounds, dpi));
                (state.callback)(WindowEvent::MovedOrResized { pid, bounds, dpi });
            }

            WATCH_TLS.with(|cell| {
                *cell.borrow_mut() = Some(state);
            });

            // Range [EVENT_OBJECT_DESTROY..=EVENT_OBJECT_LOCATIONCHANGE] covers
            // DESTROY (0x8001), SHOW (0x8002), HIDE (0x8003), and LOCATIONCHANGE (0x800B).
            let obj_hook = unsafe {
                SetWinEventHook(
                    EVENT_OBJECT_DESTROY,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(win_event_proc),
                    pid,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };
            if obj_hook.0.is_null() {
                WATCH_TLS.with(|cell| {
                    *cell.borrow_mut() = None;
                });
                let _ = ready_tx.send(Err(last_win32_error("SetWinEventHook(OBJECT)")));
                return;
            }

            let fg_hook = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };

            let _ = ready_tx.send(Ok(tid));

            let mut msg = MSG::default();
            while !stop_clone.load(Ordering::Acquire) {
                let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                if ret.0 <= 0 {
                    break;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            // UnhookWinEvent MUST run on the exact hook-installing thread.
            unsafe {
                let _ = UnhookWinEvent(obj_hook);
                if !fg_hook.0.is_null() {
                    let _ = UnhookWinEvent(fg_hook);
                }
            }
            WATCH_TLS.with(|cell| {
                *cell.borrow_mut() = None;
            });
        })
        .map_err(PlatformError::Io)?;

    let thread_id = match ready_rx.recv() {
        Ok(Ok(tid)) => tid,
        Ok(Err(e)) => {
            let _ = join_handle.join();
            return Err(e);
        }
        Err(_) => {
            let _ = join_handle.join();
            return Err(PlatformError::Win32(
                "watch thread exited before ready".to_string(),
            ));
        }
    };

    Ok(WatchHandle {
        pid,
        thread_id,
        stop_flag,
        join_handle: Some(join_handle),
    })
}

pub fn embed_child_window(
    child_hwnd_raw: isize,
    parent_hwnd_raw: isize,
    rect: WindowBounds,
) -> Result<EmbeddedHandle> {
    let child = hwnd_from_isize(child_hwnd_raw);
    let parent = hwnd_from_isize(parent_hwnd_raw);
    if child.0.is_null() || !unsafe { IsWindow(child) }.as_bool() {
        return Err(PlatformError::Win32(format!(
            "invalid child HWND {child_hwnd_raw}"
        )));
    }
    if parent.0.is_null() || !unsafe { IsWindow(parent) }.as_bool() {
        return Err(PlatformError::Win32(format!(
            "invalid parent HWND {parent_hwnd_raw}"
        )));
    }

    let parent_style = unsafe { GetWindowLongPtrW(parent, GWL_STYLE) };
    unsafe {
        SetWindowLongPtrW(
            parent,
            GWL_STYLE,
            parent_style | (WS_CLIPCHILDREN.0 as isize),
        );
    }

    let orig_parent = unsafe { GetAncestor(child, GA_PARENT) };
    let orig_style = unsafe { GetWindowLongPtrW(child, GWL_STYLE) };
    let strip_mask = (WS_POPUP.0
        | WS_CAPTION.0
        | WS_THICKFRAME.0
        | WS_MINIMIZEBOX.0
        | WS_MAXIMIZEBOX.0
        | WS_SYSMENU.0) as isize;
    let new_style = (orig_style & !strip_mask) | (WS_CHILD.0 as isize);

    unsafe {
        SetWindowLongPtrW(child, GWL_STYLE, new_style);
        let prev = SetParent(child, parent);
        if prev.is_err() && std::io::Error::last_os_error().raw_os_error() != Some(0) {
            let _ = SetWindowLongPtrW(child, GWL_STYLE, orig_style);
            return Err(last_win32_error("SetParent"));
        }
        let _ = SetWindowPos(
            child,
            None,
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
        let _ = MoveWindow(
            child,
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            true,
        );
    }

    let guard = Arc::new(EmbeddedGuard {
        child_hwnd: child_hwnd_raw,
        orig_parent: hwnd_to_isize(orig_parent),
        orig_style,
        detached: AtomicBool::new(false),
    });

    Ok(EmbeddedHandle {
        child_hwnd: child_hwnd_raw,
        parent_hwnd: parent_hwnd_raw,
        orig_style,
        guard: Some(guard),
    })
}

pub fn embed_window(
    child_pid: u32,
    parent_hwnd: isize,
    rect: WindowBounds,
) -> Result<EmbeddedHandle> {
    let (child_hwnd, _) = find_scrcpy_window(child_pid, None)?;
    embed_child_window(child_hwnd, parent_hwnd, rect)
}

pub(crate) fn restore_embedded_window(
    child_hwnd_raw: isize,
    orig_parent_raw: isize,
    orig_style: isize,
    restore_bounds: Option<WindowBounds>,
) -> Result<()> {
    let child = hwnd_from_isize(child_hwnd_raw);
    if child.0.is_null() || !unsafe { IsWindow(child) }.as_bool() {
        return Ok(());
    }

    let target_style = if orig_style != 0 {
        (orig_style & !(WS_CHILD.0 as isize)) | (WS_VISIBLE.0 as isize)
    } else {
        (WS_OVERLAPPEDWINDOW.0 | WS_VISIBLE.0) as isize
    };

    unsafe {
        let parent = if orig_parent_raw != 0 {
            hwnd_from_isize(orig_parent_raw)
        } else {
            HWND::default()
        };
        let _ = SetParent(child, parent);
        SetWindowLongPtrW(child, GWL_STYLE, target_style);
        if let Some(b) = restore_bounds {
            let _ = SetWindowPos(
                child,
                None,
                b.x,
                b.y,
                b.width as i32,
                b.height as i32,
                SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
        } else {
            let _ = SetWindowPos(
                child,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
        }
    }
    Ok(())
}

pub fn detach_window(handle: EmbeddedHandle, restore_bounds: WindowBounds) -> Result<()> {
    handle.pop_out(Some(restore_bounds))
}

pub fn resize_embedded(handle: &EmbeddedHandle, rect: WindowBounds) -> Result<()> {
    let child = hwnd_from_isize(handle.child_hwnd);
    if child.0.is_null() || !unsafe { IsWindow(child) }.as_bool() {
        return Err(PlatformError::Win32(format!(
            "child HWND {} no longer exists",
            handle.child_hwnd
        )));
    }
    unsafe {
        MoveWindow(
            child,
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            true,
        )
        .map_err(|e| PlatformError::Win32(format!("MoveWindow: {e}")))?;
    }
    Ok(())
}

pub fn set_always_on_top(hwnd_raw: isize, on_top: bool) -> Result<()> {
    let hwnd = hwnd_from_isize(hwnd_raw);
    if hwnd.0.is_null() || !unsafe { IsWindow(hwnd) }.as_bool() {
        return Err(PlatformError::Win32(format!("invalid HWND {hwnd_raw}")));
    }
    let insert_after = if on_top { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
        .map_err(|e| PlatformError::Win32(format!("SetWindowPos(topmost): {e}")))?;
    }
    Ok(())
}

pub fn set_click_through(hwnd_raw: isize, enabled: bool) -> Result<()> {
    let hwnd = hwnd_from_isize(hwnd_raw);
    if hwnd.0.is_null() || !unsafe { IsWindow(hwnd) }.as_bool() {
        return Err(PlatformError::Win32(format!("invalid HWND {hwnd_raw}")));
    }
    unsafe {
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = if enabled {
            ex_style | (WS_EX_LAYERED.0 as isize) | (WS_EX_TRANSPARENT.0 as isize)
        } else {
            ex_style & !(WS_EX_TRANSPARENT.0 as isize)
        };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
    }
    Ok(())
}

struct InputHookTls {
    target_pid: u32,
    overlay_hwnd: isize,
    filter: HookFilter,
    callback: Arc<dyn Fn(LowLevelInputEvent) -> HookDecision + Send + Sync>,
    last_mouse_pt: Option<(i32, i32)>,
}

thread_local! {
    static INPUT_HOOK_TLS: RefCell<Option<InputHookTls>> = const { RefCell::new(None) };
}

fn foreground_matches_target(target_pid: u32, overlay_hwnd: isize) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return false;
    }
    if overlay_hwnd != 0 && hwnd_to_isize(fg) == overlay_hwnd {
        return true;
    }
    if target_pid != 0 {
        let mut fg_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        }
        if fg_pid == target_pid {
            return true;
        }
    }
    false
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }

    let decision = INPUT_HOOK_TLS.with(|cell| {
        let borrow = cell.borrow();
        let Some(state) = borrow.as_ref() else {
            return HookDecision::PassThrough;
        };
        if !foreground_matches_target(state.target_pid, state.overlay_hwnd) {
            return HookDecision::PassThrough;
        }
        let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if (kb.flags.0 & LLKHF_INJECTED.0) != 0 {
            return HookDecision::PassThrough;
        }
        if !state.filter.watched_vks.is_empty() && !state.filter.watched_vks.contains(&kb.vkCode) {
            return HookDecision::PassThrough;
        }
        let msg = wparam.0 as u32;
        let event = if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
            LowLevelInputEvent::KeyDown {
                vk_code: kb.vkCode,
                scan_code: kb.scanCode,
            }
        } else if msg == WM_KEYUP || msg == WM_SYSKEYUP {
            LowLevelInputEvent::KeyUp {
                vk_code: kb.vkCode,
                scan_code: kb.scanCode,
            }
        } else {
            return HookDecision::PassThrough;
        };
        (state.callback)(event)
    });

    if decision == HookDecision::Consume {
        LRESULT(1)
    } else {
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}

unsafe extern "system" fn ll_mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }

    let decision = INPUT_HOOK_TLS.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(state) = borrow.as_mut() else {
            return HookDecision::PassThrough;
        };
        if !foreground_matches_target(state.target_pid, state.overlay_hwnd) {
            state.last_mouse_pt = None;
            return HookDecision::PassThrough;
        }
        let ms = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if (ms.flags & LLMHF_INJECTED) != 0 {
            return HookDecision::PassThrough;
        }

        let msg = wparam.0 as u32;
        match msg {
            WM_MOUSEMOVE => {
                if !state.filter.capture_mouse_look {
                    state.last_mouse_pt = Some((ms.pt.x, ms.pt.y));
                    return HookDecision::PassThrough;
                }
                let (dx, dy) = match state.last_mouse_pt {
                    Some((lx, ly)) => (ms.pt.x - lx, ms.pt.y - ly),
                    None => (0, 0),
                };
                if dx == 0 && dy == 0 {
                    state.last_mouse_pt = Some((ms.pt.x, ms.pt.y));
                    return HookDecision::PassThrough;
                }
                let dec = (state.callback)(LowLevelInputEvent::MouseMoveDelta { dx, dy });
                // When consumed, cursor stays locked at last_mouse_pt, so keep it as anchor.
                if dec == HookDecision::PassThrough {
                    state.last_mouse_pt = Some((ms.pt.x, ms.pt.y));
                }
                dec
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP => (state.callback)(LowLevelInputEvent::MouseButton {
                button: 1,
                pressed: msg == WM_LBUTTONDOWN,
            }),
            WM_RBUTTONDOWN | WM_RBUTTONUP => (state.callback)(LowLevelInputEvent::MouseButton {
                button: 2,
                pressed: msg == WM_RBUTTONDOWN,
            }),
            WM_MBUTTONDOWN | WM_MBUTTONUP => (state.callback)(LowLevelInputEvent::MouseButton {
                button: 3,
                pressed: msg == WM_MBUTTONDOWN,
            }),
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                let x_btn = ((ms.mouseData >> 16) & 0xFFFF) as u8;
                (state.callback)(LowLevelInputEvent::MouseButton {
                    button: 3 + x_btn,
                    pressed: msg == WM_XBUTTONDOWN,
                })
            }
            _ => HookDecision::PassThrough,
        }
    });

    if decision == HookDecision::Consume {
        LRESULT(1)
    } else {
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}

pub fn install_input_hook(
    target_pid: u32,
    overlay_hwnd: isize,
    filter: HookFilter,
    callback: Arc<dyn Fn(LowLevelInputEvent) -> HookDecision + Send + Sync>,
) -> Result<InputHookHandle> {
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop_flag);
    let (ready_tx, ready_rx) = std_mpsc::sync_channel::<Result<u32>>(1);

    let join_handle = std::thread::Builder::new()
        .name("escrcpy-input-hook".to_string())
        .spawn(move || {
            let tid = unsafe { GetCurrentThreadId() };
            let mut dummy = MSG::default();
            unsafe {
                let _ = PeekMessageW(&mut dummy, None, WM_USER, WM_USER, PM_NOREMOVE);
            }

            INPUT_HOOK_TLS.with(|cell| {
                *cell.borrow_mut() = Some(InputHookTls {
                    target_pid,
                    overlay_hwnd,
                    filter,
                    callback,
                    last_mouse_pt: None,
                });
            });

            let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
            let kb_hook: HHOOK = match unsafe {
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), hmod, 0)
            } {
                Ok(h) => h,
                Err(e) => {
                    INPUT_HOOK_TLS.with(|cell| {
                        *cell.borrow_mut() = None;
                    });
                    let _ = ready_tx.send(Err(PlatformError::Win32(format!(
                        "SetWindowsHookExW(WH_KEYBOARD_LL): {e}"
                    ))));
                    return;
                }
            };

            let mouse_hook: HHOOK =
                match unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(ll_mouse_proc), hmod, 0) } {
                    Ok(h) => h,
                    Err(e) => {
                        unsafe {
                            let _ = UnhookWindowsHookEx(kb_hook);
                        }
                        INPUT_HOOK_TLS.with(|cell| {
                            *cell.borrow_mut() = None;
                        });
                        let _ = ready_tx.send(Err(PlatformError::Win32(format!(
                            "SetWindowsHookExW(WH_MOUSE_LL): {e}"
                        ))));
                        return;
                    }
                };

            let _ = ready_tx.send(Ok(tid));

            let mut msg = MSG::default();
            while !stop_clone.load(Ordering::Acquire) {
                let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                if ret.0 <= 0 {
                    break;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            unsafe {
                let _ = UnhookWindowsHookEx(mouse_hook);
                let _ = UnhookWindowsHookEx(kb_hook);
            }
            INPUT_HOOK_TLS.with(|cell| {
                *cell.borrow_mut() = None;
            });
        })
        .map_err(PlatformError::Io)?;

    let thread_id = match ready_rx.recv() {
        Ok(Ok(tid)) => tid,
        Ok(Err(e)) => {
            let _ = join_handle.join();
            return Err(e);
        }
        Err(_) => {
            let _ = join_handle.join();
            return Err(PlatformError::Win32(
                "input hook thread exited before ready".to_string(),
            ));
        }
    };

    Ok(InputHookHandle {
        thread_id,
        stop_flag,
        join_handle: Some(join_handle),
        is_noop: false,
    })
}

pub fn get_dpi_for_window(hwnd_raw: isize) -> u32 {
    let hwnd = hwnd_from_isize(hwnd_raw);
    if hwnd.0.is_null() {
        return 96;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 96 } else { dpi }
}

pub fn get_dpi_scale(hwnd_raw: isize) -> f32 {
    dpi_to_scale(get_dpi_for_window(hwnd_raw))
}

struct MonitorCollect {
    primary: Vec<WindowBounds>,
    others: Vec<WindowBounds>,
}

unsafe extern "system" fn enum_monitor_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let collect = unsafe { &mut *(lparam.0 as *mut MonitorCollect) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut info) }.as_bool() {
        let work = info.rcWork;
        let bounds = WindowBounds {
            x: work.left,
            y: work.top,
            width: (work.right - work.left).max(0) as u32,
            height: (work.bottom - work.top).max(0) as u32,
        };
        if (info.dwFlags & MONITORINFOF_PRIMARY) != 0 {
            collect.primary.push(bounds);
        } else {
            collect.others.push(bounds);
        }
    }
    BOOL(1)
}

pub fn list_monitor_work_areas() -> Vec<WindowBounds> {
    let mut collect = MonitorCollect {
        primary: Vec::new(),
        others: Vec::new(),
    };
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor_proc),
            LPARAM(&mut collect as *mut MonitorCollect as isize),
        )
    };
    let mut all = collect.primary;
    all.extend(collect.others);
    if all.is_empty() {
        all.push(WindowBounds::new(0, 0, 1920, 1040));
    }
    all
}

pub fn apply_backdrop_material(
    hwnd_raw: isize,
    material: WinBackdropMaterial,
    dark: bool,
) -> Result<()> {
    let hwnd = hwnd_from_isize(hwnd_raw);
    if hwnd.0.is_null() || !unsafe { IsWindow(hwnd) }.as_bool() {
        return Err(PlatformError::Win32(format!("invalid HWND {hwnd_raw}")));
    }

    let dark_val = BOOL::from(dark);
    if let Err(err) = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const BOOL as *const c_void,
            size_of::<BOOL>() as u32,
        )
    } {
        tracing::debug!("DWMWA_USE_IMMERSIVE_DARK_MODE unsupported: {err}");
    }

    let backdrop: DWM_SYSTEMBACKDROP_TYPE = match material {
        WinBackdropMaterial::None => DWMSBT_NONE,
        WinBackdropMaterial::Mica => DWMSBT_MAINWINDOW,
        WinBackdropMaterial::Acrylic => DWMSBT_TRANSIENTWINDOW,
    };

    if let Err(err) = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const DWM_SYSTEMBACKDROP_TYPE as *const c_void,
            size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )
    } {
        // Fails softly on Windows 10 where DWMWA_SYSTEMBACKDROP_TYPE is unsupported.
        tracing::debug!("DWMWA_SYSTEMBACKDROP_TYPE unsupported (Win10?): {err}");
    }

    Ok(())
}

struct ComInitGuard {
    should_uninit: bool,
}

impl ComInitGuard {
    fn init() -> Result<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(PlatformError::Win32(format!(
                "CoInitializeEx failed: 0x{:08x}",
                hr.0 as u32
            )))
        }
    }
}

impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn desktop_dir() -> Result<PathBuf> {
    unsafe {
        if let Ok(pwstr) = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) {
            let result = pwstr.to_string();
            CoTaskMemFree(Some(pwstr.0 as *const c_void));
            if let Ok(s) = result
                && !s.is_empty()
            {
                return Ok(PathBuf::from(s));
            }
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return Ok(PathBuf::from(profile).join("Desktop"));
    }
    Err(PlatformError::Win32(
        "could not locate Windows Desktop folder".to_string(),
    ))
}

fn sanitize_shortcut_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ if c.is_control() => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "escrcpy-shortcut".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn create_desktop_shortcut(spec: &ShortcutSpec) -> Result<PathBuf> {
    let dir = desktop_dir()?;
    create_shortcut_in_dir(&dir, spec)
}

pub fn create_shortcut_in_dir(dir: &Path, spec: &ShortcutSpec) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let file_stem = sanitize_shortcut_filename(&spec.name);
    let lnk_path = dir.join(format!("{file_stem}.lnk"));

    let _com = ComInitGuard::init()?;
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| PlatformError::Win32(format!("CoCreateInstance(ShellLink): {e}")))?;

    let target_h = HSTRING::from(spec.target.as_os_str());
    unsafe { link.SetPath(&target_h) }
        .map_err(|e| PlatformError::Win32(format!("IShellLinkW::SetPath: {e}")))?;

    if !spec.args.is_empty() {
        let args_h = HSTRING::from(&spec.args);
        unsafe { link.SetArguments(&args_h) }
            .map_err(|e| PlatformError::Win32(format!("IShellLinkW::SetArguments: {e}")))?;
    }

    let working = spec
        .working_dir
        .as_deref()
        .or_else(|| spec.target.parent())
        .filter(|p| !p.as_os_str().is_empty());
    if let Some(wd) = working {
        let wd_h = HSTRING::from(wd.as_os_str());
        unsafe { link.SetWorkingDirectory(&wd_h) }
            .map_err(|e| PlatformError::Win32(format!("IShellLinkW::SetWorkingDirectory: {e}")))?;
    }

    if let Some(desc) = &spec.description {
        let desc_h = HSTRING::from(desc);
        let _ = unsafe { link.SetDescription(&desc_h) };
    }

    if let Some(icon) = &spec.icon {
        let icon_h = HSTRING::from(icon.as_os_str());
        let _ = unsafe { link.SetIconLocation(&icon_h, 0) };
    }

    let persist: IPersistFile = link
        .cast()
        .map_err(|e| PlatformError::Win32(format!("QueryInterface(IPersistFile): {e}")))?;
    let lnk_h = HSTRING::from(lnk_path.as_os_str());
    unsafe { persist.Save(&lnk_h, true) }
        .map_err(|e| PlatformError::Win32(format!("IPersistFile::Save: {e}")))?;

    Ok(lnk_path)
}
