//! Where the shell's glyphs come from. Every cell of the grid is drawn as one of glyphon's custom
//! glyphs: a box the size of the cell (two cells for a wide character) in which a
//! [`GlyphSource`] draws the grapheme, centred across and on the line's baseline. So each
//! character lands exactly on the grid whatever font it came from, CJK and Latin alike, and the
//! cursor's column is always where the character is drawn.
//!
//! Both sides draw the same way (0.22.7): a [`Layered`] source, the grid's font first, drawn by
//! cosmic-text and swash (`fonts.rs`) on the same baseline for every glyph, and a fallback for
//! what it lacks. Natively the font is the system's grid font, with cosmic-text's own fallback
//! for other scripts, and the fallback is Xiu's missing box ([`MissingBoxes`]). In a browser the
//! font is the same file, served by the login from the host's own fonts and read into the WASM;
//! the fallback is the browser's own fonts on a 2D canvas (`canvas.rs`), which also draws
//! everything when no font was served.

use std::collections::HashMap;

use xiu_core::grid::CellSize;

/// Version of terminal bitmaps in the shared glyph cache. Bump for changes to
/// font selection, rasterization, placement or procedural symbols.
pub const TERMINAL_RASTER_VERSION: u32 = 1;

/// What draws one grapheme into a cell's box.
pub trait GlyphSource {
    /// The size of one cell at the current scale, in physical pixels.
    fn cell(&self) -> CellSize;
    /// Sets the monitor's scale factor (the text's size follows it).
    fn set_scale(&mut self, scale: f64);
    /// Draws `grapheme` into a box of `width` x `height` pixels: one coverage byte per pixel,
    /// row by row (`width * height` bytes; what is not drawn is 0).
    fn rasterize(&mut self, grapheme: &str, width: u16, height: u16) -> Vec<u8>;
    /// The fonts it draws with, for the log.
    fn describe(&self) -> String;
}

/// A font that may lack a grapheme: the grid's font drawn by cosmic-text (`fonts.rs`).
pub trait FontSource {
    /// The size of one cell at the current scale, in physical pixels.
    fn cell(&self) -> CellSize;
    /// Sets the monitor's scale factor.
    fn set_scale(&mut self, scale: f64);
    /// The grid font's baseline from the top of a cell, in pixels: every glyph sits on it.
    fn baseline(&self) -> i32;
    /// `grapheme` drawn into a box of `width` x `height` pixels, or None when no font it holds
    /// has it (a blank grapheme is drawn: as nothing).
    fn draw(&mut self, grapheme: &str, width: u16, height: u16) -> Option<Vec<u8>>;
    fn describe(&self) -> String;
}

/// What draws the graphemes a [`FontSource`] lacks, on the font's baseline when there is one.
pub trait Fallback: GlyphSource {
    /// The baseline to draw on (the font's), or None for the fallback's own.
    fn set_baseline(&mut self, baseline: Option<i32>);
}

/// The grid's font where it has the grapheme, the fallback for the rest (and for everything when
/// there is no font: a browser the login served none to). The cell is the font's when there is
/// one, and the fallback draws on the font's baseline.
pub struct Layered<F, B> {
    font: Option<F>,
    fallback: B,
}

impl<F: FontSource, B: Fallback> Layered<F, B> {
    pub fn new(font: Option<F>, mut fallback: B) -> Self {
        fallback.set_baseline(font.as_ref().map(FontSource::baseline));
        Layered { font, fallback }
    }

    /// Whether the grid's font is there (or only the fallback).
    pub fn has_font(&self) -> bool {
        self.font.is_some()
    }

    /// The grid's font, when there is one.
    pub fn font(&self) -> Option<&F> {
        self.font.as_ref()
    }

    pub fn font_mut(&mut self) -> Option<&mut F> {
        self.font.as_mut()
    }
}

impl<F: FontSource, B: Fallback> GlyphSource for Layered<F, B> {
    fn cell(&self) -> CellSize {
        match &self.font {
            Some(font) => font.cell(),
            None => self.fallback.cell(),
        }
    }

    fn set_scale(&mut self, scale: f64) {
        if let Some(font) = &mut self.font {
            font.set_scale(scale);
        }
        self.fallback.set_scale(scale);
        self.fallback
            .set_baseline(self.font.as_ref().map(FontSource::baseline));
    }

