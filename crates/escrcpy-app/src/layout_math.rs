use std::collections::{HashMap, VecDeque};

use escrcpy_config::SavedWindowBounds;
use escrcpy_platform::WindowBounds;
use escrcpy_scrcpy::{KeymapNode, KeymapProfile, MacroOp};
use iced::Color;

/// Selects the monitor work area containing `target`'s center (or with maximum overlap),
/// falling back to `work_areas[0]` or a `1920x1080` default.
pub fn select_work_area_for_bounds(
    work_areas: &[WindowBounds],
    target: Option<WindowBounds>,
) -> WindowBounds {
    let fallback = work_areas
        .first()
        .copied()
        .unwrap_or_else(|| WindowBounds::new(0, 0, 1920, 1080));
    let Some(t) = target else {
        return fallback;
    };
    let (cx, cy) = t.center();
    if let Some(&wa) = work_areas.iter().find(|wa| wa.contains_point(cx, cy)) {
        return wa;
    }
    work_areas
        .iter()
        .copied()
        .max_by_key(|wa| intersection_area(*wa, t))
        .filter(|wa| intersection_area(*wa, t) > 0)
        .unwrap_or(fallback)
}

fn intersection_area(a: WindowBounds, b: WindowBounds) -> u64 {
    let ix1 = a.x.max(b.x);
    let iy1 = a.y.max(b.y);
    let ix2 = a.right().min(b.right());
    let iy2 = a.bottom().min(b.bottom());
    let iw = (ix2 - ix1).max(0) as u64;
    let ih = (iy2 - iy1).max(0) as u64;
    iw * ih
}

/// Computes an aspect-ratio-preserving auto-grid layout for `serials` within `work_area`.
pub fn compute_auto_grid(
    serials: &[String],
    cols: u32,
    rows: u32,
    work_area: WindowBounds,
    device_aspects: &HashMap<String, (u32, u32)>,
) -> HashMap<String, SavedWindowBounds> {
    let mut out = HashMap::new();
    if serials.is_empty() || work_area.width == 0 || work_area.height == 0 {
        return out;
    }

    let cols = cols.max(1);
    let needed_rows = (serials.len() as u32).div_ceil(cols);
    let rows = rows.max(needed_rows).max(1);

    let pad_x: u32 = if work_area.width >= cols * 48 + 24 {
        12
    } else {
        0
    };
    let pad_y: u32 = if work_area.height >= rows * 48 + 24 {
        12
    } else {
        0
    };
    let usable_w = work_area.width.saturating_sub(pad_x * (cols + 1)).max(1);
    let usable_h = work_area.height.saturating_sub(pad_y * (rows + 1)).max(1);
    let cell_w = (usable_w / cols).max(1).min(work_area.width);
    let cell_h = (usable_h / rows).max(1).min(work_area.height);

    for (idx, serial) in serials.iter().enumerate() {
        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;
        let cell_x = work_area.x + (pad_x + col * (cell_w + pad_x)) as i32;
        let cell_y = work_area.y + (pad_y + row * (cell_h + pad_y)) as i32;

        let (dev_w, dev_h) = device_aspects
            .get(serial)
            .copied()
            .filter(|&(w, h)| w > 0 && h > 0)
            .unwrap_or((9, 16));
        let aspect = dev_w as f32 / dev_h as f32;

        // Fit inside (cell_w, cell_h) preserving aspect ratio without tiny-monitor distortion
        let mut w = cell_w as f32;
        let mut h = w / aspect;
        if h > cell_h as f32 {
            h = cell_h as f32;
            w = h * aspect;
        }
        let wi = (w.round() as u32).clamp(1, cell_w);
        let hi = (h.round() as u32).clamp(1, cell_h);

        let max_x = work_area.right().saturating_sub(wi as i32).max(work_area.x);
        let max_y = work_area.bottom().saturating_sub(hi as i32).max(work_area.y);
        let x = (cell_x + ((cell_w.saturating_sub(wi)) / 2) as i32).clamp(work_area.x, max_x);
        let y = (cell_y + ((cell_h.saturating_sub(hi)) / 2) as i32).clamp(work_area.y, max_y);

        out.insert(
            serial.clone(),
            SavedWindowBounds {
                x,
                y,
                width: wi,
                height: hi,
            },
        );
    }

    out
}

