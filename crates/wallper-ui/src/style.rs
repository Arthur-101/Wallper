use iced::widget::{button, container, slider, text_input, toggler};
use iced::{Background, Border, Color, Shadow, Theme, Vector, border, color};

pub const BG_MAIN: Color = color!(0x101319);
pub const BG_SIDEBAR: Color = color!(0x151921);
pub const BG_CARD: Color = color!(0x1b202a);
pub const BG_CARD_ALT: Color = color!(0x212734);
pub const BORDER_SUBTLE: Color = color!(0x2a3140);
pub const TEXT_PRIMARY: Color = color!(0xf1f5f9);
pub const TEXT_SECONDARY: Color = color!(0x94a3b8);
pub const TEXT_MUTED: Color = color!(0x64748b);
pub const ACCENT: Color = color!(0x3b82f6);
pub const ACCENT_HOVER: Color = color!(0x60a5fa);
pub const ACCENT_SOFT: Color = Color::from_rgba(0.231, 0.510, 0.965, 0.16);
pub const EMERALD: Color = color!(0x22c55e);
pub const AMBER: Color = color!(0xf59e0b);
pub const DANGER: Color = color!(0xef4444);

pub fn app_theme() -> Theme {
    Theme::Dark
}

pub fn sidebar_surface(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_SIDEBAR)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            width: 0.0,
            radius: 0.0.into(),
            color: BORDER_SUBTLE,
        },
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

pub fn card_surface(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_CARD)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            width: 1.0,
            radius: 10.0.into(),
            color: BORDER_SUBTLE,
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.25),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
        ..Default::default()
    }
}

pub fn active_card_surface(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_CARD)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            width: 1.5,
            radius: 10.0.into(),
            color: ACCENT,
        },
        shadow: Shadow {
            color: Color::from_rgba(0.231, 0.510, 0.965, 0.18),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 14.0,
        },
        ..Default::default()
    }
}

pub fn pill_badge(bg: Color, fg: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(fg),
        border: Border {
            width: 1.0,
            radius: 999.0.into(),
            color: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
        },
        ..Default::default()
    }
}

pub fn nav_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        let bg = if selected {
            ACCENT_SOFT
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => BG_CARD_ALT,
                _ => Color::TRANSPARENT,
            }
        };
        let fg = if selected {
            TEXT_PRIMARY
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
                width: if selected { 1.0 } else { 0.0 },
                radius: 8.0.into(),
                color: if selected {
                    Color::from_rgba(0.231, 0.510, 0.965, 0.45)
                } else {
                    Color::TRANSPARENT
                },
            },
            ..Default::default()
        }
    }
}

pub fn primary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => ACCENT_HOVER,
        button::Status::Pressed => ACCENT,
        button::Status::Disabled => Color::from_rgba(0.231, 0.510, 0.965, 0.35),
        button::Status::Active => ACCENT,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: Color::WHITE,
        border: border::rounded(8),
        ..Default::default()
    }
}

pub fn secondary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => BG_CARD_ALT,
        _ => BG_CARD,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: TEXT_PRIMARY,
        border: Border {
            width: 1.0,
            radius: 8.0.into(),
            color: BORDER_SUBTLE,
        },
        ..Default::default()
    }
}

pub fn option_pill(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        let bg = if selected {
            ACCENT
        } else {
            match status {
                button::Status::Hovered => BG_CARD_ALT,
                _ => BG_MAIN,
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if selected { Color::WHITE } else { TEXT_SECONDARY },
            border: Border {
                width: 1.0,
                radius: 7.0.into(),
                color: if selected { ACCENT } else { BORDER_SUBTLE },
            },
            ..Default::default()
        }
    }
}

pub fn danger_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgba(0.937, 0.267, 0.267, 0.25),
        _ => Color::from_rgba(0.937, 0.267, 0.267, 0.14),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: DANGER,
        border: Border {
            width: 1.0,
            radius: 8.0.into(),
            color: Color::from_rgba(0.937, 0.267, 0.267, 0.4),
        },
        ..Default::default()
    }
}

pub fn fluent_slider(_theme: &Theme, status: slider::Status) -> slider::Style {
    let handle_bg = match status {
        slider::Status::Hovered | slider::Status::Dragged => Color::WHITE,
        slider::Status::Active => Color::from_rgb(0.92, 0.96, 1.0),
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                Background::Color(ACCENT),
                Background::Color(Color::from_rgb(0.20, 0.24, 0.31)),
            ),
            width: 4.0,
            border: border::rounded(4),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 7.5 },
            background: Background::Color(handle_bg),
            border_width: 2.0,
            border_color: ACCENT,
        },
    }
}

pub fn fluent_toggler(_theme: &Theme, status: toggler::Status) -> toggler::Style {
    let (bg, fg) = match status {
        toggler::Status::Active { is_toggled } | toggler::Status::Hovered { is_toggled } => {
            if is_toggled {
                (ACCENT, Color::WHITE)
            } else {
                (BG_CARD_ALT, TEXT_SECONDARY)
            }
        }
        toggler::Status::Disabled { .. } => (BG_MAIN, TEXT_MUTED),
    };
    toggler::Style {
        background: Background::Color(bg),
        background_border_width: 1.0,
        background_border_color: BORDER_SUBTLE,
        foreground: Background::Color(fg),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: Some(TEXT_PRIMARY),
        border_radius: None,
        padding_ratio: 0.15,
    }
}

pub fn dark_input(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_col = match status {
        text_input::Status::Focused { .. } => ACCENT,
        text_input::Status::Hovered => TEXT_MUTED,
        _ => BORDER_SUBTLE,
    };
    text_input::Style {
        background: Background::Color(BG_MAIN),
        border: Border {
            width: 1.0,
            radius: 7.0.into(),
            color: border_col,
        },
        icon: TEXT_SECONDARY,
        placeholder: TEXT_MUTED,
        value: TEXT_PRIMARY,
        selection: ACCENT_SOFT,
    }
}
