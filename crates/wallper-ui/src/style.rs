use iced::widget::{Space, button, container, scrollable, slider, text_input, toggler};
use iced::{Background, Border, Color, Element, Fill, Shadow, Theme, Vector, border, color};

// ── Quiet Obsidian Studio Palette ──────────────────────────────────────────
// Neutral warm-charcoal surfaces with crisp alabaster primary actions and a
// single restrained emerald strictly for active/live semantic state.
pub const BG_MAIN: Color = color!(0x0d0d0f);
pub const BG_SIDEBAR: Color = color!(0x121215);
pub const BG_SURFACE: Color = color!(0x17171b);
pub const BG_SURFACE_HOVER: Color = color!(0x1c1c21);
pub const BG_INSET: Color = color!(0x1e1e24);
pub const BG_CONTROL: Color = color!(0x24242b);
pub const BORDER_HAIRLINE: Color = color!(0x24242b);
pub const BORDER_STRONG: Color = color!(0x35353f);

pub const TEXT_PRIMARY: Color = color!(0xf4f4f6);
pub const TEXT_SECONDARY: Color = color!(0xa1a1ab);
pub const TEXT_MUTED: Color = color!(0x6c6c77);

// Primary accent: crisp alabaster / warm white for CTAs and active selection.
pub const ACCENT: Color = color!(0xf4f4f6);
pub const ACCENT_INK: Color = color!(0x0d0d0f);
pub const ACCENT_SOFT: Color = Color::from_rgba(0.957, 0.957, 0.965, 0.10);

// Semantic status tones (used sparingly for dots, badges, and stop actions).
pub const LIVE: Color = color!(0x3ec48f);
pub const LIVE_SOFT: Color = Color::from_rgba(0.243, 0.769, 0.561, 0.13);
pub const AMBER: Color = color!(0xe5a94c);
pub const AMBER_SOFT: Color = Color::from_rgba(0.898, 0.663, 0.298, 0.13);
pub const DANGER: Color = color!(0xe86b6b);
pub const DANGER_SOFT: Color = Color::from_rgba(0.910, 0.420, 0.420, 0.12);
pub const DANGER_HOVER: Color = Color::from_rgba(0.910, 0.420, 0.420, 0.20);

pub fn app_theme() -> Theme {
    Theme::Dark
}

/// 1 px horizontal divider using the hairline token.
pub fn h_divider<'a, M: 'a>() -> Element<'a, M> {
    container(Space::new().height(1))
        .width(Fill)
        .style(|_: &Theme| container::Style {
            background: Some(Background::Color(BORDER_HAIRLINE)),
            ..Default::default()
        })
        .into()
}

/// 1 px vertical divider using the hairline token.
pub fn v_divider<'a, M: 'a>(height: f32) -> Element<'a, M> {
    container(Space::new().width(1).height(height))
        .style(|_: &Theme| container::Style {
            background: Some(Background::Color(BORDER_HAIRLINE)),
            ..Default::default()
        })
        .into()
}

pub fn sidebar_surface(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_SIDEBAR)),
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn main_surface(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_MAIN)),
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

/// Flat tonal sheet for grouped inspector rows and settings sections.
pub fn sheet_surface(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_SURFACE)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            width: 1.0,
            radius: 14.0.into(),
            color: BORDER_HAIRLINE,
        },
        ..Default::default()
    }
}

/// Subtle inset container for badges, search wells, and icon chips.
pub fn inset_surface(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_INSET)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            width: 1.0,
            radius: 10.0.into(),
            color: BORDER_HAIRLINE,
        },
        ..Default::default()
    }
}

/// Wallpaper gallery card — tonal elevation with crisp 1px rim, no heavy glow.
pub fn gallery_card(selected: bool, active: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(if selected {
            BG_SURFACE_HOVER
        } else {
            BG_SURFACE
        })),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            width: if active || selected { 1.0 } else { 1.0 },
            radius: 14.0.into(),
            color: if active {
                Color::from_rgba(0.243, 0.769, 0.561, 0.55)
            } else if selected {
                BORDER_STRONG
            } else {
                BORDER_HAIRLINE
            },
        },
        shadow: if active {
            Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
                offset: Vector::new(0.0, 8.0),
                blur_radius: 22.0,
            }
        } else {
            Shadow::default()
        },
        ..Default::default()
    }
}