    fn rasterize(&mut self, grapheme: &str, width: u16, height: u16) -> Vec<u8> {
        if let Some(font) = &mut self.font
            && let Some(coverage) = font.draw(grapheme, width, height)
        {
            return coverage;
        }
        self.fallback.rasterize(grapheme, width, height)
    }

    fn describe(&self) -> String {
        match &self.font {
            Some(font) => format!(
                "{}; for what it lacks, {}",
                font.describe(),
                self.fallback.describe()
            ),
            None => self.fallback.describe(),
        }
    }
}

/// The native fallback: Xiu's missing box for a grapheme no font has (a blank one is nothing).
#[derive(Debug)]
pub struct MissingBoxes {
    font_px: f32,
    cell: CellSize,
}

impl MissingBoxes {
    pub fn new(scale: f64) -> Self {
        let mut boxes = MissingBoxes {
            font_px: 0.0,
            cell: CellSize {
                width: 1,
                height: 1,
            },
        };
        boxes.set_scale(scale);
        boxes
    }
}

impl GlyphSource for MissingBoxes {
    fn cell(&self) -> CellSize {
        self.cell
    }

    fn set_scale(&mut self, scale: f64) {
        self.font_px = xiu_core::grid::font_px(scale);
        self.cell = CellSize {
            width: (self.font_px * 0.6).round().max(1.0) as u32,
            height: (self.font_px * xiu_core::grid::LINE_HEIGHT)
                .round()
                .max(1.0) as u32,
        };
    }

    fn rasterize(&mut self, grapheme: &str, width: u16, height: u16) -> Vec<u8> {
        if grapheme.trim().is_empty() {
            return vec![0; usize::from(width) * usize::from(height)];
        }
        if let Some(mask) = powerline(grapheme, width, height) {
            return mask;
        }
        log::debug!("no font draws {grapheme:?}: a hollow box instead");
        missing_box(width, height, missing_line(self.font_px))
    }

    fn describe(&self) -> String {
        "a hollow box".into()
    }
}

impl Fallback for MissingBoxes {
    fn set_baseline(&mut self, _baseline: Option<i32>) {}
}

/// The missing box's line at a text size of `font_px`: a 14th of it, at least one pixel.
pub fn missing_line(font_px: f32) -> u16 {
    (font_px / 14.0).round().max(1.0) as u16
}

/// Whether `coverage` is the browser's .notdef: the same pixels as `reference`, a code point no
/// font has (U+0378, unassigned) drawn the same way in a box of the same size. A reference with
/// nothing drawn says nothing (an empty .notdef cannot be told from a blank).
pub fn is_notdef(coverage: &[u8], reference: &[u8]) -> bool {
    reference.iter().any(|&c| c > 0) && coverage == reference
}

/// The code point drawn for the .notdef reference: unassigned in Unicode (and so in every font).
pub const NOTDEF_PROBE: &str = "\u{0378}";

/// The id of the solid box (the cursor, an underline): every pixel covered.
pub const SOLID: u16 = 0;

/// Each grapheme drawn so far by its custom-glyph id (glyphon's ids are 16 bits). Id 0 is the
/// solid box; when every id is taken a grapheme not seen before is drawn as U+FFFD.
#[derive(Debug)]
pub struct GlyphIds {
    texts: Vec<String>,
    ids: HashMap<String, u16>,
}

/// The replacement character, given its id first so it is there when the ids run out.
pub const REPLACEMENT: &str = "\u{FFFD}";

impl Default for GlyphIds {
    fn default() -> Self {
        let mut ids = GlyphIds {
            texts: vec![String::new()],
            ids: HashMap::new(),
        };
        ids.id(REPLACEMENT);
        ids
    }
}

impl GlyphIds {
    pub fn new() -> Self {
        Self::default()
    }

    /// The id of `grapheme`, given one the first time it is seen.
    pub fn id(&mut self, grapheme: &str) -> u16 {
        if let Some(&id) = self.ids.get(grapheme) {
            return id;
        }
        if self.texts.len() > usize::from(u16::MAX) {
            return self.ids[REPLACEMENT];
        }
        let id = self.texts.len() as u16;
        self.texts.push(grapheme.to_string());
        self.ids.insert(grapheme.to_string(), id);
        id
    }