pub fn clamp_window_bounds(bounds: SavedWindowBounds, work_area: WindowBounds) -> SavedWindowBounds {
    let min_w = 120.min(work_area.width.max(1));
    let min_h = 160.min(work_area.height.max(1));
    let wb = WindowBounds::new(bounds.x, bounds.y, bounds.width.max(min_w), bounds.height.max(min_h))
        .clamp_to_work_area(work_area);
    SavedWindowBounds {
        x: wb.x,
        y: wb.y,
        width: wb.width,
        height: wb.height,
    }
}

/// 5000-line ring buffer for the built-in ADB interactive terminal with ANSI SGR parsing.
pub const TERMINAL_MAX_LINES: usize = 5000;

#[derive(Debug, Clone, PartialEq)]
pub struct AnsiSpan {
    pub text: String,
    pub fg: Option<Color>,
    pub bold: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TerminalLine {
    pub spans: Vec<AnsiSpan>,
}

impl TerminalLine {
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for s in &self.spans {
            out.push_str(&s.text);
        }
        out
    }
}

#[derive(Debug, Clone)]
pub struct TerminalBuffer {
    lines: VecDeque<TerminalLine>,
    pending: String,
    active_fg: Option<Color>,
    active_bold: bool,
}

impl Default for TerminalBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalBuffer {
    pub fn new() -> Self {
        Self {
            lines: VecDeque::with_capacity(256),
            pending: String::new(),
            active_fg: None,
            active_bold: false,
        }
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.pending.clear();
        self.active_fg = None;
        self.active_bold = false;
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn lines(&self) -> &VecDeque<TerminalLine> {
        &self.lines
    }

    pub fn pending_line(&self) -> Option<TerminalLine> {
        if self.pending.is_empty() {
            None
        } else {
            let mut fg = self.active_fg;
            let mut bold = self.active_bold;
            Some(parse_line_with(&self.pending, &mut fg, &mut bold))
        }
    }

    pub fn push_chunk(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        for ch in text.chars() {
            match ch {
                '\r' => {}
                '\n' => {
                    let raw = std::mem::take(&mut self.pending);
                    let parsed = self.parse_line(&raw);
                    self.push_line(parsed);
                }
                '\x08' => {
                    self.pending.pop();
                }
                other => self.pending.push(other),
            }
        }
    }

    pub fn push_system_line(&mut self, msg: &str) {
        let parsed = self.parse_line(msg);
        self.push_line(parsed);
    }

    fn push_line(&mut self, line: TerminalLine) {
        if self.lines.len() >= TERMINAL_MAX_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    pub fn export_plain_text(&self) -> String {
        let mut out = String::new();
        for l in &self.lines {
            out.push_str(&l.plain_text());
            out.push('\n');
        }
        if let Some(pending) = self.pending_line() {
            out.push_str(&pending.plain_text());
        }
        out
    }

    fn parse_line(&mut self, raw: &str) -> TerminalLine {
        parse_line_with(raw, &mut self.active_fg, &mut self.active_bold)
    }
}

fn parse_line_with(raw: &str, active_fg: &mut Option<Color>, active_bold: &mut bool) -> TerminalLine {
    let mut spans = Vec::new();
    let mut current = String::new();
    let mut chars = raw.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            if !current.is_empty() {
                spans.push(AnsiSpan {
                    text: std::mem::take(&mut current),
                    fg: *active_fg,
                    bold: *active_bold,
                });
            }
            let mut seq = String::new();
            while let Some(&nc) = chars.peek() {
                chars.next();
                if nc.is_ascii_alphabetic() {
                    if nc == 'm' {
                        apply_sgr(&seq, active_fg, active_bold);
                    }
                    break;
                }
                seq.push(nc);
            }
        } else {
            current.push(c);
        }
    }

