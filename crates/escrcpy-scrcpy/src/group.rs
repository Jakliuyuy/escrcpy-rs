use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use escrcpy_adb::AdbClient;
use tokio::task::JoinSet;

use crate::control::ControlChannelHandle;
use crate::protocol::ControlMessage;
use crate::Result;

#[derive(Debug, Clone)]
pub struct FollowerDevice {
    pub serial: String,
    pub channel: ControlChannelHandle,
    pub width: u32,
    pub height: u32,
    /// Android Surface rotation (`0`=0°, `1`=90°, `2`=180°, `3`=270°).
    pub rotation: u8,
}

impl FollowerDevice {
    /// Returns the effective active `(width, height)` accounting for surface rotation.
    /// When `rotation` is 1 (90°) or 3 (270°), natural portrait width & height are swapped.
    pub fn effective_dimensions(&self) -> (u32, u32) {
        effective_dimensions(self.width, self.height, self.rotation)
    }
}

/// Returns effective `(width, height)` given natural `(width, height)` and `rotation` (`0..=3`).
#[inline]
pub fn effective_dimensions(width: u32, height: u32, rotation: u8) -> (u32, u32) {
    let w = width.max(1);
    let h = height.max(1);
    if rotation % 2 == 1 {
        (h, w)
    } else {
        (w, h)
    }
}

/// Normalizes `(master_x, master_y)` from `(master_w, master_h)` to a follower's effective
/// `(width, height)` (accounting for `rotation`), clamping to `[0, eff_w - 1] x [0, eff_h - 1]`.
///
/// Returns `(x, y, eff_w_u16, eff_h_u16)`.
pub fn normalize_and_clamp_coords(
    master_w: u32,
    master_h: u32,
    follower_w: u32,
    follower_h: u32,
    rotation: u8,
    master_x: i32,
    master_y: i32,
) -> (i32, i32, u16, u16) {
    let mw = master_w.max(1) as f64;
    let mh = master_h.max(1) as f64;
    let (eff_w, eff_h) = effective_dimensions(follower_w, follower_h, rotation);

    let nx = (master_x as f64 / mw).clamp(0.0, 1.0);
    let ny = (master_y as f64 / mh).clamp(0.0, 1.0);

    let max_x = (eff_w - 1) as i32;
    let max_y = (eff_h - 1) as i32;

    let fx = (nx * eff_w as f64).round() as i32;
    let fy = (ny * eff_h as f64).round() as i32;

    (
        fx.clamp(0, max_x),
        fy.clamp(0, max_y),
        eff_w.min(u32::from(u16::MAX)) as u16,
        eff_h.min(u32::from(u16::MAX)) as u16,
    )
}

/// Real-time multi-device group control broadcaster (`<5ms` local concurrent fanout).
pub struct GroupController {
    master_width: u32,
    master_height: u32,
    followers: HashMap<String, FollowerDevice>,
    clipboard_seq: AtomicU64,
}

impl Default for GroupController {
    fn default() -> Self {
        Self::new(720, 1280)
    }
}

impl GroupController {
    pub fn new(master_width: u32, master_height: u32) -> Self {
        Self {
            master_width: master_width.max(1),
            master_height: master_height.max(1),
            followers: HashMap::new(),
            clipboard_seq: AtomicU64::new(1),
        }
    }

    pub fn set_master_size(&mut self, width: u32, height: u32) {
        self.master_width = width.max(1);
        self.master_height = height.max(1);
    }

    pub fn master_size(&self) -> (u32, u32) {
        (self.master_width, self.master_height)
    }

    pub fn upsert_follower(&mut self, follower: FollowerDevice) {
        self.followers.insert(follower.serial.clone(), follower);
    }

    pub fn remove_follower(&mut self, serial: &str) {
        self.followers.remove(serial);
    }

    pub fn follower(&self, serial: &str) -> Option<&FollowerDevice> {
        self.followers.get(serial)
    }

    pub fn follower_count(&self) -> usize {
        self.followers.len()
    }

