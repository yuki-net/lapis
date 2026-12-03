use protocol_types::terminal::{TerminalCell, TerminalColor};

use super::TerminalColors;

pub(super) fn foreground(cell: &TerminalCell, colors: TerminalColors) -> gpui::Rgba {
    let (mut foreground, _) = cell_colors(cell, colors);
    if cell.dim {
        foreground = dim_color(foreground);
    }
    foreground
}

pub(super) fn background(cell: &TerminalCell, colors: TerminalColors) -> Option<gpui::Rgba> {
    cell_colors(cell, colors).1
}

/// 反転を含めた前景・背景を返す。背景 None は透明（パネルの背景を見せる）。
pub(super) fn cell_colors(
    cell: &TerminalCell,
    colors: TerminalColors,
) -> (gpui::Rgba, Option<gpui::Rgba>) {
    let mut foreground = match &cell.foreground {
        TerminalColor::Default => colors.foreground,
        explicit => color(explicit, colors.foreground),
    };
    let mut background = match &cell.background {
        TerminalColor::Default => None,
        explicit => Some(color(explicit, colors.foreground)),
    };
    if cell.inverse {
        let swapped = background.unwrap_or(colors.background);
        background = Some(foreground);
        foreground = swapped;
    }
    (foreground, background)
}

pub(super) fn dim_color(color: gpui::Rgba) -> gpui::Rgba {
    gpui::Rgba {
        r: color.r * 0.66,
        g: color.g * 0.66,
        b: color.b * 0.66,
        a: color.a,
    }
}

pub(super) fn color(color: &TerminalColor, default: gpui::Rgba) -> gpui::Rgba {
    match color {
        TerminalColor::Default => default,
        TerminalColor::Rgb { red, green, blue } => rgba(*red, *green, *blue),
        TerminalColor::Indexed(index) => {
            let (red, green, blue) = indexed_color(*index);
            rgba(red, green, blue)
        }
    }
}

pub(super) fn rgba(red: u8, green: u8, blue: u8) -> gpui::Rgba {
    gpui::rgba((u32::from(red) << 24) | (u32::from(green) << 16) | (u32::from(blue) << 8) | 0xff)
}

pub(super) fn indexed_color(index: u8) -> (u8, u8, u8) {
    const BASIC: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 49, 49),
        (13, 188, 121),
        (229, 229, 16),
        (36, 114, 200),
        (188, 63, 188),
        (17, 168, 205),
        (229, 229, 229),
        (102, 102, 102),
        (241, 76, 76),
        (35, 209, 139),
        (245, 245, 67),
        (59, 142, 234),
        (214, 112, 214),
        (41, 184, 219),
        (255, 255, 255),
    ];
    if let Some(color) = BASIC.get(index as usize) {
        return *color;
    }
    if (16..=231).contains(&index) {
        let value = index - 16;
        let component = |value: u8| if value == 0 { 0 } else { 55 + 40 * value };
        return (
            component(value / 36),
            component((value / 6) % 6),
            component(value % 6),
        );
    }
    let gray = 8 + 10 * (index.saturating_sub(232));
    (gray, gray, gray)
}
