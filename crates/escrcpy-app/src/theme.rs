use escrcpy_config::{AccessibilitySettings, ThemeMode};
use iced::border::Radius;
use iced::font::{Family, Stretch, Style as FontStyle, Weight};
use iced::widget::{button, container, pick_list, scrollable, text_input};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector};

pub const INTER_REGULAR_BYTES: &[u8] = include_bytes!("../../../resources/fonts/Inter-Regular.ttf");
pub const INTER_MEDIUM_BYTES: &[u8] = include_bytes!("../../../resources/fonts/Inter-Medium.ttf");
pub const INTER_SEMIBOLD_BYTES: &[u8] =
    include_bytes!("../../../resources/fonts/Inter-SemiBold.ttf");
pub const INTER_BOLD_BYTES: &[u8] = include_bytes!("../../../resources/fonts/Inter-Bold.ttf");

/// Embedded Inter font variants (HIG forbids Thin/Ultralight/Light weights).
pub const FONT_REGULAR: Font = Font {
    family: Family::Name("Inter"),
    weight: Weight::Normal,
    stretch: Stretch::Normal,
    style: FontStyle::Normal,
};

pub const FONT_MEDIUM: Font = Font {
    family: Family::Name("Inter"),
    weight: Weight::Medium,
    stretch: Stretch::Normal,
    style: FontStyle::Normal,
};

pub const FONT_SEMIBOLD: Font = Font {
    family: Family::Name("Inter"),
    weight: Weight::Semibold,
    stretch: Stretch::Normal,
    style: FontStyle::Normal,
};

pub const FONT_BOLD: Font = Font {
    family: Family::Name("Inter"),
    weight: Weight::Bold,
    stretch: Stretch::Normal,
    style: FontStyle::Normal,
};

pub const FONT_MONO: Font = Font::MONOSPACE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResolvedAppearance {
    pub is_dark: bool,
    pub reduce_motion: bool,
    pub reduce_transparency: bool,
    pub increase_contrast: bool,
}

