//! The native glyphs: drawn from this computer's own fonts with cosmic-text (glyphon's text
//! engine) and swash. The grid's font is the first monospace family the system has from a short
//! list (Cascadia Mono or Consolas on Windows; DejaVu Sans Mono, Noto Sans Mono or Liberation
//! Mono on Linux); a character it lacks comes from cosmic-text's fallback for its script (on
//! Windows Microsoft YaHei UI for Chinese, Yu Gothic for Japanese; on Linux Noto Sans CJK), and
//! a character no font has is drawn as a hollow box.

use std::time::Instant;

use glyphon::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent};
use xiu_core::grid::{CellSize, LINE_HEIGHT, font_px};

use crate::glyphs::{GlyphSource, missing_box};

/// The monospace families the grid's font is picked from, in order, on this OS.
pub fn monospace_preferences() -> &'static [&'static str] {
    if cfg!(windows) {
        &["Cascadia Mono", "Consolas", "Lucida Console", "Courier New"]
    } else {
        &[
            "DejaVu Sans Mono",
            "Noto Sans Mono",
            "Liberation Mono",
            "Ubuntu Mono",
        ]
    }
}

/// The first of `preferences` among the `available` family names (compared without case).
pub fn pick_family<'a>(
    preferences: &[&'a str],
    available: impl IntoIterator<Item = String>,
) -> Option<&'a str> {
    let available: Vec<String> = available
        .into_iter()
        .map(|f| f.to_ascii_lowercase())
        .collect();
    preferences
        .iter()
        .copied()
        .find(|p| available.iter().any(|a| *a == p.to_ascii_lowercase()))
}

/// The system's fonts, and the grid's metrics at the current scale.
pub struct SystemGlyphs {
    fonts: FontSystem,
    swash: SwashCache,
    family: Option<String>,
    font_px: f32,
    cell: CellSize,
}

impl SystemGlyphs {
    /// Loads the system's fonts (once: it reads every font file's names) and measures the grid at
    /// `scale`.
    pub fn new(scale: f64) -> Self {
        let began = Instant::now();
        let fonts = FontSystem::new();
        let family = pick_family(
            monospace_preferences(),
            fonts
                .db()
                .faces()
                .flat_map(|f| f.families.iter().map(|(name, _)| name.clone())),
        )
        .map(str::to_string);
        log::info!(
            "{} system font faces loaded in {} ms; the grid's font: {}",
            fonts.db().len(),
            began.elapsed().as_millis(),
            family.as_deref().unwrap_or("the system's monospace")
        );
        let mut glyphs = SystemGlyphs {
            fonts,
            swash: SwashCache::new(),
            family,
            font_px: font_px(scale),
            cell: CellSize {
                width: 1,
                height: 1,
            },
        };
        glyphs.set_scale(scale);
        glyphs
    }

    /// `text` shaped on one line at the current size, in the grid's font (and, for what it
    /// lacks, cosmic-text's fallback).
    fn shaped(&mut self, text: &str) -> Buffer {
        let family = self.family.clone();
        let attrs = match &family {
            Some(name) => Attrs::new().family(Family::Name(name)),
            None => Attrs::new().family(Family::Monospace),
        };
        let metrics = Metrics::new(self.font_px, (self.font_px * LINE_HEIGHT).round());
        let mut buffer = Buffer::new(&mut self.fonts, metrics);
        buffer.set_size(None, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
    }
}

impl GlyphSource for SystemGlyphs {
    fn cell(&self) -> CellSize {
        self.cell
    }

    fn set_scale(&mut self, scale: f64) {
        self.font_px = font_px(scale);
        let height = (self.font_px * LINE_HEIGHT).round().max(1.0) as u32;
        // the cell is as wide as the grid font's "0" (every glyph of a monospace font is)
        let advance = self
            .shaped("0")
            .layout_runs()
            .flat_map(|run| run.glyphs.iter().map(|g| g.w))
            .sum::<f32>();
        let width = if advance > 0.0 {
            advance.round().max(1.0) as u32
        } else {
            (self.font_px * 0.6).round().max(1.0) as u32
        };
        self.cell = CellSize { width, height };
        log::info!(
            "text at {} px (scale {scale}): cells of {width}x{height}",
            self.font_px
        );
    }

    fn rasterize(&mut self, grapheme: &str, width: u16, height: u16) -> Vec<u8> {
        let (w, h) = (i32::from(width), i32::from(height));
        let mut out = vec![0u8; usize::from(width) * usize::from(height)];
        let buffer = self.shaped(grapheme);
        let mut drew = false;
        for run in buffer.layout_runs() {
            if run.glyphs.is_empty() || run.glyphs.iter().all(|g| g.glyph_id == 0) {
                continue;
            }
            // centred across its box: a glyph from a font wider or narrower than the grid's
            // (修 from a CJK font in two cells) stays inside its own cells
            let x0 = ((w as f32 - run.line_w) / 2.0).round().max(0.0);
            for glyph in run.glyphs {
                let physical = glyph.physical((x0, 0.0), 1.0);
                let Some(image) = self
                    .swash
                    .get_image(&mut self.fonts, physical.cache_key)
                    .clone()
                else {
                    continue;
                };
                let p = image.placement;
                let left = physical.x + p.left;
                let top = run.line_y.round() as i32 + physical.y - p.top;
                for y in 0..p.height as i32 {
                    for x in 0..p.width as i32 {
                        let (tx, ty) = (left + x, top + y);
                        if tx < 0 || ty < 0 || tx >= w || ty >= h {
                            continue;
                        }
                        let i = (y * p.width as i32 + x) as usize;
                        let coverage = match image.content {
                            SwashContent::Mask => image.data[i],
                            // a colour glyph (an emoji) is drawn by its shape in the line's colour
                            SwashContent::Color => image.data[i * 4 + 3],
                            SwashContent::SubpixelMask => {
                                let px = &image.data[i * 4..i * 4 + 3];
                                ((u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2])) / 3) as u8
                            }
                        };
                        let at = (ty * w + tx) as usize;
                        out[at] = out[at].max(coverage);
                        drew = true;
                    }
                }
            }
        }
        if !drew && !grapheme.trim().is_empty() {
            log::debug!("no font draws {grapheme:?}: a hollow box instead");
            let line = (self.font_px / 14.0).round().max(1.0) as u16;
            return missing_box(width, height, line);
        }
        out
    }

    fn describe(&self) -> String {
        format!(
            "the system's fonts ({} faces), {} for the grid at {} px",
            self.fonts.db().len(),
            self.family.as_deref().unwrap_or("its monospace"),
            self.font_px
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_font_is_the_first_preferred_family_present() {
        let available = || {
            ["Arial", "consolas", "Cascadia Mono", "Microsoft YaHei"]
                .map(String::from)
                .into_iter()
        };
        assert_eq!(
            pick_family(&["Cascadia Mono", "Consolas"], available()),
            Some("Cascadia Mono")
        );
        assert_eq!(
            pick_family(&["Missing", "Consolas"], available()),
            Some("Consolas")
        );
        assert_eq!(pick_family(&["Missing"], available()), None);
    }

    #[test]
    fn each_os_prefers_its_own_monospace_fonts() {
        let prefs = monospace_preferences();
        if cfg!(windows) {
            assert_eq!(prefs[..2], ["Cascadia Mono", "Consolas"]);
        } else {
            assert_eq!(prefs[0], "DejaVu Sans Mono");
        }
    }
}
