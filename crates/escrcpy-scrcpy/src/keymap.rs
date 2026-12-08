use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::MissedTickBehavior;

use crate::control::ControlChannelHandle;
use crate::protocol::{
    AKEY_EVENT_ACTION_DOWN, AKEY_EVENT_ACTION_UP, AMOTION_EVENT_ACTION_DOWN,
    AMOTION_EVENT_ACTION_MOVE, AMOTION_EVENT_ACTION_UP, ControlMessage,
};
use crate::{Result, ScrcpyError};

pub const POINTER_SLOT_COUNT: usize = 10;
pub const DEFAULT_POINTER_BASE_ID: i64 = 100;

/// Logical owner key for a synthetic multi-touch pointer slot.
#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum TouchSlotKey {
    Key(u32),
    Joystick,
    CameraLook,
    Macro(String),
    PointerIndex(u8),
}

/// Deterministic 10-slot pointer ID allocator (`100..=109` by default) preventing
/// multi-touch ID collisions between keymap actions, WASD stick, camera look, and macros.
#[derive(Debug, Clone)]
pub struct PointerAllocator {
    base_id: i64,
    slots: [Option<TouchSlotKey>; POINTER_SLOT_COUNT],
}

impl Default for PointerAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerAllocator {
    /// Creates an allocator with 10 deterministic pointer IDs `100..=109`.
    pub fn new() -> Self {
        Self::with_base_id(DEFAULT_POINTER_BASE_ID)
    }

    /// Creates an allocator with 10 deterministic pointer IDs `base_id..base_id+10`.
    pub fn with_base_id(base_id: i64) -> Self {
        Self {
            base_id,
            slots: std::array::from_fn(|_| None),
        }
    }