    if !current.is_empty() || spans.is_empty() {
        spans.push(AnsiSpan {
            text: current,
            fg: *active_fg,
            bold: *active_bold,
        });
    }

    TerminalLine { spans }
}

fn apply_sgr(seq: &str, active_fg: &mut Option<Color>, active_bold: &mut bool) {
    if seq.is_empty() {
        *active_fg = None;
        *active_bold = false;
        return;
    }
    for part in seq.split(';') {
        match part.parse::<u32>().unwrap_or(0) {
            0 => {
                *active_fg = None;
                *active_bold = false;
            }
            1 => *active_bold = true,
            22 => *active_bold = false,
            30 => *active_fg = Some(Color::from_rgb8(90, 90, 96)),
            31 | 91 => *active_fg = Some(Color::from_rgb8(255, 69, 58)),
            32 | 92 => *active_fg = Some(Color::from_rgb8(48, 209, 88)),
            33 | 93 => *active_fg = Some(Color::from_rgb8(255, 214, 10)),
            34 | 94 => *active_fg = Some(Color::from_rgb8(10, 132, 255)),
            35 | 95 => *active_fg = Some(Color::from_rgb8(191, 90, 242)),
            36 | 96 => *active_fg = Some(Color::from_rgb8(100, 210, 255)),
            37 | 97 => *active_fg = Some(Color::from_rgb8(242, 242, 247)),
            39 => *active_fg = None,
            _ => {}
        }
    }
}

/// Helper to create a sensible default KeymapProfile for games.
pub fn default_keymap_profile(name: &str) -> KeymapProfile {
    KeymapProfile {
        name: name.to_string(),
        nodes: vec![
            KeymapNode::JoystickWasd {
                id: "wasd-move".to_string(),
                up: 0x57,    // W
                down: 0x53,  // S
                left: 0x41,  // A
                right: 0x44, // D
                cx: 0.18,
                cy: 0.72,
                radius: 0.12,
            },
            KeymapNode::Tap {
                id: "fire".to_string(),
                key_code: 0x20, // Space
                label: "Fire".to_string(),
                x: 0.85,
                y: 0.75,
            },
            KeymapNode::CameraLook {
                id: "aim".to_string(),
                toggle_key: 0xC0, // ` / ~
                cx: 0.55,
                cy: 0.45,
                sensitivity: 1.0,
            },
        ],
    }
}

pub fn add_tap_node(profile: &mut KeymapProfile, key_code: u32, label: &str, x: f32, y: f32) {
    let idx = profile.nodes.len() + 1;
    profile.nodes.push(KeymapNode::Tap {
        id: format!("tap-{idx}"),
        key_code,
        label: label.to_string(),
        x: x.clamp(0.02, 0.98),
        y: y.clamp(0.02, 0.98),
    });
}

pub fn add_swipe_node(
    profile: &mut KeymapProfile,
    key_code: u32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    duration_ms: u64,
) {
    let idx = profile.nodes.len() + 1;
    profile.nodes.push(KeymapNode::Swipe {
        id: format!("swipe-{idx}"),
        key_code,
        x1: x1.clamp(0.02, 0.98),
        y1: y1.clamp(0.02, 0.98),
        x2: x2.clamp(0.02, 0.98),
        y2: y2.clamp(0.02, 0.98),
        duration_ms: duration_ms.clamp(40, 2000),
    });
}

pub fn add_macro_node(profile: &mut KeymapProfile, key_code: u32) {
    let idx = profile.nodes.len() + 1;
    profile.nodes.push(KeymapNode::Macro {
        id: format!("macro-{idx}"),
        key_code,
        ops: vec![
            MacroOp::Tap {
                x: 0.5,
                y: 0.5,
                hold_ms: 40,
            },
            MacroOp::WaitMs(100),
            MacroOp::Tap {
                x: 0.7,
                y: 0.7,
                hold_ms: 40,
            },
        ],
    });
}