    /// The grapheme an id was given for (the solid box's is empty).
    pub fn text(&self, id: u16) -> Option<&str> {
        self.texts.get(usize::from(id)).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.texts.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }
}

/// A box with every pixel covered.
pub fn solid(width: u16, height: u16) -> Vec<u8> {
    vec![255; usize::from(width) * usize::from(height)]
}

pub(crate) fn is_powerline(text: &str) -> bool {
    matches!(
        text,
        "\u{e0a0}" | "\u{e0a1}" | "\u{e0a2}" | "\u{e0b0}" | "\u{e0b1}" | "\u{e0b2}" | "\u{e0b3}"
    )
}

/// Branch, line number and lock pictograms, and separators spanning the physical cell.
/// Called only after the available fonts have missed the grapheme.
pub fn powerline(grapheme: &str, width: u16, height: u16) -> Option<Vec<u8>> {
    // Each byte describes one row of an original eight-pixel pictogram.
    let rows: Option<[u8; 8]> = match grapheme {
        "\u{e0a0}" => Some([0x60, 0x60, 0x26, 0x26, 0x2c, 0x38, 0x60, 0x60]),
        "\u{e0a1}" => Some([0, 0x88, 0x88, 0x8e, 0x8a, 0xea, 0, 0]),
        "\u{e0a2}" => Some([0x18, 0x24, 0x24, 0x7e, 0x7e, 0x66, 0x7e, 0]),
        _ => None,
    };
    if let Some(rows) = rows {
        let (w, h) = (usize::from(width), usize::from(height));
        let mut pixels = vec![0; w * h];
        for y in 0..h {
            for x in 0..w {
                if rows[y * 8 / h] & (0x80 >> (x * 8 / w)) != 0 {
                    pixels[y * w + x] = 255;
                }
            }
        }
        return Some(pixels);
    }
    let (left, outline) = match grapheme {
        "\u{e0b0}" => (false, false),
        "\u{e0b1}" => (false, true),
        "\u{e0b2}" => (true, false),
        "\u{e0b3}" => (true, true),
        _ => return None,
    };
    let (w, h) = (usize::from(width), usize::from(height));
    let mut pixels = vec![0; w * h];
    let half = h.saturating_sub(1) / 2;
    let stroke = w.div_ceil(half.max(1)).max(w.div_ceil(10));
    for y in 0..h {
        let edge = (w.saturating_sub(1) * y.min(h - 1 - y) + half / 2)
            .checked_div(half)
            .unwrap_or(w.saturating_sub(1));
        for x in 0..w {
            let u = if left { w - 1 - x } else { x };
            if u <= edge && (!outline || edge - u < stroke) {
                pixels[y * w + x] = 255;
            }
        }
    }
    Some(pixels)
}

/// What is drawn for a character no font has: a hollow box inset in the cell, its lines `line`
/// pixels thick, so a missing glyph is seen as missing rather than as a blank.
pub fn missing_box(width: u16, height: u16, line: u16) -> Vec<u8> {
    let (w, h) = (usize::from(width), usize::from(height));
    let mut out = vec![0; w * h];
    let line = usize::from(line.max(1));
    // inset by a sixth of the box across and a fifth down
    let (x0, y0) = (w / 6, h / 5);
    let (x1, y1) = (w.saturating_sub(w / 6), h.saturating_sub(h / 5));
    if x1 <= x0 + 2 * line || y1 <= y0 + 2 * line {
        return out;
    }
    for y in y0..y1 {
        for x in x0..x1 {
            let edge = x < x0 + line || x >= x1 - line || y < y0 + line || y >= y1 - line;
            if edge {
                out[y * w + x] = 255;
            }
        }
    }
    out
}

