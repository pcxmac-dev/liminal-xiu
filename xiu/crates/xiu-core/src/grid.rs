//! The shell's grid on the surface, in physical pixels: the text's size at the monitor's scale,
//! its margins (the top one below the overlay's circle), how many columns and rows fit, where a
//! cell is, and the surface's size within what the graphics device can hold.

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

/// The space around the grid on each side, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Margins {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl Margins {
    /// The same margin on every side.
    pub fn even(margin: u32) -> Self {
        Margins {
            left: margin,
            top: margin,
            right: margin,
            bottom: margin,
        }
    }
}

/// The grid's margins at `scale` (0.22.4): [`margin_px`] on the left, right and bottom, and on
/// top the band the overlay's circle and its target sit in ([`crate::overlay::text_top_px`]: 35
/// at scale 1, 0.22.5), so no text is drawn under either.
pub fn margins(scale: f64) -> Margins {
    let margin = margin_px(scale);
    Margins {
        top: crate::overlay::text_top_px(scale).max(margin),
        ..Margins::even(margin)
    }
}

/// How many columns and rows fit on a surface of `size` inside `margins`: never fewer than one
/// of each.
pub fn grid_size(size: (u32, u32), cell: CellSize, margins: Margins) -> (usize, usize) {
    let fit = |space: u32, before: u32, after: u32, cell: u32| {
        let room = space.saturating_sub(before.saturating_add(after));
        (room / cell.max(1)).max(1) as usize
    };
    (
        fit(size.0, margins.left, margins.right, cell.width),
        fit(size.1, margins.top, margins.bottom, cell.height),
    )
}

/// The top-left pixel of the cell at `row` and `col`.
pub fn cell_origin(row: usize, col: usize, cell: CellSize, margins: Margins) -> (u32, u32) {
    (
        margins.left + col as u32 * cell.width,
        margins.top + row as u32 * cell.height,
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
        let six = Margins::even(6);
        assert_eq!(grid_size((960, 540), cell, six), (105, 25));
        assert_eq!(cell_origin(0, 0, cell, six), (6, 6));
        assert_eq!(cell_origin(2, 3, cell, six), (6 + 27, 6 + 42));
    }

    #[test]
    fn the_text_starts_below_the_overlay_s_circle() {
        let cell = CellSize {
            width: 9,
            height: 21,
        };
        let m = margins(1.0);
        assert_eq!(
            m,
            Margins {
                left: 6,
                top: 35,
                right: 6,
                bottom: 6
            }
        );
        // 540 - 35 - 6 = 499 → 23 rows; the columns as before
        assert_eq!(grid_size((960, 540), cell, m), (105, 23));
        assert_eq!(cell_origin(0, 0, cell, m), (6, 35));
        assert_eq!(
            margins(2.0),
            Margins {
                left: 12,
                top: 70,
                right: 12,
                bottom: 12
            }
        );
        // the first row is below the circle and its target square at every scale
        for s in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let c = crate::overlay::circle(s);
            assert!(f64::from(margins(s).top) > c.target().3, "{s}");
        }
    }

    #[test]
    fn a_tiny_or_empty_surface_still_has_one_cell() {
        let cell = CellSize {
            width: 9,
            height: 21,
        };
        assert_eq!(grid_size((0, 0), cell, Margins::even(6)), (1, 1));
        assert_eq!(grid_size((0, 0), cell, margins(1.0)), (1, 1));
        assert_eq!(
            grid_size(
                (5, 5),
                CellSize {
                    width: 0,
                    height: 0
                },
                Margins::even(0)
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