    /// Allocates (or reuses if already held) the lowest free slot for `key`.
    /// Returns `None` if all 10 pointer slots are currently occupied.
    pub fn press(&mut self, key: TouchSlotKey) -> Option<i64> {
        if let Some(existing) = self.get(&key) {
            return Some(existing);
        }
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(key);
                return Some(self.base_id + idx as i64);
            }
        }
        None
    }

    /// Looks up the active `pointer_id` assigned to `key`, if held.
    pub fn get(&self, key: &TouchSlotKey) -> Option<i64> {
        self.slots
            .iter()
            .position(|s| s.as_ref() == Some(key))
            .map(|idx| self.base_id + idx as i64)
    }

    /// Releases `key` and returns its freed `pointer_id`.
    pub fn release(&mut self, key: &TouchSlotKey) -> Option<i64> {
        let idx = self.slots.iter().position(|s| s.as_ref() == Some(key))?;
        self.slots[idx] = None;
        Some(self.base_id + idx as i64)
    }

    /// Releases all currently held pointer slots in slot order for `ACTION_UP` cleanup.
    pub fn release_all(&mut self) -> Vec<(TouchSlotKey, i64)> {
        let mut released = Vec::new();
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if let Some(key) = slot.take() {
                released.push((key, self.base_id + idx as i64));
            }
        }
        released
    }

    /// Returns the number of currently held pointer slots.
    pub fn active_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MacroOp {
    Tap { x: f32, y: f32, hold_ms: u64 },
    Swipe {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        duration_ms: u64,
    },
    WaitMs(u64),
    Keycode { keycode: i32, meta: i32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeymapNode {
    Tap {
        id: String,
        key_code: u32,
        label: String,
        x: f32,
        y: f32,
    },
    JoystickWasd {
        id: String,
        up: u32,
        down: u32,
        left: u32,
        right: u32,
        cx: f32,
        cy: f32,
        radius: f32,
    },
    Swipe {
        id: String,
        key_code: u32,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        duration_ms: u64,
    },
    CameraLook {
        id: String,
        toggle_key: u32,
        cx: f32,
        cy: f32,
        sensitivity: f32,
    },
    Macro {
        id: String,
        key_code: u32,
        ops: Vec<MacroOp>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct KeymapProfile {
    pub name: String,
    pub nodes: Vec<KeymapNode>,
}

impl KeymapProfile {
    /// Serializes this profile to pretty JSON.
    pub fn to_json_string(&self) -> Result<String> {
        serde_json::to_string_pretty(self)
            .map_err(|e| ScrcpyError::Protocol(format!("keymap JSON serialize failed: {e}")))
    }

    /// Parses a [`KeymapProfile`] from a JSON string.
    pub fn from_json_str(raw: &str) -> Result<Self> {
        serde_json::from_str(raw)
            .map_err(|e| ScrcpyError::Protocol(format!("keymap JSON parse failed: {e}")))
    }

    /// Loads a [`KeymapProfile`] from disk.
    pub async fn load_json(path: &Path) -> Result<Self> {
        let content = tokio::fs::read_to_string(path).await?;
        Self::from_json_str(&content)
    }

    /// Atomically saves this [`KeymapProfile`] as JSON to `path`.
    pub async fn save_json(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent).await?;
        }
        let json = self.to_json_string()?;
        let tmp = path.with_extension("json.tmp");
        tokio::fs::write(&tmp, json.as_bytes()).await?;
        tokio::fs::rename(&tmp, path).await?;
        Ok(())
    }
}

/// 60Hz WASD virtual joystick state with smooth normalized interpolation.
#[derive(Debug, Clone)]
pub struct WasdStickState {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub cur_dx: f32,
    pub cur_dy: f32,
    pub active: bool,
    pub smoothing: f32,
}

impl WasdStickState {
    pub fn new(cx: f32, cy: f32, radius: f32) -> Self {
        Self {
            cx,
            cy,
            radius,
            up: false,
            down: false,
            left: false,
            right: false,
            cur_dx: 0.0,
            cur_dy: 0.0,
            active: false,
            smoothing: 0.45,
        }
    }

    /// Computes normalized target vector `(dx, dy)` in unit circle.
    pub fn target_vector(&self) -> (f32, f32) {
        let mut dx = 0.0f32;
        let mut dy = 0.0f32;
        if self.left {
            dx -= 1.0;
        }
        if self.right {
            dx += 1.0;
        }
        if self.up {
            dy -= 1.0;
        }
        if self.down {
            dy += 1.0;
        }
        let mag = (dx * dx + dy * dy).sqrt();
        if mag > 1.0 {
            dx /= mag;
            dy /= mag;
        }
        (dx, dy)
    }

    pub fn any_pressed(&self) -> bool {
        self.up || self.down || self.left || self.right
    }

    /// Advances one 60Hz tick, returning `(action, norm_x, norm_y)` if a touch event should be emitted.
    pub fn step(&mut self) -> Option<(u8, f32, f32)> {
        let pressed = self.any_pressed();
        if !pressed {
            if self.active {
                self.active = false;
                self.cur_dx = 0.0;
                self.cur_dy = 0.0;
                return Some((AMOTION_EVENT_ACTION_UP, self.cx, self.cy));
            }
            return None;
        }

        let (tx, ty) = self.target_vector();
        if !self.active {
            self.active = true;
            self.cur_dx = tx * self.smoothing;
            self.cur_dy = ty * self.smoothing;
            return Some((
                AMOTION_EVENT_ACTION_DOWN,
                (self.cx + self.cur_dx * self.radius).clamp(0.0, 1.0),
                (self.cy + self.cur_dy * self.radius).clamp(0.0, 1.0),
            ));
        }

        self.cur_dx += (tx - self.cur_dx) * self.smoothing;
        self.cur_dy += (ty - self.cur_dy) * self.smoothing;
        Some((
            AMOTION_EVENT_ACTION_MOVE,
            (self.cx + self.cur_dx * self.radius).clamp(0.0, 1.0),
            (self.cy + self.cur_dy * self.radius).clamp(0.0, 1.0),
        ))
    }
}

/// Runtime dispatcher translating key/mouse events through [`KeymapProfile`] and
/// [`PointerAllocator`] into `scrcpy-server` control messages.
pub struct KeymapRuntime {
    profile: KeymapProfile,
    allocator: PointerAllocator,
    screen_w: u16,
    screen_h: u16,
    channel: ControlChannelHandle,
    held_positions: HashMap<TouchSlotKey, (i32, i32)>,
    joystick: Option<(u32, u32, u32, u32, WasdStickState)>,
    camera_look_active: bool,
    camera_pos: (f32, f32),
}

impl KeymapRuntime {
    pub fn new(
        profile: KeymapProfile,
        screen_w: u16,
        screen_h: u16,
        channel: ControlChannelHandle,
    ) -> Self {
        let joystick = profile.nodes.iter().find_map(|n| match n {
            KeymapNode::JoystickWasd {
                up,
                down,
                left,
                right,
                cx,
                cy,
                radius,
                ..
            } => Some((
                *up,
                *down,
                *left,
                *right,
                WasdStickState::new(*cx, *cy, *radius),
            )),
            _ => None,
        });

        Self {
            profile,
            allocator: PointerAllocator::new(),
            screen_w: screen_w.max(1),
            screen_h: screen_h.max(1),
            channel,
            held_positions: HashMap::new(),
            joystick,
            camera_look_active: false,
            camera_pos: (0.5, 0.5),
        }
    }

    pub fn set_screen_size(&mut self, width: u16, height: u16) {
        self.screen_w = width.max(1);
        self.screen_h = height.max(1);
    }

    pub fn allocator(&self) -> &PointerAllocator {
        &self.allocator
    }

    pub fn is_camera_look_active(&self) -> bool {
        self.camera_look_active
    }

    fn norm_to_px(&self, nx: f32, ny: f32) -> (i32, i32) {
        let w = i32::from(self.screen_w);
        let h = i32::from(self.screen_h);
        let x = (nx.clamp(0.0, 1.0) * (w - 1) as f32).round() as i32;
        let y = (ny.clamp(0.0, 1.0) * (h - 1) as f32).round() as i32;
        (x.clamp(0, w - 1), y.clamp(0, h - 1))
    }

    async fn send_touch(&self, action: u8, pointer_id: i64, x: i32, y: i32, pressure: f32) -> Result<()> {
        self.channel
            .send(ControlMessage::InjectTouchEvent {
                action,
                pointer_id,
                x,
                y,
                screen_w: self.screen_w,
                screen_h: self.screen_h,
                pressure,
                action_button: 0,
                buttons: 0,
            })
            .await
    }

    /// Processes a key-down event against the active [`KeymapProfile`].
    pub async fn on_key_down(&mut self, key_code: u32) -> Result<bool> {
        if let Some((up, down, left, right, stick)) = &mut self.joystick {
            if key_code == *up {
                stick.up = true;
                return Ok(true);
            }
            if key_code == *down {
                stick.down = true;
                return Ok(true);
            }
            if key_code == *left {
                stick.left = true;
                return Ok(true);
            }
            if key_code == *right {
                stick.right = true;
                return Ok(true);
            }
        }

        let nodes = self.profile.nodes.clone();
        for node in nodes {
            match node {
                KeymapNode::Tap {
                    key_code: kc, x, y, ..
                } if kc == key_code => {
                    let slot_key = TouchSlotKey::Key(kc);
                    if self.allocator.get(&slot_key).is_some() {
                        return Ok(true);
                    }
                    if let Some(pid) = self.allocator.press(slot_key.clone()) {
                        let (px, py) = self.norm_to_px(x, y);
                        self.held_positions.insert(slot_key, (px, py));
                        self.send_touch(AMOTION_EVENT_ACTION_DOWN, pid, px, py, 1.0)
                            .await?;
                    }
                    return Ok(true);
                }
                KeymapNode::CameraLook {
                    toggle_key, cx, cy, ..
                } if toggle_key == key_code => {
                    self.camera_look_active = !self.camera_look_active;
                    if self.camera_look_active {
                        self.camera_pos = (cx, cy);
                        if let Some(pid) = self.allocator.press(TouchSlotKey::CameraLook) {
                            let (px, py) = self.norm_to_px(cx, cy);
                            self.held_positions
                                .insert(TouchSlotKey::CameraLook, (px, py));
                            self.send_touch(AMOTION_EVENT_ACTION_DOWN, pid, px, py, 1.0)
                                .await?;
                        }
                    } else if let Some(pid) = self.allocator.release(&TouchSlotKey::CameraLook) {
                        let (px, py) = self
                            .held_positions
                            .remove(&TouchSlotKey::CameraLook)
                            .unwrap_or_else(|| self.norm_to_px(self.camera_pos.0, self.camera_pos.1));
                        self.send_touch(AMOTION_EVENT_ACTION_UP, pid, px, py, 0.0)
                            .await?;
                    }
                    return Ok(true);
                }
                KeymapNode::Swipe {
                    id,
                    key_code: kc,
                    x1,
                    y1,
                    x2,
                    y2,
                    duration_ms,
                } if kc == key_code => {
                    self.spawn_swipe(TouchSlotKey::Macro(id), x1, y1, x2, y2, duration_ms);
                    return Ok(true);
                }
                KeymapNode::Macro {
                    id,
                    key_code: kc,
                    ops,
                } if kc == key_code => {
                    self.spawn_macro(id, ops);
                    return Ok(true);
                }
                _ => {}
            }
        }
        Ok(false)
    }

    /// Processes a key-up event against the active [`KeymapProfile`].
    pub async fn on_key_up(&mut self, key_code: u32) -> Result<bool> {
        if let Some((up, down, left, right, stick)) = &mut self.joystick {
            if key_code == *up {
                stick.up = false;
                return Ok(true);
            }
            if key_code == *down {
                stick.down = false;
                return Ok(true);
            }
            if key_code == *left {
                stick.left = false;
                return Ok(true);
            }
            if key_code == *right {
                stick.right = false;
                return Ok(true);
            }
        }

        let slot_key = TouchSlotKey::Key(key_code);
        if let Some(pid) = self.allocator.release(&slot_key) {
            let (px, py) = self.held_positions.remove(&slot_key).unwrap_or((0, 0));
            self.send_touch(AMOTION_EVENT_ACTION_UP, pid, px, py, 0.0)
                .await?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Applies mouse-delta movement when `CameraLook` is toggled on.
    pub async fn on_mouse_delta(&mut self, dx: i32, dy: i32) -> Result<bool> {
        if !self.camera_look_active {
            return Ok(false);
        }
        let Some((cx, cy, sensitivity)) = self.profile.nodes.iter().find_map(|n| match n {
            KeymapNode::CameraLook {
                cx,
                cy,
                sensitivity,
                ..
            } => Some((*cx, *cy, *sensitivity)),
            _ => None,
        }) else {
            return Ok(false);
        };

        let Some(pid) = self.allocator.get(&TouchSlotKey::CameraLook) else {
            return Ok(false);
        };

        let step_x = (dx as f32 * sensitivity) / f32::from(self.screen_w);
        let step_y = (dy as f32 * sensitivity) / f32::from(self.screen_h);
        let next_x = self.camera_pos.0 + step_x;
        let next_y = self.camera_pos.1 + step_y;

        // Re-center anchor seamlessly if pointer nears screen edge.
        if next_x <= 0.05 || next_x >= 0.95 || next_y <= 0.05 || next_y >= 0.95 {
            let (old_px, old_py) = self.norm_to_px(self.camera_pos.0, self.camera_pos.1);
            self.send_touch(AMOTION_EVENT_ACTION_UP, pid, old_px, old_py, 0.0)
                .await?;
            self.camera_pos = (cx, cy);
            let (new_px, new_py) = self.norm_to_px(cx, cy);
            self.held_positions
                .insert(TouchSlotKey::CameraLook, (new_px, new_py));
            self.send_touch(AMOTION_EVENT_ACTION_DOWN, pid, new_px, new_py, 1.0)
                .await?;
            return Ok(true);
        }

        self.camera_pos = (next_x, next_y);
        let (px, py) = self.norm_to_px(next_x, next_y);
        self.held_positions
            .insert(TouchSlotKey::CameraLook, (px, py));
        self.send_touch(AMOTION_EVENT_ACTION_MOVE, pid, px, py, 1.0)
            .await?;
        Ok(true)
    }

    /// Advances one 60Hz WASD joystick tick and sends `DOWN`/`MOVE`/`UP` as needed.
    pub async fn tick_joystick(&mut self) -> Result<()> {
        let Some((_, _, _, _, ref mut stick)) = self.joystick else {
            return Ok(());
        };
        let Some((action, nx, ny)) = stick.step() else {
            return Ok(());
        };

        let (px, py) = self.norm_to_px(nx, ny);
        match action {
            AMOTION_EVENT_ACTION_DOWN => {
                if let Some(pid) = self.allocator.press(TouchSlotKey::Joystick) {
                    self.held_positions.insert(TouchSlotKey::Joystick, (px, py));
                    self.send_touch(AMOTION_EVENT_ACTION_DOWN, pid, px, py, 1.0)
                        .await?;
                }
            }
            AMOTION_EVENT_ACTION_MOVE => {
                if let Some(pid) = self.allocator.get(&TouchSlotKey::Joystick) {
                    self.held_positions.insert(TouchSlotKey::Joystick, (px, py));
                    self.send_touch(AMOTION_EVENT_ACTION_MOVE, pid, px, py, 1.0)
                        .await?;
                }
            }
            AMOTION_EVENT_ACTION_UP => {
                if let Some(pid) = self.allocator.release(&TouchSlotKey::Joystick) {
                    self.held_positions.remove(&TouchSlotKey::Joystick);
                    self.send_touch(AMOTION_EVENT_ACTION_UP, pid, px, py, 0.0)
                        .await?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Emits `ACTION_UP` for every currently held pointer slot (called on HUD deactivate/exit).
    pub async fn release_all(&mut self) -> Result<()> {
        self.camera_look_active = false;
        if let Some((_, _, _, _, stick)) = &mut self.joystick {
            stick.up = false;
            stick.down = false;
            stick.left = false;
            stick.right = false;
            stick.active = false;
            stick.cur_dx = 0.0;
            stick.cur_dy = 0.0;
        }
        let released = self.allocator.release_all();
        for (key, pid) in released {
            let (px, py) = self.held_positions.remove(&key).unwrap_or((0, 0));
            let _ = self
                .send_touch(AMOTION_EVENT_ACTION_UP, pid, px, py, 0.0)
                .await;
        }
        Ok(())
    }

    fn spawn_swipe(
        &mut self,
        slot_key: TouchSlotKey,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        duration_ms: u64,
    ) {
        let Some(pid) = self.allocator.press(slot_key.clone()) else {
            return;
        };
        let channel = self.channel.clone();
        let screen_w = self.screen_w;
        let screen_h = self.screen_h;
        let p1 = self.norm_to_px(x1, y1);
        let p2 = self.norm_to_px(x2, y2);
        self.allocator.release(&slot_key);
        tokio::spawn(async move {
            let _ = execute_swipe(&channel, pid, screen_w, screen_h, p1, p2, duration_ms).await;
        });
    }

    fn spawn_macro(&mut self, id: String, ops: Vec<MacroOp>) {
        let Some(pid) = self.allocator.press(TouchSlotKey::Macro(id.clone())) else {
            return;
        };
        self.allocator.release(&TouchSlotKey::Macro(id));
        let channel = self.channel.clone();
        let screen_w = self.screen_w;
        let screen_h = self.screen_h;
        tokio::spawn(async move {
            for op in ops {
                match op {
                    MacroOp::Tap { x, y, hold_ms } => {
                        let px = ((x.clamp(0.0, 1.0)) * f32::from(screen_w - 1)).round() as i32;
                        let py = ((y.clamp(0.0, 1.0)) * f32::from(screen_h - 1)).round() as i32;
                        let _ = channel
                            .send(ControlMessage::InjectTouchEvent {
                                action: AMOTION_EVENT_ACTION_DOWN,
                                pointer_id: pid,
                                x: px,
                                y: py,
                                screen_w,
                                screen_h,
                                pressure: 1.0,
                                action_button: 0,
                                buttons: 0,
                            })
                            .await;
                        if hold_ms > 0 {
                            tokio::time::sleep(Duration::from_millis(hold_ms)).await;
                        }
                        let _ = channel
                            .send(ControlMessage::InjectTouchEvent {
                                action: AMOTION_EVENT_ACTION_UP,
                                pointer_id: pid,
                                x: px,
                                y: py,
                                screen_w,
                                screen_h,
                                pressure: 0.0,
                                action_button: 0,
                                buttons: 0,
                            })
                            .await;
                    }
                    MacroOp::Swipe {
                        x1,
                        y1,
                        x2,
                        y2,
                        duration_ms,
                    } => {
                        let p1 = (
                            ((x1.clamp(0.0, 1.0)) * f32::from(screen_w - 1)).round() as i32,
                            ((y1.clamp(0.0, 1.0)) * f32::from(screen_h - 1)).round() as i32,
                        );
                        let p2 = (
                            ((x2.clamp(0.0, 1.0)) * f32::from(screen_w - 1)).round() as i32,
                            ((y2.clamp(0.0, 1.0)) * f32::from(screen_h - 1)).round() as i32,
                        );
                        let _ = execute_swipe(
                            &channel,
                            pid,
                            screen_w,
                            screen_h,
                            p1,
                            p2,
                            duration_ms,
                        )
                        .await;
                    }
                    MacroOp::WaitMs(ms) => {
                        tokio::time::sleep(Duration::from_millis(ms)).await;
                    }
                    MacroOp::Keycode { keycode, meta } => {
                        let _ = channel
                            .send(ControlMessage::InjectKeycode {
                                action: AKEY_EVENT_ACTION_DOWN,
                                keycode,
                                repeat: 0,
                                meta_state: meta,
                            })
                            .await;
                        let _ = channel
                            .send(ControlMessage::InjectKeycode {
                                action: AKEY_EVENT_ACTION_UP,
                                keycode,
                                repeat: 0,
                                meta_state: meta,
                            })
                            .await;
                    }
                }
            }
        });
    }
}

async fn execute_swipe(
    channel: &ControlChannelHandle,
    pointer_id: i64,
    screen_w: u16,
    screen_h: u16,
    p1: (i32, i32),
    p2: (i32, i32),
    duration_ms: u64,
) -> Result<()> {
    let steps = (duration_ms / 16).clamp(2, 60) as usize;
    let step_delay = Duration::from_millis((duration_ms / steps as u64).max(1));
    let mut ticker = tokio::time::interval(step_delay);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

    channel
        .send(ControlMessage::InjectTouchEvent {
            action: AMOTION_EVENT_ACTION_DOWN,
            pointer_id,
            x: p1.0,
            y: p1.1,
            screen_w,
            screen_h,
            pressure: 1.0,
            action_button: 0,
            buttons: 0,
        })
        .await?;

    for i in 1..steps {
        ticker.tick().await;
        let t = i as f32 / steps as f32;
        let x = (p1.0 as f32 + (p2.0 - p1.0) as f32 * t).round() as i32;
        let y = (p1.1 as f32 + (p2.1 - p1.1) as f32 * t).round() as i32;
        channel
            .send(ControlMessage::InjectTouchEvent {
                action: AMOTION_EVENT_ACTION_MOVE,
                pointer_id,
                x,
                y,
                screen_w,
                screen_h,
                pressure: 1.0,
                action_button: 0,
                buttons: 0,
            })
            .await?;
    }

    ticker.tick().await;
    channel
        .send(ControlMessage::InjectTouchEvent {
            action: AMOTION_EVENT_ACTION_UP,
            pointer_id,
            x: p2.0,
            y: p2.1,
            screen_w,
            screen_h,
            pressure: 0.0,
            action_button: 0,
            buttons: 0,
        })
        .await
}
