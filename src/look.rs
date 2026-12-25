use rune::{Color, Icon, TrayIcon, hex};
use rune_kit_core::{Kit, PaletteFocus, PaletteSeed};

pub static CLOSE: Icon = Icon { name: "headroom-close", view: 16.0, body: r#"<path d="M4.5 4.5L11.5 11.5M11.5 4.5L4.5 11.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"# };
pub static SHOW: Icon = Icon {
    name: "headroom-show",
    view: 16.0,
    body: r#"<path d="M2 4.3A1.3 1.3 0 0 1 3.3 3H6L7.5 4.7H12.7A1.3 1.3 0 0 1 14 6V11.7A1.3 1.3 0 0 1 12.7 13H3.3A1.3 1.3 0 0 1 2 11.7Z" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" fill="none"/>"#,
};

pub fn colour(code: &str) -> Color {
    hex(code).unwrap_or(Color::BLACK)
}

/// Warm greys with a clay accent.
pub fn kit(dark: bool) -> Kit {
    let (bg, fg, accent) = if dark { ("#1A1917", "#ECE9E3", "#C8582C") } else { ("#FFFFFF", "#171614", "#B34E27") };
    Kit::from_palette_focus(PaletteSeed { bg: colour(bg), fg: colour(fg), accent: colour(accent) }, PaletteFocus::Accent)
}

pub fn low(dark: bool) -> Color {
    colour(if dark { "#F4857B" } else { "#B42318" })
}

pub fn good(dark: bool) -> Color {
    colour(if dark { "#5ACB8A" } else { "#1A7440" })
}

/// A disk with a little room at the top. macOS colours it to suit the menu bar.
pub fn menu_bar_icon() -> TrayIcon {
    const SIZE: usize = 36;
    let inside = |x: f32, y: f32, left: f32, top: f32, right: f32, bottom: f32, round: f32| {
        let (dx, dy) = ((left + round - x).max(x - right + round).max(0.0), (top + round - y).max(y - bottom + round).max(0.0));
        (round + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0)
    };
    let mut pixels = Vec::with_capacity(SIZE * SIZE * 4);
    for at in 0..SIZE * SIZE {
        let (x, y) = ((at % SIZE) as f32 + 0.5, (at / SIZE) as f32 + 0.5);
        let edge = inside(x, y, 6.0, 4.0, 30.0, 32.0, 6.0) - inside(x, y, 8.8, 6.8, 27.2, 29.2, 3.4);
        let fill = inside(x, y, 11.5, 15.0, 24.5, 26.5, 1.5);
        pixels.extend([0, 0, 0, (edge.max(fill).clamp(0.0, 1.0) * 255.0) as u8]);
    }
    TrayIcon::rgba(SIZE as u32, SIZE as u32, pixels).point_size(18.0, 18.0).template(true)
}