    /// Queries `wm size` + `dumpsys window displays`/`dumpsys input` via [`AdbClient::display_geometry`]
    /// and updates the follower's cached `(width, height, rotation)`.
    pub async fn refresh_follower_geometry(&mut self, adb: &AdbClient, serial: &str) -> Result<()> {
        let geom = adb.display_geometry(serial).await?;
        if let Some(f) = self.followers.get_mut(serial) {
            if geom.width > 0 && geom.height > 0 {
                f.width = geom.width;
                f.height = geom.height;
            }
            f.rotation = geom.rotation;
        }
        Ok(())
    }

    /// Normalizes `(master_x, master_y)` to each follower's effective dimensions (clamped to
    /// `[0, w-1] x [0, h-1]`) and dispatches `InjectTouchEvent` concurrently across all followers.
    pub async fn broadcast_touch(
        &self,
        action: u8,
        pointer_id: i64,
        master_x: i32,
        master_y: i32,
        pressure: f32,
    ) -> Vec<(String, Result<()>)> {
        let mut set = JoinSet::new();
        for (serial, follower) in &self.followers {
            let serial = serial.clone();
            let channel = follower.channel.clone();
            let (fx, fy, screen_w, screen_h) = normalize_and_clamp_coords(
                self.master_width,
                self.master_height,
                follower.width,
                follower.height,
                follower.rotation,
                master_x,
                master_y,
            );
            set.spawn(async move {
                let res = channel
                    .send(ControlMessage::InjectTouchEvent {
                        action,
                        pointer_id,
                        x: fx,
                        y: fy,
                        screen_w,
                        screen_h,
                        pressure,
                        action_button: 0,
                        buttons: 0,
                    })
                    .await;
                (serial, res)
            });
        }

        let mut results = Vec::with_capacity(self.followers.len());
        while let Some(joined) = set.join_next().await {
            if let Ok(item) = joined {
                results.push(item);
            }
        }
        results
    }

    /// Normalizes `(master_x, master_y)` and broadcasts `InjectScrollEvent` concurrently.
    pub async fn broadcast_scroll(
        &self,
        master_x: i32,
        master_y: i32,
        h_scroll: f32,
        v_scroll: f32,
        buttons: i32,
    ) -> Vec<(String, Result<()>)> {
        let mut set = JoinSet::new();
        for (serial, follower) in &self.followers {
            let serial = serial.clone();
            let channel = follower.channel.clone();
            let (fx, fy, screen_w, screen_h) = normalize_and_clamp_coords(
                self.master_width,
                self.master_height,
                follower.width,
                follower.height,
                follower.rotation,
                master_x,
                master_y,
            );
            set.spawn(async move {
                let res = channel
                    .send(ControlMessage::InjectScrollEvent {
                        x: fx,
                        y: fy,
                        screen_w,
                        screen_h,
                        h_scroll,
                        v_scroll,
                        buttons,
                    })
                    .await;
                (serial, res)
            });
        }

        let mut results = Vec::with_capacity(self.followers.len());
        while let Some(joined) = set.join_next().await {
            if let Ok(item) = joined {
                results.push(item);
            }
        }
        results
    }

    /// Concurrently broadcasts a keycode event to all follower devices.
    pub async fn broadcast_key(&self, action: u8, keycode: i32, repeat: i32, meta_state: i32) {
        let mut set = JoinSet::new();
        for follower in self.followers.values() {
            let channel = follower.channel.clone();
            set.spawn(async move {
                let _ = channel
                    .send(ControlMessage::InjectKeycode {
                        action,
                        keycode,
                        repeat,
                        meta_state,
                    })
                    .await;
            });
        }
        while set.join_next().await.is_some() {}
    }

    /// Concurrently broadcasts a clipboard update (with optional paste) to all follower devices.
    pub async fn broadcast_clipboard(&self, text: &str, paste: bool) {
        let seq = self.clipboard_seq.fetch_add(1, Ordering::Relaxed);
        let text = text.to_string();
        let mut set = JoinSet::new();
        for follower in self.followers.values() {
            let channel = follower.channel.clone();
            let t = text.clone();
            set.spawn(async move {
                let _ = channel
                    .send(ControlMessage::SetClipboard {
                        sequence: seq,
                        paste,
                        text: t,
                    })
                    .await;
            });
        }
        while set.join_next().await.is_some() {}
    }
}
