#![allow(dead_code)]
use ratatui::style::Color;

/// 主题定义
#[derive(Debug, Clone)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub accent: Color,
    pub accent_dim: Color,
    pub highlight: Color,
    pub highlight_text: Color,
    pub border: Color,
    pub border_focus: Color,
    pub error: Color,
    pub warning: Color,
    pub success: Color,
    pub dim: Color,
    pub tag_bg: Color,
    pub tag_fg: Color,
}

impl Theme {
    pub fn dark() -> Self {
        Theme {
            bg: Color::Reset,
            fg: Color::Gray,
            accent: Color::Cyan,
            accent_dim: Color::DarkGray,
            highlight: Color::DarkGray,
            highlight_text: Color::White,
            border: Color::DarkGray,
            border_focus: Color::Cyan,
            error: Color::Red,
            warning: Color::Yellow,
            success: Color::Green,
            dim: Color::DarkGray,
            tag_bg: Color::DarkGray,
            tag_fg: Color::White,
        }
    }

    pub fn light() -> Self {
        Theme {
            bg: Color::White,
            fg: Color::Black,
            accent: Color::Blue,
            accent_dim: Color::Gray,
            highlight: Color::LightCyan,
            highlight_text: Color::Black,
            border: Color::Gray,
            border_focus: Color::Blue,
            error: Color::Red,
            warning: Color::Rgb(180, 120, 0),
            success: Color::Green,
            dim: Color::Gray,
            tag_bg: Color::LightCyan,
            tag_fg: Color::Black,
        }
    }
}