/// `data` made exactly `width * height` bytes (a source that gave too few or too many).
pub fn fit_coverage(mut data: Vec<u8>, width: u16, height: u16) -> Vec<u8> {
    data.resize(usize::from(width) * usize::from(height), 0);
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_grapheme_gets_one_id_and_the_solid_box_is_zero() {
        let mut ids = GlyphIds::new();
        assert_eq!(ids.text(SOLID), Some(""));
        let a = ids.id("a");
        let xiu = ids.id("修");
        assert_ne!(a, xiu);
        assert_ne!(a, SOLID);
        assert_eq!(ids.id("修"), xiu);
        assert_eq!(ids.text(xiu), Some("修"));
        assert_eq!(ids.text(60000), None);
    }

    #[test]
    fn when_the_ids_run_out_a_new_grapheme_is_the_replacement_character() {
        let mut ids = GlyphIds::new();
        for i in 0..70_000u32 {
            ids.id(&i.to_string());
        }
        assert_eq!(ids.len(), usize::from(u16::MAX) + 1);
        let late = ids.id("修");
        assert_eq!(ids.text(late), Some(REPLACEMENT));
        // the ones given before keep theirs
        let five = ids.id("5");
        assert_eq!(ids.text(five), Some("5"));
    }

    #[test]
    fn a_missing_glyph_is_a_hollow_box() {
        let b = missing_box(12, 20, 1);
        assert_eq!(b.len(), 240);
        let at = |x: usize, y: usize| b[y * 12 + x];
        // the box runs from (2, 4) to (9, 15): its corners drawn, its middle and outside empty
        assert_eq!(at(2, 4), 255);
        assert_eq!(at(9, 15), 255);
        assert_eq!(at(5, 10), 0);
        assert_eq!(at(0, 0), 0);
        assert_eq!(at(11, 19), 0);
        // too small for a box: nothing, never a panic
        assert!(missing_box(2, 2, 1).iter().all(|&c| c == 0));
        assert!(missing_box(0, 0, 1).is_empty());
    }

    #[test]
    fn powerline_fallback_spans_the_cell_and_defers_to_an_installed_glyph() {
        let icons = ["\u{e0a0}", "\u{e0a1}", "\u{e0a2}"].map(|s| powerline(s, 8, 8).unwrap());
        assert_eq!(
            icons.iter().collect::<std::collections::HashSet<_>>().len(),
            3
        );
        assert!(
            icons
                .iter()
                .all(|image| image.contains(&255) && image.contains(&0))
        );
        let mut source = Layered::new(
            Some(StubFont {
                has: &["\u{e0b0}"],
                scale: 1.0,
            }),
            MissingBoxes::new(1.0),
        );
        assert_eq!(source.rasterize("\u{e0b0}", 5, 5), vec![0xee; 25]);
        for (right, left, outline) in [
            ("\u{e0b0}", "\u{e0b2}", false),
            ("\u{e0b1}", "\u{e0b3}", true),
        ] {
            let a = powerline(right, 5, 5).unwrap();
            let b = source.rasterize(left, 5, 5);
            for y in 0..5 {
                for x in 0..5 {
                    assert_eq!(a[5 * y + x], b[5 * y + 4 - x]);
                }
            }
            assert_eq!((a[0], a[4], a[14], a[20]), (255, 0, 255, 255));
            assert_eq!(a[10], if outline { 0 } else { 255 });
            assert!(powerline(right, 0, 0).unwrap().is_empty());
        }
    }

    /// A font with the graphemes `has`, each drawn as its first byte everywhere; its baseline 20.
    struct StubFont {
        has: &'static [&'static str],
        scale: f64,
    }

    impl FontSource for StubFont {
        fn cell(&self) -> CellSize {
            CellSize {
                width: (10.0 * self.scale) as u32,
                height: 26,
            }
        }
        fn set_scale(&mut self, scale: f64) {
            self.scale = scale;
        }
        fn baseline(&self) -> i32 {
            (16.0 * self.scale) as i32
        }
        fn draw(&mut self, grapheme: &str, width: u16, height: u16) -> Option<Vec<u8>> {
            self.has
                .contains(&grapheme)
                .then(|| vec![grapheme.as_bytes()[0]; usize::from(width) * usize::from(height)])
        }
        fn describe(&self) -> String {
            "the stub font".into()
        }
    }

    /// The browser's canvas as the selection sees it: 7 everywhere, and the baseline it was given.
    #[derive(Default)]
    struct StubCanvas {
        baseline: Option<Option<i32>>,
        drew: Vec<String>,
    }

    impl GlyphSource for StubCanvas {
        fn cell(&self) -> CellSize {
            CellSize {
                width: 11,
                height: 25,
            }
        }
        fn set_scale(&mut self, _scale: f64) {}
        fn rasterize(&mut self, grapheme: &str, width: u16, height: u16) -> Vec<u8> {
            self.drew.push(grapheme.into());
            vec![7; usize::from(width) * usize::from(height)]
        }
        fn describe(&self) -> String {
            "the stub canvas".into()
        }
    }

    impl Fallback for StubCanvas {
        fn set_baseline(&mut self, baseline: Option<i32>) {
            self.baseline = Some(baseline);
        }
    }

    #[test]
    fn the_served_font_draws_what_it_has_and_the_canvas_the_rest_on_its_baseline() {
        let font = StubFont {
            has: &["a", "0", " "],
            scale: 1.25,
        };
        let mut glyphs = Layered::new(Some(font), StubCanvas::default());
        assert!(glyphs.has_font());
        // the font's cell, and its baseline handed to the canvas
        assert_eq!(
            glyphs.cell(),
            CellSize {
                width: 12,
                height: 26
            }
        );
        assert_eq!(glyphs.fallback.baseline, Some(Some(20)));
        assert_eq!(glyphs.rasterize("a", 2, 2), vec![b'a'; 4]);
        // 修, an emoji, an unassigned code point: not in the font, so the canvas's
        assert_eq!(glyphs.rasterize("修", 2, 2), vec![7; 4]);
        assert_eq!(glyphs.rasterize("🙂", 2, 2), vec![7; 4]);
        assert_eq!(glyphs.rasterize("\u{0378}", 2, 2), vec![7; 4]);
        assert_eq!(glyphs.fallback.drew, ["修", "🙂", "\u{0378}"]);
        // a new scale: the font's new baseline goes to the canvas too
        glyphs.set_scale(2.0);
        assert_eq!(
            glyphs.cell(),
            CellSize {
                width: 20,
                height: 26
            }
        );
        assert_eq!(glyphs.fallback.baseline, Some(Some(32)));
        assert!(
            glyphs
                .describe()
                .starts_with("the stub font; for what it lacks")
        );
    }

    #[test]
    fn without_a_served_font_the_canvas_draws_everything_on_its_own_baseline() {
        let mut glyphs: Layered<StubFont, StubCanvas> = Layered::new(None, StubCanvas::default());
        assert!(!glyphs.has_font());
        assert_eq!(
            glyphs.cell(),
            CellSize {
                width: 11,
                height: 25
            }
        );
        assert_eq!(glyphs.fallback.baseline, Some(None));
        assert_eq!(glyphs.rasterize("a", 1, 1), vec![7]);
        glyphs.set_scale(2.0);
        assert_eq!(glyphs.fallback.baseline, Some(None));
        assert_eq!(glyphs.describe(), "the stub canvas");
    }

    #[test]
    fn natively_what_no_font_has_is_the_missing_box_and_a_blank_is_nothing() {
        let font = StubFont {
            has: &["a"],
            scale: 1.0,
        };
        let mut glyphs = Layered::new(Some(font), MissingBoxes::new(1.25));
        assert_eq!(glyphs.rasterize("a", 12, 20), vec![b'a'; 240]);
        assert_eq!(glyphs.rasterize("\u{0378}", 12, 20), missing_box(12, 20, 1));
        assert_eq!(glyphs.rasterize(" ", 12, 20), vec![0; 240]);
        // its line: a 14th of the text's size
        assert_eq!(missing_line(20.0), 1);
        assert_eq!(missing_line(32.0), 2);
        assert_eq!(missing_line(5.0), 1);
    }

    #[test]
    fn the_browsers_notdef_is_told_by_its_pixels() {
        let notdef = missing_box(12, 20, 1);
        assert!(is_notdef(&notdef, &notdef));
        let mut other = notdef.clone();
        other[0] = 1;
        assert!(!is_notdef(&other, &notdef));
        // an empty reference tells nothing
        assert!(!is_notdef(&[0; 4], &[0; 4]));
        assert_eq!(NOTDEF_PROBE.chars().count(), 1);
    }

    #[test]
    fn coverage_is_always_the_box_s_size() {
        assert_eq!(fit_coverage(vec![1, 2, 3], 2, 2), vec![1, 2, 3, 0]);
        assert_eq!(fit_coverage(vec![1; 9], 2, 2), vec![1; 4]);
        assert_eq!(solid(3, 2), vec![255; 6]);
    }
}
