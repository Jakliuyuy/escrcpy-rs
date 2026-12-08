use escrcpy_scrcpy::KeymapNode;
use iced::alignment::Vertical;
use iced::mouse;
use iced::widget::{button, canvas, column, container, row, stack, text, text_input};
use iced::{Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Theme};

use crate::glass::{self, LiquidGlassSpec};
use crate::layout_math::vk_display_name;
use crate::state::{AppState, KeymapNodeKind, KeymapOverlayState, Message};
use crate::theme::{self, ApplePalette, FONT_BOLD, FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD};

pub fn view<'a>(
    state: &'a AppState,
    ov: &'a KeymapOverlayState,
    p: ApplePalette,
) -> Element<'a, Message> {
    let serial = ov.serial.clone();

    let hud_canvas = canvas(KeymapCanvasProgram {
        serial: serial.clone(),
        edit_mode: ov.edit_mode,
        nodes: ov.profile.nodes.clone(),
        selected: ov.selected_node,
        accent: p.accent,
        green: p.green,
        orange: p.orange,
    })
    .width(Length::Fill)
    .height(Length::Fill);

    if !ov.edit_mode {
        // Play Mode: subtle translucent badge + HUD markers (window is click-through!)
        let badge = container(
            container(
                row![
                    text("Play mode (click-through active)")
                        .font(FONT_SEMIBOLD)
                        .size(11)
                        .color(Color::WHITE),
                    text(format!("· {} nodes", ov.profile.nodes.len()))
                        .font(FONT_MONO)
                        .size(11)
                        .color(Color::from_rgba(1.0, 1.0, 1.0, 0.78)),
                ]
                .spacing(6),
            )
            .padding(Padding::from([5, 10]))
            .style(|_| container::Style {
                background: Some(iced::Background::Color(Color::from_rgba(
                    0.05, 0.06, 0.09, 0.52,
                ))),
                border: iced::Border {
                    color: Color::from_rgba(1.0, 1.0, 1.0, 0.25),
                    width: 0.5,
                    radius: iced::border::Radius::from(999.0),
                },
                ..Default::default()
            }),
        )
        .padding(Padding::from(8))
        .align_x(iced::alignment::Horizontal::Center);

        return stack![hud_canvas, badge]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    // Edit Mode: Clear Glass top control bar + bottom node editor bar
    let top_bar = glass::glass_panel(
        LiquidGlassSpec::clear_capsule(p, 16.0, state.anim_time_sec),
        Length::Fill,
        Length::Fixed(48.0),
        row![
            button(
                text(state.t("keymap.play_mode"))
                    .font(FONT_SEMIBOLD)
                    .size(11)
                    .color(Color::WHITE),
            )
            .padding(Padding::from([5, 10]))
            .style(theme::btn_clear_glass_chip(p, true))
            .on_press(Message::KeymapToggleEditMode(serial.clone())),
            button(text("+ Click").font(FONT_MEDIUM).size(11).color(Color::WHITE))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_clear_glass_chip(p, false))
                .on_press(Message::KeymapAddNode(serial.clone(), KeymapNodeKind::Tap)),
            button(text("+ WASD").font(FONT_MEDIUM).size(11).color(Color::WHITE))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_clear_glass_chip(p, false))
                .on_press(Message::KeymapAddNode(
                    serial.clone(),
                    KeymapNodeKind::JoystickWasd
                )),
            button(text("+ Swipe").font(FONT_MEDIUM).size(11).color(Color::WHITE))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_clear_glass_chip(p, false))
                .on_press(Message::KeymapAddNode(serial.clone(), KeymapNodeKind::Swipe)),
            button(text("+ Aim").font(FONT_MEDIUM).size(11).color(Color::WHITE))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_clear_glass_chip(p, false))
                .on_press(Message::KeymapAddNode(
                    serial.clone(),
                    KeymapNodeKind::CameraLook
                )),
            button(text("+ Macro").font(FONT_MEDIUM).size(11).color(Color::WHITE))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_clear_glass_chip(p, false))
                .on_press(Message::KeymapAddNode(serial.clone(), KeymapNodeKind::Macro)),
            iced::widget::space::horizontal(),
            button(text("×").font(FONT_BOLD).size(12).color(Color::WHITE))
                .padding(Padding::from([4, 8]))
                .style(theme::btn_clear_glass_chip(p, false))
                .on_press(Message::ToggleKeymapOverlay(serial.clone())),
        ]
        .spacing(5)
        .padding(Padding::from([8, 10]))
        .align_y(Vertical::Center),
    );

    let bottom_bar = glass::glass_panel(
        LiquidGlassSpec::clear_capsule(p, 16.0, state.anim_time_sec),
        Length::Fill,
        Length::Fixed(52.0),
        row![
            text_input("Profile JSON path...", &ov.profile_path_input)
                .on_input({
                    let s = serial.clone();
                    move |v| Message::KeymapProfilePathChanged(s.clone(), v)
                })
                .padding(Padding::from([4, 8]))
                .font(FONT_MONO)
                .size(11)
                .style(theme::input_style(p))
                .width(Length::FillPortion(2)),
            text_input("VK (e.g. 0x20 / W)", &ov.keybind_vk_input)
                .on_input({
                    let s = serial.clone();
                    move |v| Message::KeymapKeybindInputChanged(s.clone(), v)
                })
                .padding(Padding::from([4, 8]))
                .font(FONT_MONO)
                .size(11)
                .style(theme::input_style(p))
                .width(Length::FillPortion(1)),
            button(text("Apply").font(FONT_MEDIUM).size(11).color(Color::WHITE))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_clear_glass_chip(p, false))
                .on_press(Message::KeymapApplyNodeEdit(serial.clone())),
            button(text("Del").font(FONT_MEDIUM).size(11).color(Color::WHITE))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_clear_glass_chip(p, false))
                .on_press(Message::KeymapDeleteSelected(serial.clone())),
            button(text("Save").font(FONT_MEDIUM).size(11).color(Color::WHITE))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_clear_glass_chip(p, true))
                .on_press(Message::KeymapSaveProfile(serial.clone())),
            button(text("Load").font(FONT_MEDIUM).size(11).color(Color::WHITE))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_clear_glass_chip(p, false))
                .on_press(Message::KeymapLoadProfile(serial)),
        ]
        .spacing(5)
        .padding(Padding::from([8, 10]))
        .align_y(Vertical::Center),
    );

    let edit_chrome = column![
        container(top_bar).padding(Padding::from(6)),
        iced::widget::space::vertical(),
        container(bottom_bar).padding(Padding::from(6)),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    stack![hud_canvas, edit_chrome]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[derive(Debug, Default)]
struct HudDragState {
    dragging_idx: Option<usize>,
}

struct KeymapCanvasProgram {
    serial: String,
    edit_mode: bool,
    nodes: Vec<KeymapNode>,
    selected: Option<usize>,
    accent: Color,
    green: Color,
    orange: Color,
}

impl canvas::Program<Message> for KeymapCanvasProgram {
    type State = HudDragState;

    fn update(
        &self,
        drag: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if !self.edit_mode {
            return None;
        }
        let pos = cursor.position_in(bounds)?;
        let w = bounds.width.max(1.0);
        let h = bounds.height.max(1.0);

        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                for (idx, node) in self.nodes.iter().enumerate() {
                    let (nx, ny) = node_anchor(node);
                    let px = nx * w;
                    let py = ny * h;
                    let dist_sq = (pos.x - px).powi(2) + (pos.y - py).powi(2);
                    if dist_sq <= 28.0 * 28.0 {
                        drag.dragging_idx = Some(idx);
                        return Some(canvas::Action::publish(Message::KeymapSelectNode(
                            self.serial.clone(),
                            Some(idx),
                        )));
                    }
                }
                None
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let idx = drag.dragging_idx?;
                let nx = (pos.x / w).clamp(0.02, 0.98);
                let ny = (pos.y / h).clamp(0.02, 0.98);
                Some(canvas::Action::publish(Message::KeymapMoveNode(
                    self.serial.clone(),
                    idx,
                    nx,
                    ny,
                )))
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                drag.dragging_idx = None;
                None
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _drag: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let w = bounds.width.max(1.0);
        let h = bounds.height.max(1.0);

        if self.edit_mode {
            let tint_rect = canvas::Path::rectangle(Point::ORIGIN, bounds.size());
            frame.fill(&tint_rect, Color::from_rgba(0.03, 0.04, 0.06, 0.28));
        }

        for (idx, node) in self.nodes.iter().enumerate() {
            let is_sel = self.selected == Some(idx);
            match node {
                KeymapNode::Tap {
                    key_code, label, x, y, ..
                } => {
                    let c = Point::new(x * w, y * h);
                    let circle = canvas::Path::circle(c, 22.0);
                    frame.fill(
                        &circle,
                        Color::from_rgba(self.accent.r, self.accent.g, self.accent.b, 0.45),
                    );
                    frame.stroke(
                        &circle,
                        canvas::Stroke::default()
                            .with_color(if is_sel { Color::WHITE } else { self.accent })
                            .with_width(if is_sel { 2.5 } else { 1.5 }),
                    );
                    frame.fill_text(canvas::Text {
                        content: format!("{}\n{}", vk_display_name(*key_code), label),
                        position: Point::new(c.x - 14.0, c.y - 10.0),
                        color: Color::WHITE,
                        size: 10.0.into(),
                        ..Default::default()
                    });
                }
                KeymapNode::JoystickWasd {
                    cx,
                    cy,
                    radius,
                    up,
                    down,
                    left,
                    right,
                    ..
                } => {
                    let c = Point::new(cx * w, cy * h);
                    let r_px = (radius * w.min(h)).max(36.0);
                    let ring = canvas::Path::circle(c, r_px);
                    frame.fill(
                        &ring,
                        Color::from_rgba(self.green.r, self.green.g, self.green.b, 0.25),
                    );
                    frame.stroke(
                        &ring,
                        canvas::Stroke::default()
                            .with_color(if is_sel { Color::WHITE } else { self.green })
                            .with_width(if is_sel { 2.5 } else { 1.5 }),
                    );
                    frame.fill_text(canvas::Text {
                        content: format!(
                            "{}/{}/{}/{}",
                            vk_display_name(*up),
                            vk_display_name(*left),
                            vk_display_name(*down),
                            vk_display_name(*right),
                        ),
                        position: Point::new(c.x - 22.0, c.y - 6.0),
                        color: Color::WHITE,
                        size: 10.0.into(),
                        ..Default::default()
                    });
                }
                KeymapNode::Swipe {
                    key_code,
                    x1,
                    y1,
                    x2,
                    y2,
                    ..
                } => {
                    let p1 = Point::new(x1 * w, y1 * h);
                    let p2 = Point::new(x2 * w, y2 * h);
                    let line = canvas::Path::line(p1, p2);
                    frame.stroke(
                        &line,
                        canvas::Stroke::default().with_color(self.orange).with_width(2.5),
                    );
                    let c1 = canvas::Path::circle(p1, 16.0);
                    frame.fill(
                        &c1,
                        Color::from_rgba(self.orange.r, self.orange.g, self.orange.b, 0.5),
                    );
                    frame.fill_text(canvas::Text {
                        content: vk_display_name(*key_code),
                        position: Point::new(p1.x - 8.0, p1.y - 6.0),
                        color: Color::WHITE,
                        size: 10.0.into(),
                        ..Default::default()
                    });
                }
                KeymapNode::CameraLook {
                    toggle_key, cx, cy, ..
                } => {
                    let c = Point::new(cx * w, cy * h);
                    let ring = canvas::Path::circle(c, 20.0);
                    frame.fill(&ring, Color::from_rgba(0.5, 0.4, 0.95, 0.35));
                    frame.stroke(
                        &ring,
                        canvas::Stroke::default()
                            .with_color(if is_sel { Color::WHITE } else { Color::from_rgb(0.65, 0.55, 1.0) })
                            .with_width(1.75),
                    );
                    frame.fill_text(canvas::Text {
                        content: format!("Aim({})", vk_display_name(*toggle_key)),
                        position: Point::new(c.x - 18.0, c.y - 6.0),
                        color: Color::WHITE,
                        size: 10.0.into(),
                        ..Default::default()
                    });
                }
                KeymapNode::Macro { key_code, id, .. } => {
                    let c = Point::new(0.5 * w, 0.5 * h);
                    let rect = canvas::Path::rounded_rectangle(
                        Point::new(c.x - 28.0, c.y - 14.0),
                        Size::new(56.0, 28.0),
                        8.0.into(),
                    );
                    frame.fill(&rect, Color::from_rgba(0.9, 0.35, 0.55, 0.55));
                    frame.fill_text(canvas::Text {
                        content: format!("{} {}", vk_display_name(*key_code), id),
                        position: Point::new(c.x - 22.0, c.y - 6.0),
                        color: Color::WHITE,
                        size: 10.0.into(),
                        ..Default::default()
                    });
                }
            }
        }

        vec![frame.into_geometry()]
    }
}

fn node_anchor(node: &KeymapNode) -> (f32, f32) {
    match node {
        KeymapNode::Tap { x, y, .. } => (*x, *y),
        KeymapNode::JoystickWasd { cx, cy, .. } => (*cx, *cy),
        KeymapNode::Swipe { x1, y1, .. } => (*x1, *y1),
        KeymapNode::CameraLook { cx, cy, .. } => (*cx, *cy),
        KeymapNode::Macro { .. } => (0.5, 0.5),
    }
}
