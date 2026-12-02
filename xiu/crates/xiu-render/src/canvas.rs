//! The browser's glyphs: each grapheme drawn by the browser itself, with its own fonts and its
//! own fallback for what a font lacks (修 included), on a 2D canvas held off the page, and its
//! coverage read back. No font file is shipped with the page. Everything here is Rust calling the
//! browser's canvas through web-sys: no JavaScript of Xiu's own.

use wasm_bindgen::JsCast;
use web_sys::{ContextAttributes2d, OffscreenCanvas, OffscreenCanvasRenderingContext2d};
use xiu_core::grid::{CellSize, LINE_HEIGHT, font_px};

use crate::glyphs::GlyphSource;

/// The fonts asked for, in order; the browser falls back by itself for what they lack.
pub const WEB_FONTS: &str =
    "ui-monospace, 'Cascadia Mono', Consolas, 'DejaVu Sans Mono', 'Noto Sans Mono', monospace";

/// The browser's canvas the glyphs are drawn on, and the grid's metrics.
pub struct CanvasGlyphs {
    canvas: OffscreenCanvas,
    context: OffscreenCanvasRenderingContext2d,
    font: String,
    cell: CellSize,
    baseline: f64,
}

impl CanvasGlyphs {
    /// A canvas off the page, its 2D context, and the grid measured at `scale`.
    pub fn new(scale: f64) -> Result<Self, String> {
        let canvas = OffscreenCanvas::new(64, 64).map_err(|e| format!("no canvas: {e:?}"))?;
        // read back at every glyph: a canvas kept in memory, never the GPU's (whose readback stalls
        // the page while WebGPU holds the GPU, and is slower)
        let options = ContextAttributes2d::new();
        options.set_will_read_frequently(true);
        let context = canvas
            .get_context_with_context_options("2d", &options)
            .map_err(|e| format!("no 2D context: {e:?}"))?
            .ok_or("no 2D context")?
            .dyn_into::<OffscreenCanvasRenderingContext2d>()
            .map_err(|_| "the 2D context is not one")?;
        let mut glyphs = CanvasGlyphs {
            canvas,
            context,
            font: String::new(),
            cell: CellSize {
                width: 1,
                height: 1,
            },
            baseline: 0.0,
        };
        glyphs.set_scale(scale);
        Ok(glyphs)
    }

    /// The context's state as each drawing needs it (a canvas resized loses it).
    fn prepare_context(&self) {
        self.context.set_font(&self.font);
        self.context.set_text_baseline("alphabetic");
        self.context.set_fill_style_str("#fff");
    }
}

impl GlyphSource for CanvasGlyphs {
    fn cell(&self) -> CellSize {
        self.cell
    }

    fn set_scale(&mut self, scale: f64) {
        let px = font_px(scale);
        self.font = format!("{px}px {WEB_FONTS}");
        self.prepare_context();
        let height = (px * LINE_HEIGHT).round().max(1.0);
        let (width, baseline) = match self.context.measure_text("0") {
            Ok(m) => {
                let (ascent, descent) =
                    (m.font_bounding_box_ascent(), m.font_bounding_box_descent());
                // the font's box centred in the line, as natively
                let baseline = ((f64::from(height) - (ascent + descent)) / 2.0 + ascent).round();
                (m.width().round().max(1.0), baseline)
            }
            Err(_) => (
                (f64::from(px) * 0.6).round(),
                (f64::from(height) * 0.78).round(),
            ),
        };
        self.cell = CellSize {
            width: width as u32,
            height: height as u32,
        };
        self.baseline = baseline;
        log::info!(
            "text at {px} px (scale {scale}): cells of {}x{}",
            self.cell.width,
            self.cell.height
        );
    }

    fn rasterize(&mut self, grapheme: &str, width: u16, height: u16) -> Vec<u8> {
        let (w, h) = (u32::from(width), u32::from(height));
        let size = usize::from(width) * usize::from(height);
        if w == 0 || h == 0 {
            return Vec::new();
        }
        if self.canvas.width() < w || self.canvas.height() < h {
            self.canvas.set_width(self.canvas.width().max(w));
            self.canvas.set_height(self.canvas.height().max(h));
        }
        self.prepare_context();
        self.context
            .clear_rect(0.0, 0.0, f64::from(w), f64::from(h));
        // centred across its box: 修 in two cells, a Latin letter in one
        let advance = self
            .context
            .measure_text(grapheme)
            .map(|m| m.width())
            .unwrap_or(0.0);
        let x = ((f64::from(w) - advance) / 2.0).round().max(0.0);
        if self.context.fill_text(grapheme, x, self.baseline).is_err() {
            return vec![0; size];
        }
        match self
            .context
            .get_image_data(0.0, 0.0, f64::from(w), f64::from(h))
        {
            // the coverage is the alpha of white drawn on a clear canvas
            Ok(image) => image
                .data()
                .0
                .as_chunks::<4>()
                .0
                .iter()
                .map(|px| px[3])
                .collect(),
            Err(_) => vec![0; size],
        }
    }

    fn describe(&self) -> String {
        format!("the browser's fonts ({})", self.font)
    }
}