/// Featured hero banner at the top of Library / Presets / Effects.
pub fn hero_surface(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_SURFACE)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            width: 1.0,
            radius: 16.0.into(),
            color: BORDER_HAIRLINE,
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.32),
            offset: Vector::new(0.0, 10.0),
            blur_radius: 28.0,
        },
        ..Default::default()
    }
}

pub fn dot_badge(dot_color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(dot_color)),
        border: Border {
            width: 0.0,
            radius: 999.0.into(),
            color: Color::TRANSPARENT,
        },
        ..Default::default()
    }
}

pub fn pill_badge(bg: Color, fg: Color, rim: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(fg),
        border: Border {
            width: 1.0,
            radius: 999.0.into(),
            color: rim,
        },
        ..Default::default()
    }
}

pub fn nav_indicator(active: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(if active {
            ACCENT
        } else {
            Color::TRANSPARENT
        })),
        border: border::rounded(999),
        ..Default::default()
    }
}

pub fn nav_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        let bg = if selected {
            ACCENT_SOFT
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    Color::from_rgba(1.0, 1.0, 1.0, 0.045)
                }
                _ => Color::TRANSPARENT,
            }
        };
        let fg = if selected {
            TEXT_PRIMARY
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => TEXT_PRIMARY,
                _ => TEXT_SECONDARY,
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: border::rounded(9),
            ..Default::default()
        }
    }
}

/// High-contrast alabaster primary button (dark ink on light surface).
pub fn primary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => color!(0xffffff),
        button::Status::Pressed => color!(0xdcdcde),
        button::Status::Disabled => Color::from_rgba(0.957, 0.957, 0.965, 0.30),
        button::Status::Active => ACCENT,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: ACCENT_INK,
        border: border::rounded(9),
        ..Default::default()
    }
}

/// Quiet bordered button for secondary actions.
pub fn secondary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, rim) = match status {
        button::Status::Hovered => (BG_CONTROL, BORDER_STRONG),
        button::Status::Pressed => (BG_INSET, BORDER_STRONG),
        button::Status::Disabled => (BG_INSET, BORDER_HAIRLINE),
        button::Status::Active => (BG_INSET, BORDER_HAIRLINE),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: match status {
            button::Status::Disabled => TEXT_MUTED,
            _ => TEXT_PRIMARY,
        },
        border: Border {
            width: 1.0,
            radius: 9.0.into(),
            color: rim,
        },
        ..Default::default()
    }
}

/// Borderless subtle action button for inline toolbars.
pub fn ghost_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, fg) = match status {
        button::Status::Hovered | button::Status::Pressed => (BG_CONTROL, TEXT_PRIMARY),
        button::Status::Disabled => (Color::TRANSPARENT, TEXT_MUTED),
        button::Status::Active => (Color::TRANSPARENT, TEXT_SECONDARY),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: border::rounded(8),
        ..Default::default()
    }
}

/// Compact pill for filters, presets, and select options.
pub fn option_pill(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        let bg = if selected {
            ACCENT
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => BG_CONTROL,
                _ => BG_INSET,
            }
        };
        let fg = if selected {
            ACCENT_INK
        } else {
            match status {
                button::Status::Hovered => TEXT_PRIMARY,
                _ => TEXT_SECONDARY,
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                width: 1.0,
                radius: 8.0.into(),
                color: if selected {
                    ACCENT
                } else if matches!(status, button::Status::Hovered) {
                    BORDER_STRONG
                } else {
                    BORDER_HAIRLINE
                },
            },
            ..Default::default()
        }
    }
}

/// Segmented control wrapper container.
pub fn segmented_track(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_MAIN)),
        border: Border {
            width: 1.0,
            radius: 10.0.into(),
            color: BORDER_HAIRLINE,
        },
        ..Default::default()
    }
}

