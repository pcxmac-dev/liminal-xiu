//! The shell's grid on the surface, in physical pixels: the text's size at the monitor's scale,
//! how many columns and rows fit, where a cell is, and the surface's size within what the
//! graphics device can hold.

/// The text's size at scale 1 (a 96 DPI monitor), in pixels; it is multiplied by the monitor's
/// scale factor (2 at 192 DPI, a browser's devicePixelRatio).
pub const FONT_PX: f32 = 16.0;

/// The line height, as a multiple of the text's size.
pub const LINE_HEIGHT: f32 = 1.3;

/// The margin around the grid at scale 1, in pixels.
pub const MARGIN_PX: f32 = 6.0;

/// The text's size in physical pixels at `scale` (never under 6 pixels).
pub fn font_px(scale: f64) -> f32 {
    (FONT_PX * scale_of(scale)).max(6.0)
}

/// The margin in physical pixels at `scale`.
pub fn margin_px(scale: f64) -> u32 {
    (MARGIN_PX * scale_of(scale)).round() as u32
}

/// A scale factor as given, or 1 when it is not a positive finite number.
fn scale_of(scale: f64) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale as f32
    } else {
        1.0
    }
}

/// The size of one cell (one column of one row), in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellSize {
    pub width: u32,
    pub height: u32,
}

/// How many columns and rows fit on a surface of `size` with `margin` on each side: never fewer
/// than one of each.
pub fn grid_size(size: (u32, u32), cell: CellSize, margin: u32) -> (usize, usize) {
    let fit = |space: u32, cell: u32| {
        let room = space.saturating_sub(margin.saturating_mul(2));
        (room / cell.max(1)).max(1) as usize
    };
    (fit(size.0, cell.width), fit(size.1, cell.height))
}

/// The top-left pixel of the cell at `row` and `col`.
pub fn cell_origin(row: usize, col: usize, cell: CellSize, margin: u32) -> (u32, u32) {
    (
        margin + col as u32 * cell.width,
        margin + row as u32 * cell.height,
    )
}

/// The surface's size for a window of `size`, within the largest texture the device holds
/// (`max_side`, 2048 on some WebGL devices) and at least 1x1.
pub fn fit_surface(size: (u32, u32), max_side: u32) -> (u32, u32) {
    let max_side = max_side.max(1);
    (size.0.clamp(1, max_side), size.1.clamp(1, max_side))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_scaled_to_the_monitor() {
        assert_eq!(font_px(1.0), 16.0);
        assert_eq!(font_px(1.5), 24.0);
        assert_eq!(font_px(2.0), 32.0);
        assert_eq!(margin_px(2.0), 12);
        // a scale that is not a number is taken as 1, and the text is never under 6 pixels
        assert_eq!(font_px(f64::NAN), 16.0);
        assert_eq!(font_px(0.0), 16.0);
        assert_eq!(font_px(0.1), 6.0);
    }

    #[test]
    fn the_grid_fits_whole_cells_inside_the_margin() {
        let cell = CellSize {
            width: 9,
            height: 21,
        };
        // 960 - 12 = 948 → 105 columns; 540 - 12 = 528 → 25 rows
        assert_eq!(grid_size((960, 540), cell, 6), (105, 25));
        assert_eq!(cell_origin(0, 0, cell, 6), (6, 6));
        assert_eq!(cell_origin(2, 3, cell, 6), (6 + 27, 6 + 42));
    }

    #[test]
    fn a_tiny_or_empty_surface_still_has_one_cell() {
        let cell = CellSize {
            width: 9,
            height: 21,
        };
        assert_eq!(grid_size((0, 0), cell, 6), (1, 1));
        assert_eq!(
            grid_size(
                (5, 5),
                CellSize {
                    width: 0,
                    height: 0
                },
                0
            ),
            (5, 5)
        );
    }

    #[test]
    fn the_surface_stays_within_the_device_s_largest_texture() {
        assert_eq!(fit_surface((3840, 2160), 2048), (2048, 2048));
        assert_eq!(fit_surface((800, 600), 8192), (800, 600));
        assert_eq!(fit_surface((0, 0), 8192), (1, 1));
        assert_eq!(fit_surface((10, 10), 0), (1, 1));
    }
}
