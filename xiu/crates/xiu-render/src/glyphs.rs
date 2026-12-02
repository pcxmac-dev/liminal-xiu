//! Where the shell's glyphs come from. Every cell of the grid is drawn as one of glyphon's custom
//! glyphs: a box the size of the cell (two cells for a wide character) in which a
//! [`GlyphSource`] draws the grapheme, centred across and on the line's baseline. So each
//! character lands exactly on the grid whatever font it came from, CJK and Latin alike, and the
//! cursor's column is always where the character is drawn.
//!
//! Natively the glyphs come from the system's fonts (`fonts.rs`, cosmic-text through glyphon);
//! in a browser the browser draws them with its own fonts on a 2D canvas (`canvas.rs`).

use std::collections::HashMap;

use xiu_core::grid::CellSize;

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
    fn coverage_is_always_the_box_s_size() {
        assert_eq!(fit_coverage(vec![1, 2, 3], 2, 2), vec![1, 2, 3, 0]);
        assert_eq!(fit_coverage(vec![1; 9], 2, 2), vec![1; 4]);
        assert_eq!(solid(3, 2), vec![255; 6]);
    }
}