/// Button inside a segmented control track.
pub fn segmented_item(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        let bg = if selected {
            BG_CONTROL
        } else {
            match status {
                button::Status::Hovered => Color::from_rgba(1.0, 1.0, 1.0, 0.04),
                _ => Color::TRANSPARENT,
            }
        };
        let fg = if selected {
            TEXT_PRIMARY
        } else {
            match status {
                button::Status::Hovered => TEXT_PRIMARY,
                _ => TEXT_MUTED,
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                width: if selected { 1.0 } else { 0.0 },
                radius: 7.0.into(),
                color: if selected {
                    BORDER_STRONG
                } else {
                    Color::TRANSPARENT
                },
            },
            ..Default::default()
        }
    }
}

pub fn danger_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => DANGER_HOVER,
        _ => DANGER_SOFT,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: DANGER,
        border: Border {
            width: 1.0,
            radius: 9.0.into(),
            color: Color::from_rgba(0.910, 0.420, 0.420, 0.30),
        },
        ..Default::default()
    }
}

pub fn studio_slider(_theme: &Theme, status: slider::Status) -> slider::Style {
    let (track_fill, handle_size_border) = match status {
        slider::Status::Hovered | slider::Status::Dragged => (color!(0xffffff), BORDER_STRONG),
        slider::Status::Active => (color!(0xe4e4e8), BG_MAIN),
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                Background::Color(track_fill),
                Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.11)),
            ),
            width: 3.5,
            border: border::rounded(999),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 7.0 },
            background: Background::Color(color!(0xffffff)),
            border_width: 2.0,
            border_color: handle_size_border,
        },
    }
}

pub fn studio_toggler(_theme: &Theme, status: toggler::Status) -> toggler::Style {
    let (bg, fg, rim) = match status {
        toggler::Status::Active { is_toggled } | toggler::Status::Hovered { is_toggled } => {
            if is_toggled {
                (LIVE, color!(0x091711), LIVE)
            } else {
                (BG_CONTROL, TEXT_SECONDARY, BORDER_STRONG)
            }
        }
        toggler::Status::Disabled { .. } => (BG_INSET, TEXT_MUTED, BORDER_HAIRLINE),
    };
    toggler::Style {
        background: Background::Color(bg),
        background_border_width: 1.0,
        background_border_color: rim,
        foreground: Background::Color(fg),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: Some(TEXT_SECONDARY),
        border_radius: None,
        padding_ratio: 0.16,
    }
}

pub fn studio_input(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_col = match status {
        text_input::Status::Focused { .. } => BORDER_STRONG,
        text_input::Status::Hovered => Color::from_rgba(1.0, 1.0, 1.0, 0.20),
        _ => BORDER_HAIRLINE,
    };
    text_input::Style {
        background: Background::Color(BG_INSET),
        border: Border {
            width: 1.0,
            radius: 9.0.into(),
            color: border_col,
        },
        icon: TEXT_MUTED,
        placeholder: TEXT_MUTED,
        value: TEXT_PRIMARY,
        selection: ACCENT_SOFT,
    }
}

pub fn transparent_button(_theme: &Theme, _status: button::Status) -> button::Style {
    button::Style {
        background: None,
        text_color: TEXT_PRIMARY,
        ..Default::default()
    }
}

pub fn studio_scrollable(_theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let scroller_color = match status {
        scrollable::Status::Dragged { .. } => BORDER_STRONG,
        scrollable::Status::Hovered { .. } => color!(0x3a3a44),
        scrollable::Status::Active { .. } => color!(0x26262e),
    };
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(scroller_color),
            border: border::rounded(999),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(BG_INSET),
            border: Border {
                width: 1.0,
                radius: 999.0.into(),
                color: BORDER_HAIRLINE,
            },
            shadow: Shadow::default(),
            icon: TEXT_SECONDARY,
        },
    }
}

pub fn color_swatch(hex: &str) -> impl Fn(&Theme) -> container::Style {
    let parsed = parse_hex_color(hex).unwrap_or(color!(0x4ea1ff));
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(parsed)),
        border: Border {
            width: 1.0,
            radius: 6.0.into(),
            color: Color::from_rgba(1.0, 1.0, 1.0, 0.18),
        },
        ..Default::default()
    }
}

fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color::from_rgb8(r, g, b))
}