pub fn move_keymap_node(profile: &mut KeymapProfile, index: usize, nx: f32, ny: f32) {
    let x = nx.clamp(0.02, 0.98);
    let y = ny.clamp(0.02, 0.98);
    if let Some(node) = profile.nodes.get_mut(index) {
        match node {
            KeymapNode::Tap { x: px, y: py, .. } => {
                *px = x;
                *py = y;
            }
            KeymapNode::JoystickWasd { cx, cy, .. } => {
                *cx = x;
                *cy = y;
            }
            KeymapNode::CameraLook { cx, cy, .. } => {
                *cx = x;
                *cy = y;
            }
            KeymapNode::Swipe { x1, y1, x2, y2, .. } => {
                let dx = *x2 - *x1;
                let dy = *y2 - *y1;
                *x1 = x;
                *y1 = y;
                *x2 = (x + dx).clamp(0.02, 0.98);
                *y2 = (y + dy).clamp(0.02, 0.98);
            }
            KeymapNode::Macro { .. } => {}
        }
    }
}

pub fn vk_display_name(vk: u32) -> String {
    match vk {
        0x20 => "Space".to_string(),
        0x0D => "Enter".to_string(),
        0x1B => "Esc".to_string(),
        0x10 => "Shift".to_string(),
        0x11 => "Ctrl".to_string(),
        0x12 => "Alt".to_string(),
        0xC0 => "`".to_string(),
        0x41..=0x5A => char::from(vk as u8).to_string(),
        0x30..=0x39 => char::from(vk as u8).to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        other => format!("0x{other:02X}"),
    }
}

pub fn iced_key_to_vk(key: &iced::keyboard::Key) -> Option<u32> {
    use iced::keyboard::key::Named;
    match key {
        iced::keyboard::Key::Character(s) => {
            let ch = s.chars().next()?;
            let upper = ch.to_ascii_uppercase();
            match upper {
                'A'..='Z' | '0'..='9' => Some(upper as u32),
                '`' | '~' => Some(0xC0),
                ' ' => Some(0x20),
                _ => None,
            }
        }
        iced::keyboard::Key::Named(named) => match named {
            Named::Space => Some(0x20),
            Named::Enter => Some(0x0D),
            Named::Escape => Some(0x1B),
            Named::Shift => Some(0x10),
            Named::Control => Some(0x11),
            Named::Alt => Some(0x12),
            Named::F1 => Some(0x70),
            Named::F2 => Some(0x71),
            Named::F3 => Some(0x72),
            Named::F4 => Some(0x73),
            Named::F5 => Some(0x74),
            Named::F6 => Some(0x75),
            Named::F7 => Some(0x76),
            Named::F8 => Some(0x77),
            Named::F9 => Some(0x78),
            Named::F10 => Some(0x79),
            Named::F11 => Some(0x7A),
            Named::F12 => Some(0x7B),
            _ => None,
        },
        _ => None,
    }
}

/// Maps an Iced keyboard key to an Android KeyEvent keycode for fallback input.
pub fn iced_key_to_android_keycode(key: &iced::keyboard::Key) -> Option<i32> {
    use iced::keyboard::key::Named;
    match key {
        iced::keyboard::Key::Character(s) => {
            let ch = s.chars().next()?.to_ascii_uppercase();
            match ch {
                'A'..='Z' => Some(29 + (ch as i32 - 'A' as i32)),
                '0'..='9' => Some(7 + (ch as i32 - '0' as i32)),
                ' ' => Some(62),
                _ => None,
            }
        }
        iced::keyboard::Key::Named(named) => match named {
            Named::Enter => Some(66),
            Named::Escape => Some(111),
            Named::Backspace => Some(67),
            Named::Space => Some(62),
            Named::ArrowUp => Some(19),
            Named::ArrowDown => Some(20),
            Named::ArrowLeft => Some(21),
            Named::ArrowRight => Some(22),
            _ => None,
        },
        _ => None,
    }
}

/// Formats byte count cleanly using human-readable units.
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
