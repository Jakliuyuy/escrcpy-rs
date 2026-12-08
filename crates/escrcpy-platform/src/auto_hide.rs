use std::time::{Duration, Instant};

use crate::types::{DockEdge, WindowBounds};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoHideState {
    Visible,
    Peeking,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoHideConfig {
    pub snap_threshold_px: i32,
    pub visible_lip_px: u32,
    pub slide_duration: Duration,
    pub hover_dwell: Duration,
    pub leave_cooldown: Duration,
    pub reduce_motion: bool,
}

impl Default for AutoHideConfig {
    fn default() -> Self {
        Self {
            snap_threshold_px: 10,
            visible_lip_px: 2,
            slide_duration: Duration::from_millis(200),
            hover_dwell: Duration::from_millis(100),
            leave_cooldown: Duration::from_millis(300),
            reduce_motion: false,
        }
    }
}

/// Pure state machine for edge-docked floating control bars with snap, lip peek,
/// hover dwell, leave cooldown, and Reduce Motion support.
#[derive(Debug, Clone)]
pub struct EdgeAutoHideController {
    config: AutoHideConfig,
    edge: DockEdge,
    state: AutoHideState,
    enabled: bool,
    pinned: bool,
    pointer_inside: bool,
    hover_since: Option<Instant>,
    leave_since: Option<Instant>,
    anim_start: Option<Instant>,
    anim_from: f32,
    anim_to: f32,
    progress: f32, // 0.0 = fully visible, 1.0 = fully hidden (leaving visible_lip_px)
}

impl Default for EdgeAutoHideController {
    fn default() -> Self {
        Self::new(AutoHideConfig::default())
    }
}

impl EdgeAutoHideController {
    pub fn new(config: AutoHideConfig) -> Self {
        Self {
            config,
            edge: DockEdge::None,
            state: AutoHideState::Visible,
            enabled: true,
            pinned: false,
            pointer_inside: false,
            hover_since: None,
            leave_since: None,
            anim_start: None,
            anim_from: 0.0,
            anim_to: 0.0,
            progress: 0.0,
        }
    }

    pub fn config(&self) -> AutoHideConfig {
        self.config
    }

    pub fn set_reduce_motion(&mut self, reduce_motion: bool) {
        self.config.reduce_motion = reduce_motion;
        if reduce_motion {
            self.progress = self.anim_to;
            self.anim_start = None;
        }
    }

    pub fn set_enabled(&mut self, enabled: bool, now: Instant) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !enabled {
            self.edge = DockEdge::None;
            self.hover_since = None;
            self.leave_since = None;
            self.transition_to(AutoHideState::Visible, 0.0, now);
        } else if !self.pinned && self.edge != DockEdge::None && !self.pointer_inside {
            self.leave_since = Some(now);
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_pinned(&mut self, pinned: bool, now: Instant) {
        if self.pinned == pinned {
            return;
        }
        self.pinned = pinned;
        if pinned {
            self.hover_since = None;
            self.leave_since = None;
            self.transition_to(AutoHideState::Visible, 0.0, now);
        } else if self.enabled && self.edge != DockEdge::None && !self.pointer_inside {
            self.leave_since = Some(now);
        }
    }

    pub fn is_pinned(&self) -> bool {
        self.pinned
    }

    pub fn edge(&self) -> DockEdge {
        self.edge
    }

    pub fn state(&self) -> AutoHideState {
        self.state
    }

    pub fn hide_progress(&self) -> f32 {
        self.progress
    }

    pub fn is_animating(&self) -> bool {
        self.anim_start.is_some()
    }

    /// Detects whether `bar` is within `snap_threshold_px` of a dockable edge of `work_area`.
    pub fn detect_dock_edge(
        bar: WindowBounds,
        work_area: WindowBounds,
        snap_threshold_px: i32,
    ) -> DockEdge {
        let thresh = snap_threshold_px.max(0);
        let dist_left = (bar.x - work_area.x).abs();
        let dist_right = (work_area.right() - bar.right()).abs();
        let dist_top = (bar.y - work_area.y).abs();

        let mut best = DockEdge::None;
        let mut best_dist = thresh + 1;

        if dist_left <= thresh && dist_left < best_dist {
            best = DockEdge::Left;
            best_dist = dist_left;
        }
        if dist_right <= thresh && dist_right < best_dist {
            best = DockEdge::Right;
            best_dist = dist_right;
        }
        if dist_top <= thresh && dist_top < best_dist {
            best = DockEdge::Top;
        }
        best
    }

    /// Updates detected edge from the current docked bar bounds and work area.
    pub fn update_dock_from_bounds(
        &mut self,
        bar: WindowBounds,
        work_area: WindowBounds,
        now: Instant,
    ) -> DockEdge {
        let detected = Self::detect_dock_edge(bar, work_area, self.config.snap_threshold_px);
        self.set_edge(detected, now);
        detected
    }

    pub fn set_edge(&mut self, edge: DockEdge, now: Instant) {
        if self.edge != edge {
            self.edge = edge;
            if edge == DockEdge::None {
                self.hover_since = None;
                self.leave_since = None;
                self.transition_to(AutoHideState::Visible, 0.0, now);
            } else if self.enabled && !self.pinned && !self.pointer_inside {
                self.leave_since = Some(now);
            }
        }
    }

    pub fn on_pointer_enter(&mut self, now: Instant) {
        self.pointer_inside = true;
        self.leave_since = None;
        if self.edge == DockEdge::None || !self.enabled || self.pinned {
            self.transition_to(AutoHideState::Visible, 0.0, now);
            return;
        }
        match self.state {
            AutoHideState::Visible => {}
            AutoHideState::Hidden | AutoHideState::Peeking => {
                if self.config.hover_dwell.is_zero() {
                    self.transition_to(AutoHideState::Visible, 0.0, now);
                } else {
                    self.hover_since = Some(now);
                    self.transition_to(AutoHideState::Peeking, 0.65, now);
                }
            }
        }
    }

    pub fn on_pointer_leave(&mut self, now: Instant) {
        self.pointer_inside = false;
        self.hover_since = None;
        if self.edge != DockEdge::None && self.enabled && !self.pinned {
            if self.config.leave_cooldown.is_zero() {
                self.transition_to(AutoHideState::Hidden, 1.0, now);
            } else {
                self.leave_since = Some(now);
            }
        }
    }

    pub fn tick(&mut self, now: Instant) -> AutoHideState {
        if !self.enabled || self.pinned || self.edge == DockEdge::None {
            self.hover_since = None;
            self.leave_since = None;
            if self.state != AutoHideState::Visible {
                self.transition_to(AutoHideState::Visible, 0.0, now);
            }
        } else if self.pointer_inside {
            if self.state == AutoHideState::Peeking
                && let Some(since) = self.hover_since
                && now.saturating_duration_since(since) >= self.config.hover_dwell
            {
                self.hover_since = None;
                self.transition_to(AutoHideState::Visible, 0.0, now);
            }
        } else if self.state != AutoHideState::Hidden
            && let Some(since) = self.leave_since
            && now.saturating_duration_since(since) >= self.config.leave_cooldown
        {
            self.leave_since = None;
            self.transition_to(AutoHideState::Hidden, 1.0, now);
        }

        if let Some(start) = self.anim_start {
            if self.config.reduce_motion || self.config.slide_duration.is_zero() {
                self.progress = self.anim_to;
                self.anim_start = None;
            } else {
                let elapsed = now.saturating_duration_since(start).as_secs_f32();
                let total = self.config.slide_duration.as_secs_f32().max(0.001);
                let t = (elapsed / total).clamp(0.0, 1.0);
                // Ease-out cubic for Apple Liquid Glass spring-like motion
                let eased = 1.0 - (1.0 - t).powi(3);
                self.progress = self.anim_from + (self.anim_to - self.anim_from) * eased;
                if t >= 1.0 {
                    self.progress = self.anim_to;
                    self.anim_start = None;
                }
            }
        }

        self.state
    }

    /// Computes the interpolated on-screen bounds from `docked_bounds` (fully visible)
    /// toward the edge-hidden position (leaving `visible_lip_px` exposed).
    pub fn compute_bounds(
        &mut self,
        docked_bounds: WindowBounds,
        work_area: WindowBounds,
        now: Instant,
    ) -> WindowBounds {
        self.tick(now);
        if self.edge == DockEdge::None || self.progress <= 0.0 {
            return docked_bounds;
        }

        let lip = self.config.visible_lip_px as i32;
        let hidden_bounds = match self.edge {
            DockEdge::Left => {
                let hidden_x = work_area.x - (docked_bounds.width as i32) + lip;
                WindowBounds {
                    x: hidden_x,
                    ..docked_bounds
                }
            }
            DockEdge::Right => {
                let hidden_x = work_area.right() - lip;
                WindowBounds {
                    x: hidden_x,
                    ..docked_bounds
                }
            }
            DockEdge::Top => {
                let hidden_y = work_area.y - (docked_bounds.height as i32) + lip;
                WindowBounds {
                    y: hidden_y,
                    ..docked_bounds
                }
            }
            DockEdge::None => docked_bounds,
        };

        WindowBounds {
            x: lerp_i32(docked_bounds.x, hidden_bounds.x, self.progress),
            y: lerp_i32(docked_bounds.y, hidden_bounds.y, self.progress),
            width: docked_bounds.width,
            height: docked_bounds.height,
        }
    }

    fn transition_to(&mut self, next: AutoHideState, target_progress: f32, now: Instant) {
        self.state = next;
        let target = target_progress.clamp(0.0, 1.0);
        if self.config.reduce_motion || self.config.slide_duration.is_zero() {
            self.progress = target;
            self.anim_from = target;
            self.anim_to = target;
            self.anim_start = None;
        } else if (self.anim_to - target).abs() > f32::EPSILON || self.anim_start.is_none() {
            self.anim_from = self.progress;
            self.anim_to = target;
            if (self.progress - target).abs() > f32::EPSILON {
                self.anim_start = Some(now);
            } else {
                self.anim_start = None;
            }
        }
    }
}

fn lerp_i32(a: i32, b: i32, t: f32) -> i32 {
    (a as f32 + (b - a) as f32 * t).round() as i32
}