impl ResolvedAppearance {
    pub fn resolve(mode: ThemeMode, system_dark: bool, a11y: &AccessibilitySettings) -> Self {
        let is_dark = match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => system_dark,
        };
        Self {
            is_dark,
            reduce_motion: a11y.reduce_motion,
            reduce_transparency: a11y.reduce_transparency,
            increase_contrast: a11y.increase_contrast,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ApplePalette {
    pub appearance: ResolvedAppearance,
    // Content layer (zero glass)
    pub grouped_ground: Color,
    pub card_surface: Color,
    pub secondary_surface: Color,
    pub fill_subtle: Color,
    pub fill_hover: Color,
    pub hairline: Color,
    pub label: Color,
    pub secondary_label: Color,
    pub tertiary_label: Color,
    // System semantic colors
    pub accent: Color,
    pub on_accent: Color,
    pub red: Color,
    pub on_red: Color,
    pub green: Color,
    pub orange: Color,
    pub yellow: Color,
    pub on_yellow: Color,
    pub indigo: Color,
    pub teal: Color,
    // Functional layer glass parameters
    pub regular_glass_tint: Color,
    pub clear_glass_tint: Color,
    pub clear_dimming_alpha: f32,
    pub rim_strength: f32,
    pub sheen_strength: f32,
    pub ambient_colors: [[f32; 4]; 3],
}

pub const fn hex(rgb: u32) -> Color {
    let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
    let b = (rgb & 0xFF) as f32 / 255.0;
    Color::from_rgb(r, g, b)
}

pub const fn rgba_u8(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a)
}

impl ApplePalette {
    pub fn from_appearance(app: ResolvedAppearance) -> Self {
        match (app.is_dark, app.increase_contrast) {
            // Light — Standard HIG
            (false, false) => Self {
                appearance: app,
                grouped_ground: hex(0xF2F2F7),
                card_surface: hex(0xFFFFFF),
                secondary_surface: hex(0xF7F7FA),
                fill_subtle: rgba_u8(120, 120, 128, 0.12),
                fill_hover: rgba_u8(120, 120, 128, 0.18),
                hairline: rgba_u8(60, 60, 67, 0.13),
                label: hex(0x000000),
                secondary_label: rgba_u8(48, 48, 54, 0.78),
                tertiary_label: rgba_u8(60, 60, 67, 0.62),
                accent: hex(0x0088FF),
                on_accent: hex(0xFFFFFF),
                red: hex(0xFF383C),
                on_red: hex(0xFFFFFF),
                green: hex(0x34C759),
                orange: hex(0xFF8D28),
                yellow: hex(0xFFCC00),
                on_yellow: hex(0x000000),
                indigo: hex(0x6155F5),
                teal: hex(0x00C3D0),
                regular_glass_tint: rgba_u8(252, 252, 254, 0.72),
                clear_glass_tint: rgba_u8(255, 255, 255, 0.18),
                clear_dimming_alpha: 0.35,
                rim_strength: 0.82,
                sheen_strength: 0.24,
                ambient_colors: [
                    [0.74, 0.86, 0.99, 1.0],
                    [0.86, 0.82, 0.98, 1.0],
                    [0.78, 0.94, 0.92, 1.0],
                ],
            },
            // Light — Increased Contrast HIG
            (false, true) => Self {
                appearance: app,
                grouped_ground: hex(0xEBEBF0),
                card_surface: hex(0xFFFFFF),
                secondary_surface: hex(0xE5E5EA),
                fill_subtle: rgba_u8(90, 90, 98, 0.18),
                fill_hover: rgba_u8(90, 90, 98, 0.26),
                hairline: rgba_u8(28, 28, 30, 0.36),
                label: hex(0x000000),
                secondary_label: hex(0x2C2C2E),
                tertiary_label: hex(0x48484A),
                accent: hex(0x1E6EF4),
                on_accent: hex(0xFFFFFF),
                red: hex(0xE9152D),
                on_red: hex(0xFFFFFF),
                green: hex(0x008932),
                orange: hex(0xC55300),
                yellow: hex(0xA16A00),
                on_yellow: hex(0xFFFFFF),
                indigo: hex(0x564ADE),
                teal: hex(0x008198),
                regular_glass_tint: rgba_u8(248, 248, 252, 0.88),
                clear_glass_tint: rgba_u8(255, 255, 255, 0.28),
                clear_dimming_alpha: 0.45,
                rim_strength: 0.92,
                sheen_strength: 0.18,
                ambient_colors: [
                    [0.78, 0.87, 0.98, 1.0],
                    [0.88, 0.85, 0.97, 1.0],
                    [0.82, 0.92, 0.94, 1.0],
                ],
            },
            // Dark — Standard HIG (base #111216, elevated #1C1D22 — never pure black)
            (true, false) => Self {
                appearance: app,
                grouped_ground: hex(0x111216),
                card_surface: hex(0x1C1D22),
                secondary_surface: hex(0x26272E),
                fill_subtle: rgba_u8(120, 120, 128, 0.20),
                fill_hover: rgba_u8(120, 120, 128, 0.30),
                hairline: rgba_u8(255, 255, 255, 0.11),
                label: hex(0xFFFFFF),
                secondary_label: rgba_u8(235, 235, 245, 0.76),
                tertiary_label: rgba_u8(235, 235, 245, 0.56),
                accent: hex(0x0091FF),
                on_accent: hex(0xFFFFFF),
                red: hex(0xFF4245),
                on_red: hex(0xFFFFFF),
                green: hex(0x30D158),
                orange: hex(0xFF9230),
                yellow: hex(0xFFD600),
                on_yellow: hex(0x000000),
                indigo: hex(0x6D7CFF),
                teal: hex(0x00D2E0),
                regular_glass_tint: rgba_u8(34, 35, 42, 0.72),
                clear_glass_tint: rgba_u8(24, 26, 32, 0.22),
                clear_dimming_alpha: 0.35,
                rim_strength: 0.30,
                sheen_strength: 0.12,
                ambient_colors: [
                    [0.10, 0.18, 0.34, 1.0],
                    [0.20, 0.14, 0.32, 1.0],
                    [0.08, 0.22, 0.26, 1.0],
                ],
            },
            // Dark — Increased Contrast HIG
            (true, true) => Self {
                appearance: app,
                grouped_ground: hex(0x111216),
                card_surface: hex(0x242426),
                secondary_surface: hex(0x363638),
                fill_subtle: rgba_u8(174, 174, 178, 0.24),
                fill_hover: rgba_u8(174, 174, 178, 0.36),
                hairline: rgba_u8(255, 255, 255, 0.34),
                label: hex(0xFFFFFF),
                secondary_label: hex(0xEBEBF5),
                tertiary_label: hex(0xAEAEB2),
                accent: hex(0x5CB8FF),
                on_accent: hex(0x000000),
                red: hex(0xFF6165),
                on_red: hex(0x000000),
                green: hex(0x4AD968),
                orange: hex(0xFFA056),
                yellow: hex(0xFEDF43),
                on_yellow: hex(0x000000),
                indigo: hex(0xA7AAFF),
                teal: hex(0x3BDDEC),
                regular_glass_tint: rgba_u8(36, 36, 40, 0.90),
                clear_glass_tint: rgba_u8(24, 24, 28, 0.34),
                clear_dimming_alpha: 0.45,
                rim_strength: 0.48,
                sheen_strength: 0.10,
                ambient_colors: [
                    [0.12, 0.20, 0.36, 1.0],
                    [0.22, 0.16, 0.34, 1.0],
                    [0.10, 0.24, 0.28, 1.0],
                ],
            },
        }
    }

    pub fn iced_theme(&self) -> Theme {
        let palette = iced::theme::Palette {
            background: self.grouped_ground,
            text: self.label,
            primary: self.accent,
            success: self.green,
            warning: self.orange,
            danger: self.red,
        };
        Theme::custom("Apple Liquid Glass".to_string(), palette)
    }

    pub fn glass_tint_rgba(&self, is_clear: bool) -> [f32; 4] {
        if self.appearance.reduce_transparency {
            let c = if is_clear {
                self.secondary_surface
            } else {
                self.card_surface
            };
            return [c.r, c.g, c.b, 1.0];
        }
        let c = if is_clear {
            self.clear_glass_tint
        } else {
            self.regular_glass_tint
        };
        [c.r, c.g, c.b, c.a]
    }
}

/// Computes relative luminance and WCAG 2.1 contrast ratio (`1.0..=21.0`).
pub fn wcag_contrast_ratio(fg: Color, bg: Color) -> f32 {
    // Composite fg over bg if fg has alpha < 1.0
    let a = fg.a.clamp(0.0, 1.0);
    let eff = Color::from_rgb(
        fg.r * a + bg.r * (1.0 - a),
        fg.g * a + bg.g * (1.0 - a),
        fg.b * a + bg.b * (1.0 - a),
    );
    let l1 = relative_luminance(eff);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn linearize(c: f32) -> f32 {
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(c: Color) -> f32 {
    0.2126 * linearize(c.r) + 0.7152 * linearize(c.g) + 0.0722 * linearize(c.b)
}

pub fn scale_color(c: Color, factor: f32) -> Color {
    Color::from_rgba(
        (c.r * factor).clamp(0.0, 1.0),
        (c.g * factor).clamp(0.0, 1.0),
        (c.b * factor).clamp(0.0, 1.0),
        c.a,
    )
}

/// Content-layer elevated card container (zero glass, opaque surface, subtle shadow + 0.5px hairline).
pub fn card_style(p: ApplePalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(p.label),
        background: Some(Background::Color(p.card_surface)),
        border: Border {
            color: p.hairline,
            width: 0.5,
            radius: Radius::from(14.0),
        },
        shadow: Shadow {
            color: if p.appearance.is_dark {
                Color::from_rgba(0.0, 0.0, 0.0, 0.35)
            } else {
                Color::from_rgba(0.0, 0.0, 0.0, 0.06)
            },
            offset: Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
        snap: true,
    }
}

/// Nested inset group inside a card or popover.
pub fn inset_group_style(p: ApplePalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(p.label),
        background: Some(Background::Color(p.secondary_surface)),
        border: Border {
            color: p.hairline,
            width: 0.5,
            radius: Radius::from(10.0),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Segmented control track.
pub fn segmented_track_style(p: ApplePalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(p.secondary_label),
        background: Some(Background::Color(p.fill_subtle)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(9.0),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Opaque surface for reduce-transparency fallback or modal backdrop.
pub fn modal_card_style(p: ApplePalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(p.label),
        background: Some(Background::Color(p.card_surface)),
        border: Border {
            color: p.hairline,
            width: 0.75,
            radius: Radius::from(18.0),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.32),
            offset: Vector::new(0.0, 14.0),
            blur_radius: 36.0,
        },
        snap: true,
    }
}

pub fn badge_style(bg: Color, fg: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(fg),
        background: Some(Background::Color(bg)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius::from(999.0),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn hairline_style(p: ApplePalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.hairline)),
        ..Default::default()
    }
}

/// Primary accented capsule button (max 1 per toolbar/group per Apple HIG).
pub fn btn_primary(p: ApplePalette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Active => p.accent,
            button::Status::Hovered => scale_color(p.accent, 1.07),
            button::Status::Pressed => scale_color(p.accent, 0.84),
            button::Status::Disabled => Color {
                a: 0.40,
                ..p.accent
            },
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: p.on_accent,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(999.0),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Neutral secondary chip/capsule button with explicit press state.
pub fn btn_secondary(p: ApplePalette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Active => p.fill_subtle,
            button::Status::Hovered => p.fill_hover,
            button::Status::Pressed => scale_color(p.fill_hover, 0.85),
            button::Status::Disabled => Color {
                a: 0.06,
                ..p.fill_subtle
            },
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if matches!(status, button::Status::Disabled) {
                p.tertiary_label
            } else {
                p.label
            },
            border: Border {
                color: p.hairline,
                width: 0.5,
                radius: Radius::from(999.0),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Destructive action button (system red, explicit press state).
pub fn btn_destructive(p: ApplePalette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Active => p.red,
            button::Status::Hovered => scale_color(p.red, 1.07),
            button::Status::Pressed => scale_color(p.red, 0.82),
            button::Status::Disabled => Color { a: 0.40, ..p.red },
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: p.on_red,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(999.0),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Sidebar navigation row: selected = full-width accent pill with white text; unselected = neutral hover/press.
pub fn btn_sidebar_row(
    p: ApplePalette,
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, text_color) = if selected {
            let b = match status {
                button::Status::Pressed => scale_color(p.accent, 0.86),
                button::Status::Hovered => scale_color(p.accent, 1.05),
                _ => p.accent,
            };
            (Some(Background::Color(b)), p.on_accent)
        } else {
            let b = match status {
                button::Status::Hovered => Some(Background::Color(p.fill_subtle)),
                button::Status::Pressed => Some(Background::Color(p.fill_hover)),
                _ => None,
            };
            (b, p.label)
        };
        button::Style {
            background: bg,
            text_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(10.0),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Segmented control thumb button (selected = opaque raised card surface; unselected = transparent).
pub fn btn_segment(
    p: ApplePalette,
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if selected {
            let bg = match status {
                button::Status::Pressed => scale_color(p.card_surface, 0.94),
                _ => p.card_surface,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: p.label,
                border: Border {
                    color: p.hairline,
                    width: 0.5,
                    radius: Radius::from(7.0),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.12),
                    offset: Vector::new(0.0, 1.0),
                    blur_radius: 4.0,
                },
                snap: true,
            }
        } else {
            let bg = match status {
                button::Status::Hovered => Some(Background::Color(p.fill_subtle)),
                button::Status::Pressed => Some(Background::Color(p.fill_hover)),
                _ => None,
            };
            button::Style {
                background: bg,
                text_color: p.secondary_label,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: Radius::from(7.0),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        }
    }
}

/// Clear Glass capsule action button for the Floating Control Bar.
pub fn btn_clear_glass_chip(
    p: ApplePalette,
    accented: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let base = if accented {
            p.accent
        } else {
            Color::from_rgba(1.0, 1.0, 1.0, 0.14)
        };
        let bg = match status {
            button::Status::Active => base,
            button::Status::Hovered => Color::from_rgba(
                base.r,
                base.g,
                base.b,
                (base.a + 0.14).min(1.0),
            ),
            button::Status::Pressed => scale_color(base, 0.80),
            button::Status::Disabled => Color::from_rgba(base.r, base.g, base.b, 0.06),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: Color::WHITE,
            border: Border {
                color: Color::from_rgba(1.0, 1.0, 1.0, 0.24),
                width: 0.5,
                radius: Radius::from(999.0),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn input_style(p: ApplePalette) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let border_color = match status {
            text_input::Status::Focused { .. } => p.accent,
            text_input::Status::Hovered => p.secondary_label,
            _ => p.hairline,
        };
        text_input::Style {
            background: Background::Color(p.secondary_surface),
            border: Border {
                color: border_color,
                width: if matches!(status, text_input::Status::Focused { .. }) {
                    1.25
                } else {
                    0.5
                },
                radius: Radius::from(8.0),
            },
            icon: p.secondary_label,
            placeholder: p.tertiary_label,
            value: p.label,
            selection: Color {
                a: 0.28,
                ..p.accent
            },
        }
    }
}

pub fn pick_list_style(
    p: ApplePalette,
) -> impl Fn(&Theme, pick_list::Status) -> pick_list::Style {
    move |_, status| pick_list::Style {
        text_color: p.label,
        placeholder_color: p.tertiary_label,
        handle_color: p.secondary_label,
        background: Background::Color(match status {
            pick_list::Status::Hovered | pick_list::Status::Opened { .. } => p.fill_hover,
            _ => p.secondary_surface,
        }),
        border: Border {
            color: p.hairline,
            width: 0.5,
            radius: Radius::from(8.0),
        },
    }
}

pub fn scrollable_style(
    p: ApplePalette,
) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
    move |theme, status| {
        let mut s = scrollable::default(theme, status);
        s.vertical_rail.scroller.background = Background::Color(p.fill_hover);
        s.vertical_rail.scroller.border.radius = Radius::from(999.0);
        s.horizontal_rail.scroller.background = Background::Color(p.fill_hover);
        s.horizontal_rail.scroller.border.radius = Radius::from(999.0);
        s
    }
}
