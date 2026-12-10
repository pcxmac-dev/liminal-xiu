//! The grid's glyphs drawn from a font file with cosmic-text and swash,
//! the same code on both sides (0.22.7).
//!
//! Natively the fonts are this computer's own: the grid's font is the first monospace family the
//! system has from one preference list per OS ([`monospace_preferences`]: Cascadia Mono or
//! Consolas on Windows; DejaVu Sans Mono, Noto Sans Mono or Liberation Mono on Linux); a
//! character it lacks comes from cosmic-text's fallback for its script (on Windows Microsoft
//! YaHei UI for Chinese, Yu Gothic for Japanese; on Linux Noto Sans CJK), and a character no font
//! has is drawn as a hollow box ([`system_glyphs`]).
//!
//! In a browser the font is the same file, served by the login from the host's own fonts (never
//! bundled: D21) and handed here as bytes ([`FontGlyphs::from_bytes`]); what it lacks the browser
//! draws (`canvas.rs`), on this font's baseline, with the same preference list as CSS families.
//!
//! Every glyph, whatever font it came from, sits on the grid font's baseline, measured once per
//! scale ([`FontSource::baseline`]): 修 from a CJK font, whose own line would put it lower, sits
//! where the browser puts it.

use std::collections::HashMap;

use cosmic_text::fontdb;
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent};
use xiu_core::grid::{CellSize, LINE_HEIGHT, font_px};

use crate::glyphs::FontSource;
#[cfg(not(target_arch = "wasm32"))]
use crate::glyphs::{Layered, MissingBoxes};

/// The OS whose fonts are asked for: the one Xiu runs on natively; in a browser, the one the
/// browser says it runs on (navigator.platform).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontOs {
    Windows,
    /// Linux, and any other OS (its list is Linux's, then the browser's generic monospace).
    Unix,
}

impl FontOs {
    /// The OS this build runs on.
    pub fn native() -> Self {
        if cfg!(windows) {
            FontOs::Windows
        } else {
            FontOs::Unix
        }
    }

    /// The OS a browser's navigator.platform names ("Win32", "Win64", "Linux x86_64",
    /// "MacIntel").
    pub fn from_platform(platform: &str) -> Self {
        if platform.trim().to_ascii_lowercase().starts_with("win") {
            FontOs::Windows
        } else {
            FontOs::Unix
        }
    }
}

/// The monospace families the grid's font is picked from, in order, on `os`: one list for both
/// sides (the login's xiu_font.py holds the same, to pick the file it serves).
pub fn monospace_preferences(os: FontOs) -> &'static [&'static str] {
    match os {
        FontOs::Windows => &["Cascadia Mono", "Consolas", "Lucida Console", "Courier New"],
        FontOs::Unix => &[
            "DejaVu Sans Mono",
            "Noto Sans Mono",
            "Liberation Mono",
            "Ubuntu Mono",
        ],
    }
}

/// The same list as a CSS font-family, for a browser's canvas: each family quoted, then the
/// generic monospace for a browser that has none of them.
pub fn css_families(os: FontOs) -> String {
    let mut families: Vec<String> = monospace_preferences(os)
        .iter()
        .map(|f| format!("'{f}'"))
        .collect();
    families.push("monospace".into());
    families.join(", ")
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

/// The family a served font file is used by: the first of either OS's list it holds (a font
/// collection holds several), or else its first face's own.
pub fn served_family(faces: &[String]) -> Option<String> {
    let all: Vec<&str> = [FontOs::Windows, FontOs::Unix]
        .iter()
        .flat_map(|os| monospace_preferences(*os).iter().copied())
        .collect();
    pick_family(&all, faces.iter().cloned())
        .map(str::to_string)
        .or_else(|| faces.first().cloned())
}

/// The grid's font drawn by cosmic-text and swash, and the grid's metrics at the current scale.
pub struct FontGlyphs {
    fonts: FontSystem,
    swash: SwashCache,
    family: Option<String>,
    grid: Option<fontdb::ID>,
    grid_face: ([u8; 32], u32),
    faces: HashMap<fontdb::ID, ([u8; 32], u32)>,
    #[cfg(not(target_arch = "wasm32"))]
    pending_hashes: HashMap<fontdb::ID, std::thread::JoinHandle<[u8; 32]>>,
    powerline_faces: Vec<fontdb::ID>,
    font_px: f32,
    cell: CellSize,
    baseline: i32,
    what: &'static str,
    /// Whether each font a glyph came from has a COLR table, read once per font.
    colr: HashMap<fontdb::ID, bool>,
}

impl FontGlyphs {
    /// Draws with `fonts` in `family` (or its generic monospace) at `scale`; `what` names the
    /// fonts for the log.
    pub fn new(fonts: FontSystem, family: Option<String>, scale: f64, what: &'static str) -> Self {
        let mut glyphs = FontGlyphs {
            fonts,
            swash: SwashCache::new(),
            family,
            grid: None,
            grid_face: (xiu_glyphs::face_hash(b"no grid face"), 0),
            faces: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pending_hashes: HashMap::new(),
            powerline_faces: Vec::new(),
            font_px: font_px(scale),
            cell: CellSize {
                width: 1,
                height: 1,
            },
            baseline: 0,
            what,
            colr: HashMap::new(),
        };
        glyphs.set_scale(scale);
        if let Some(id) = glyphs.grid {
            glyphs.grid_face = glyphs.face(id);
            glyphs.powerline_faces.push(id);
        }
        let mut mono: Vec<_> = glyphs
            .fonts
            .db()
            .faces()
            .filter(|f| {
                f.monospaced
                    && f.families.iter().any(|(name, _)| {
                        let name = name.to_ascii_lowercase();
                        !name.contains("propo")
                            && (name.contains("nerd font")
                                || name.contains("powerline")
                                || name.ends_with(" nf")
                                || name.ends_with(" pl")
                                || name.ends_with(" nfm"))
                    })
            })
            .map(|f| {
                (
                    f.style != fontdb::Style::Normal,
                    f.weight.0.abs_diff(400),
                    f.post_script_name.clone(),
                    f.id,
                )
            })
            .collect();
        mono.sort();
        for (_, _, _, id) in mono {
            if Some(id) != glyphs.grid {
                glyphs.powerline_faces.push(id);
            }
        }
        glyphs
    }

    /// The font file `bytes` (a font or a collection) alone, in the family [`served_family`]
    /// gives; None when it holds no face cosmic-text can read.
    pub fn from_bytes(bytes: Vec<u8>, scale: f64) -> Option<Self> {
        let mut db = fontdb::Database::new();
        db.load_font_data(bytes);
        if db.is_empty() {
            return None;
        }
        let faces: Vec<String> = db
            .faces()
            .flat_map(|f| f.families.iter().map(|(name, _)| name.clone()))
            .collect();
        let family = served_family(&faces);
        // the locale only steers cosmic-text's fallback, and a database of one file has none
        let fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
        Some(FontGlyphs::new(fonts, family, scale, "the served font"))
    }

    /// The grid's family, when one of the list was found.
    pub fn family(&self) -> Option<&str> {
        self.family.as_deref()
    }

    /// File of the face cosmic-text shaped for the grid's zero, for the log.
    pub fn grid_file(&self) -> Option<String> {
        let id = self.grid?;
        match &self.fonts.db().face(id)?.source {
            fontdb::Source::File(path) => Some(path.display().to_string()),
            fontdb::Source::SharedFile(path, _) => Some(path.display().to_string()),
            fontdb::Source::Binary(_) => Some("bytes in memory".into()),
        }
    }

    /// `text` shaped on one line at the current size, in the grid's font (and, for what it
    /// lacks, cosmic-text's fallback among the fonts it holds).
    fn shaped(&mut self, text: &str) -> Buffer {
        let attrs = match &self.family {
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

    /// Hash the banner's fallback faces while the native window requests its GPU.
    /// The worker reads the same immutable font bytes used by the rasterizer.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn prefetch_banner_faces(&mut self) {
        let banner = self.shaped(xiu_core::title::APP_TITLE);
        for glyph in banner.layout_runs().flat_map(|run| run.glyphs) {
            let id = glyph.font_id;
            if self.faces.contains_key(&id) || self.pending_hashes.contains_key(&id) {
                continue;
            }
            if let Some(font) = self.fonts.get_font(id, cosmic_text::Weight::NORMAL)
                && let Ok(worker) = std::thread::Builder::new()
                    .name("Xiu banner font hash".into())
                    .spawn(move || xiu_glyphs::face_hash(font.data()))
            {
                self.pending_hashes.insert(id, worker);
            }
        }
    }

    fn face(&mut self, id: fontdb::ID) -> ([u8; 32], u32) {
        *self.faces.entry(id).or_insert_with(|| {
            let index = self.fonts.db().face(id).expect("resolved face").index;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(worker) = self.pending_hashes.remove(&id)
                && let Ok(hash) = worker.join()
            {
                return (hash, index);
            }
            let font = self
                .fonts
                .get_font(id, cosmic_text::Weight::NORMAL)
                .expect("resolved face");
            (xiu_glyphs::face_hash(font.data()), index)
        })
    }

    fn powerline_glyph(&mut self, ch: char) -> Option<(fontdb::ID, u16)> {
        self.powerline_faces.iter().find_map(|&id| {
            let font = self.fonts.get_font(id, cosmic_text::Weight::NORMAL)?;
            let glyph = font.as_swash().charmap().map(ch);
            (glyph != 0).then_some((id, glyph))
        })
    }

    fn draw_powerline(&mut self, ch: char, width: u16, height: u16) -> Option<Vec<u8>> {
        let (face, glyph) = self.powerline_glyph(ch)?;
        let (key, _, _) = cosmic_text::CacheKey::new(
            face,
            glyph,
            self.font_px,
            (0., 0.),
            cosmic_text::Weight::NORMAL,
            cosmic_text::CacheKeyFlags::empty(),
        );
        let image = self.swash.get_image(&mut self.fonts, key).as_ref()?;
        let p = image.placement;
        let (sw, sh) = (p.width as usize, p.height as usize);
        let (w, h) = (usize::from(width), usize::from(height));
        let mut out = vec![0; w * h];
        let mut bounds = (sw, sh, 0, 0);
        for y in 0..sh {
            for x in 0..sw {
                if coverage(image, y * sw + x) > 0 {
                    bounds = (
                        bounds.0.min(x),
                        bounds.1.min(y),
                        bounds.2.max(x + 1),
                        bounds.3.max(y + 1),
                    );
                }
            }
        }
        let (left, top, right, bottom) = bounds;
        if right == 0 {
            return None;
        }
        if ch >= '\u{e0b0}' {
            // Fit the separator's ink to all four cell edges, including thin tips
            // when reducing a larger source. Ignore its bearings and line gap.
            let (iw, ih) = (right - left, bottom - top);
            for y in 0..h {
                for x in 0..w {
                    let mut peak = 0;
                    for sy in top + y * ih / h..top + ((y + 1) * ih).div_ceil(h) {
                        for sx in left + x * iw / w..left + ((x + 1) * iw).div_ceil(w) {
                            peak = peak.max(coverage(image, sy * sw + sx));
                        }
                    }
                    out[y * w + x] = peak;
                }
            }
        } else {
            let x0 = (w as i32 - sw as i32) / 2;
            let y0 = self.baseline - p.top;
            for y in top..bottom {
                for x in left..right {
                    let (tx, ty) = (x0 + x as i32, y0 + y as i32);
                    if (0..w as i32).contains(&tx) && (0..h as i32).contains(&ty) {
                        out[ty as usize * w + tx as usize] = coverage(image, y * sw + x);
                    }
                }
            }
        }
        Some(out)
    }
}

fn coverage(image: &cosmic_text::SwashImage, i: usize) -> u8 {
    match image.content {
        SwashContent::Mask => image.data[i],
        SwashContent::Color => image.data[i * 4 + 3],
        SwashContent::SubpixelMask => {
            let px = &image.data[i * 4..i * 4 + 3];
            ((u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2])) / 3) as u8
        }
    }
}

/// How a browser's fetch of the served grid font is bounded in time (`canvas.rs`), so a login
/// that never answers still leaves the page drawing with the browser's fonts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchTimeout {
    /// The browser's own AbortSignal.timeout.
    Signal,
    /// Where that is missing: an AbortController aborted by a timer of the window's.
    Controller,
    /// Neither (a browser older than AbortController): fetched unbounded.
    None,
}

/// The way a browser with (or without) AbortSignal.timeout and AbortController bounds the fetch.
pub fn fetch_timeout(has_signal_timeout: bool, has_abort_controller: bool) -> FetchTimeout {
    match (has_signal_timeout, has_abort_controller) {
        (true, _) => FetchTimeout::Signal,
        (false, true) => FetchTimeout::Controller,
        (false, false) => FetchTimeout::None,
    }
}

/// Whether shaping found every glyph of a grapheme: none of `ids` is a font's .notdef (glyph 0).
pub fn holds_every_glyph(ids: &[u16]) -> bool {
    !ids.contains(&0)
}

/// Whether the font `data` (a font file, or face `index` of a collection) has a table `tag`, read
/// from its table directory alone; false for what is not a font.
pub fn has_table(data: &[u8], index: u32, tag: [u8; 4]) -> bool {
    let u32_at = |at: usize| {
        data.get(at..at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let face = if data.get(0..4) == Some(b"ttcf".as_slice()) {
        let Some(count) = u32_at(8) else {
            return false;
        };
        if index >= count {
            return false;
        }
        match u32_at(12 + 4 * index as usize) {
            Some(at) => at as usize,
            None => return false,
        }
    } else {
        0
    };
    let Some(tables) = data
        .get(face + 4..face + 6)
        .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
    else {
        return false;
    };
    (0..tables).any(|i| {
        let at = face + 12 + 16 * i;
        data.get(at..at + 4) == Some(tag.as_slice())
    })
}

/// Whether `cluster` (the text a glyph stands for) shows nothing of its own: blanks and the
/// marks that only join or select (ZWJ, ZWNJ, variation selectors, a word joiner, tags).
pub fn invisible(cluster: &str) -> bool {
    cluster.chars().all(|c| {
        c.is_whitespace()
            || matches!(c,
                '\u{200B}'..='\u{200F}'
                | '\u{2060}'..='\u{2064}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{E0000}'..='\u{E007F}'
                | '\u{E0100}'..='\u{E01EF}')
    })
}

/// Whether a glyph that was found and rendered counts as missing (the grapheme handed on whole):
/// when it drew no ink although it stands for something visible and its font has a COLR table. A
/// colour font's glyph swash cannot paint (COLRv1: swash reads COLRv0 only) comes out empty, and
/// an emoji would vanish; a font's own blank glyph (U+2800 in Cascadia Mono) has no COLR table
/// behind it and stays blank.
pub fn inkless_counts_as_missing(inked: bool, colr: bool, cluster: &str) -> bool {
    !inked && colr && !invisible(cluster)
}

/// The grid's cell and baseline from the shaped "0": its advance across (every glyph of a
/// monospace font has it), the line's height down, and the run's baseline (cosmic-text centres
/// the font's box in the line); a font that gives no "0" falls back to proportions of the size.
pub fn grid_metrics(font_px: f32, zero: Option<(f32, f32)>) -> (CellSize, i32) {
    let height = (font_px * LINE_HEIGHT).round().max(1.0) as u32;
    let (width, baseline) = match zero {
        Some((advance, line_y)) if advance > 0.0 => {
            (advance.round().max(1.0) as u32, line_y.round() as i32)
        }
        _ => (
            (font_px * 0.6).round().max(1.0) as u32,
            (height as f32 * 0.77).round() as i32,
        ),
    };
    (CellSize { width, height }, baseline)
}

impl FontSource for FontGlyphs {
    fn grid_face(&self) -> ([u8; 32], u32) {
        self.grid_face
    }

    fn source(&mut self, grapheme: &str) -> Option<[u8; 32]> {
        let ids = if crate::glyphs::is_powerline(grapheme) {
            vec![self.powerline_glyph(grapheme.chars().next()?)?.0]
        } else {
            let buffer = self.shaped(grapheme);
            let mut ids = Vec::new();
            for glyph in buffer.layout_runs().flat_map(|run| run.glyphs) {
                if glyph.glyph_id == 0 {
                    return None;
                }
                if ids.last() != Some(&glyph.font_id) {
                    ids.push(glyph.font_id);
                }
            }
            ids
        };
        let mut signature = Vec::new();
        for id in ids {
            let (hash, index) = self.face(id);
            signature.extend_from_slice(&hash);
            signature.extend_from_slice(&index.to_le_bytes());
        }
        Some(xiu_glyphs::face_hash(&signature))
    }

    fn cell(&self) -> CellSize {
        self.cell
    }

    fn set_scale(&mut self, scale: f64) {
        self.font_px = font_px(scale);
        let shaped = self.shaped("0");
        self.grid = shaped
            .layout_runs()
            .next()
            .and_then(|r| r.glyphs.first())
            .map(|g| g.font_id);
        let zero = shaped
            .layout_runs()
            .next()
            .map(|run| (run.glyphs.iter().map(|g| g.w).sum::<f32>(), run.line_y));
        let (cell, baseline) = grid_metrics(self.font_px, zero);
        self.cell = cell;
        self.baseline = baseline;
        log::info!(
            "text at {} px (scale {scale}): cells of {}x{}, the baseline {} px down",
            self.font_px,
            cell.width,
            cell.height,
            baseline
        );
    }

    fn baseline(&self) -> i32 {
        self.baseline
    }

    fn draw(&mut self, grapheme: &str, width: u16, height: u16) -> Option<Vec<u8>> {
        if crate::glyphs::is_powerline(grapheme) {
            return self.draw_powerline(grapheme.chars().next()?, width, height);
        }
        let (w, h) = (i32::from(width), i32::from(height));
        let mut out = vec![0u8; usize::from(width) * usize::from(height)];
        let buffer = self.shaped(grapheme);
        // a grapheme any part of which no font here holds is handed on whole (the browser's
        // fallback on the web, Xiu's missing box natively), never drawn with a .notdef in it:
        // shaping turns a missing VS16 or ZWJ into a space and a keycap's digit is in the grid
        // font, so a sequence is rarely all .notdef
        let ids: Vec<u16> = buffer
            .layout_runs()
            .flat_map(|run| run.glyphs.iter().map(|g| g.glyph_id))
            .collect();
        if !holds_every_glyph(&ids) {
            return grapheme.trim().is_empty().then_some(out);
        }
        // every glyph is found: what they draw is the grapheme, a blank too (U+2800 is an empty
        // glyph in Cascadia Mono, and in DejaVu Sans, which cosmic-text falls back to for it where
        // the grid font is DejaVu Sans Mono), unless swash cannot render one of them or one from a
        // colour font comes out without ink ([`inkless_counts_as_missing`])
        let mut rendered = true;
        for run in buffer.layout_runs() {
            if run.glyphs.is_empty() {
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
                    rendered = false;
                    continue;
                };
                let p = image.placement;
                let colr = *self.colr.entry(glyph.font_id).or_insert_with(|| {
                    self.fonts
                        .db()
                        .with_face_data(glyph.font_id, |data, index| {
                            has_table(data, index, *b"COLR")
                        })
                        .unwrap_or(false)
                });
                let inked = p.width > 0
                    && p.height > 0
                    && match image.content {
                        SwashContent::Mask => image.data.iter().any(|&c| c > 0),
                        // a colour pixel shows by its alpha; a subpixel mask by any channel
                        SwashContent::Color => image.data.chunks(4).any(|px| px[3] > 0),
                        SwashContent::SubpixelMask => image
                            .data
                            .chunks(4)
                            .any(|px| px[..3].iter().any(|&c| c > 0)),
                    };
                let cluster = grapheme.get(glyph.start..glyph.end).unwrap_or(grapheme);
                if inkless_counts_as_missing(inked, colr, cluster) {
                    rendered = false;
                    continue;
                }
                let left = physical.x + p.left;
                // on the grid font's baseline, whatever font drew it (not the run's own line,
                // which a CJK or emoji font's taller box would move)
                let top = self.baseline + physical.y - p.top;
                for y in 0..p.height as i32 {
                    for x in 0..p.width as i32 {
                        let (tx, ty) = (left + x, top + y);
                        if tx < 0 || ty < 0 || tx >= w || ty >= h {
                            continue;
                        }
                        let i = (y * p.width as i32 + x) as usize;
                        let coverage = coverage(&image, i);
                        let at = (ty * w + tx) as usize;
                        out[at] = out[at].max(coverage);
                    }
                }
            }
        }
        (rendered || grapheme.trim().is_empty()).then_some(out)
    }

    fn describe(&self) -> String {
        format!(
            "{} ({} faces), {} for the grid at {} px",
            self.what,
            self.fonts.db().len(),
            self.family.as_deref().unwrap_or("its monospace"),
            self.font_px
        )
    }
}

/// The native glyphs: the system's fonts, and the hollow box for what none has.
#[cfg(not(target_arch = "wasm32"))]
pub type SystemGlyphs = Layered<FontGlyphs, MissingBoxes>;

/// Loads the system's fonts (once: it reads every font file's names), picks the grid's font from
/// this OS's list and measures the grid at `scale`.
#[cfg(not(target_arch = "wasm32"))]
pub fn system_glyphs(scale: f64) -> SystemGlyphs {
    let began = std::time::Instant::now();
    let fonts = FontSystem::new();
    let family = pick_family(
        monospace_preferences(FontOs::native()),
        fonts
            .db()
            .faces()
            .flat_map(|f| f.families.iter().map(|(name, _)| name.clone())),
    )
    .map(str::to_string);
    let faces = fonts.db().len();
    let glyphs = FontGlyphs::new(fonts, family, scale, "the system's fonts");
    log::info!(
        "{faces} system font faces loaded in {:.1} ms; the grid's font: {} ({})",
        began.elapsed().as_secs_f64() * 1000.0, // to the microsecond (0.22.9)
        glyphs.family().unwrap_or("the system's monospace"),
        glyphs.grid_file().as_deref().unwrap_or("no file")
    );
    Layered::new(Some(glyphs), MissingBoxes::new(scale))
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
        let windows = monospace_preferences(FontOs::Windows);
        assert_eq!(windows[..2], ["Cascadia Mono", "Consolas"]);
        assert_eq!(monospace_preferences(FontOs::Unix)[0], "DejaVu Sans Mono");
        let native = monospace_preferences(FontOs::native());
        if cfg!(windows) {
            assert_eq!(native, windows);
        } else {
            assert_eq!(native[0], "DejaVu Sans Mono");
        }
    }

    #[test]
    fn a_browser_names_its_os_and_gets_the_same_list() {
        for (platform, os) in [
            ("Win32", FontOs::Windows),
            ("Win64", FontOs::Windows),
            ("Windows", FontOs::Windows),
            ("Linux x86_64", FontOs::Unix),
            ("Linux aarch64", FontOs::Unix),
            ("MacIntel", FontOs::Unix),
            ("", FontOs::Unix),
        ] {
            assert_eq!(FontOs::from_platform(platform), os, "{platform}");
        }
        assert_eq!(
            css_families(FontOs::Windows),
            "'Cascadia Mono', 'Consolas', 'Lucida Console', 'Courier New', monospace"
        );
        let unix = css_families(FontOs::Unix);
        assert!(unix.starts_with("'DejaVu Sans Mono', 'Noto Sans Mono'"));
        assert!(unix.ends_with(", monospace"));
        // Xiu's own list on both sides: never the browser's ui-monospace
        assert!(!unix.contains("ui-monospace") && !css_families(FontOs::Windows).contains("ui-"));
    }

    #[test]
    fn a_served_file_is_used_by_the_family_of_the_list_it_holds() {
        let f = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(
            served_family(&f(&["Cascadia Mono"])).as_deref(),
            Some("Cascadia Mono")
        );
        // a collection: the family of the list, wherever it is
        assert_eq!(
            served_family(&f(&["MS Gothic", "dejavu sans mono"])).as_deref(),
            Some("DejaVu Sans Mono")
        );
        // none of the list: the file's first family (the login served it as the grid's font)
        assert_eq!(
            served_family(&f(&["Iosevka", "Other"])).as_deref(),
            Some("Iosevka")
        );
        assert_eq!(served_family(&[]), None);
    }

    #[test]
    fn the_grid_is_measured_from_the_zero_and_its_baseline() {
        // Cascadia Mono at 20 px: an advance of 11.72, cosmic-text's baseline 19.93
        assert_eq!(
            grid_metrics(20.0, Some((11.72, 19.93))),
            (
                CellSize {
                    width: 12,
                    height: 26
                },
                20
            )
        );
        // no "0": proportions of the size
        assert_eq!(
            grid_metrics(20.0, None),
            (
                CellSize {
                    width: 12,
                    height: 26
                },
                20
            )
        );
        assert_eq!(grid_metrics(20.0, Some((0.0, 19.0))).0.width, 12);
    }

    /// The system's grid font file, read as a browser gets it from the login: a font of its own,
    /// with nothing else beside it.
    fn served_grid_font() -> Option<(Vec<u8>, String)> {
        let system = system_glyphs(1.25);
        let font = system.font()?;
        let family = font.family()?.to_string();
        let path = font.grid_file()?;
        Some((std::fs::read(&path).ok()?, family))
    }

    #[test]
    fn a_served_font_draws_what_it_holds_and_hands_on_the_rest() {
        // the selection on the web, with this computer's own grid font (none is bundled): skipped
        // where the system has none of the list
        let Some((bytes, family)) = served_grid_font() else {
            eprintln!("no font of the list on this system: skipped");
            return;
        };
        let mut served = FontGlyphs::from_bytes(bytes, 1.25).expect("the system's font reads");
        assert_eq!(served.family(), Some(family.as_str()));
        let mut native = system_glyphs(1.25);
        // the same cell and baseline as the system's fonts give natively
        assert_eq!(served.cell(), crate::glyphs::GlyphSource::cell(&native));
        let (w, h) = (served.cell().width as u16, served.cell().height as u16);
        // a Latin letter: drawn, the same pixels as natively
        let a = served.draw("a", w, h).expect("the grid font has a");
        assert!(a.iter().any(|&c| c > 0));
        assert_eq!(
            a,
            crate::glyphs::GlyphSource::rasterize(&mut native, "a", w, h)
        );
        // a blank is drawn (as nothing), never handed on
        assert_eq!(
            served.draw(" ", w, h),
            Some(vec![0; usize::from(w) * usize::from(h)])
        );
        // an unassigned code point and 修 are not in a monospace Latin font: handed to the browser
        assert_eq!(served.draw("\u{0378}", w, h), None);
        assert_eq!(served.draw("修", w * 2, h), None);
        // and every font of this OS's list the system has, served alone as the login would
        let listed = served_list_fonts();
        assert!(
            listed.iter().any(|(_, f)| *f == family),
            "{family} is of the list"
        );
        for (bytes, family) in listed {
            let mut served = FontGlyphs::from_bytes(bytes, 1.25).expect("a listed font reads");
            assert_eq!(served.family(), Some(family.as_str()));
            hands_on_exactly_what_it_lacks(&mut served);
        }
    }

    /// The glyph ids `text` shapes to in `font` (0: the font's .notdef).
    fn glyph_ids(font: &mut FontGlyphs, text: &str) -> Vec<u16> {
        font.shaped(text)
            .layout_runs()
            .flat_map(|run| run.glyphs.iter().map(|g| g.glyph_id).collect::<Vec<_>>())
            .collect()
    }

    /// Every file of this OS's list the system has, each with the family it is picked by.
    fn served_list_fonts() -> Vec<(Vec<u8>, String)> {
        let fonts = FontSystem::new();
        monospace_preferences(FontOs::native())
            .iter()
            .filter_map(|family| {
                let id = fonts.db().query(&fontdb::Query {
                    families: &[Family::Name(family)],
                    ..fontdb::Query::default()
                })?;
                let path = match &fonts.db().face(id)?.source {
                    fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
                        path.clone()
                    }
                    fontdb::Source::Binary(_) => return None,
                };
                Some((std::fs::read(path).ok()?, family.to_string()))
            })
            .collect()
    }

    /// A served font draws a grapheme exactly when it holds every glyph of it, and hands on the
    /// rest whole: never a .notdef box among glyphs it has.
    fn hands_on_exactly_what_it_lacks(served: &mut FontGlyphs) {
        let family = served.family().unwrap_or("its monospace").to_string();
        let (w, h) = (served.cell().width as u16, served.cell().height as u16);
        // handed on by every font of either list: a keycap (the digit is there, U+20E3 is not;
        // the old all-.notdef rule drew [676, 861, 0] in Cascadia Mono and [20, 3, 0] in DejaVu
        // Sans Mono with a .notdef box), a ZWJ family, an emoji, an unassigned code point, 修
        for text in [
            "1\u{FE0F}\u{20E3}",
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
            "\u{1F642}",
            "\u{0378}",
            "修",
        ] {
            assert_eq!(
                served.draw(text, w * 2, h),
                None,
                "{family}: {text:?} is handed on"
            );
        }
        // the rest depends on the font: a heart, check and warning sign with VS16 are handed on
        // in Cascadia Mono ([0, 861]: no heart) and drawn in DejaVu Sans Mono ([2883, 3]: the
        // heart, the VS16 a space), as each OS's own window draws them; a braille blank is a
        // glyph without ink in Cascadia Mono (drawn blank) and missing in DejaVu Sans Mono
        for text in [
            "\u{2764}\u{FE0F}",
            "\u{2714}\u{FE0F}",
            "\u{26A0}\u{FE0F}",
            "\u{2764}",
            "a\u{20DD}",
            "x\u{0332}",
            "\u{2800}",
            "a",
            " ",
        ] {
            let ids = glyph_ids(served, text);
            let drawn = served.draw(text, w * 2, h);
            assert_eq!(
                drawn.is_some(),
                !ids.is_empty() && !ids.contains(&0),
                "{family}: {text:?} shapes to {ids:?}"
            );
        }
    }

    #[test]
    fn a_grapheme_is_drawn_only_when_every_glyph_is_found() {
        assert!(holds_every_glyph(&[68]));
        assert!(holds_every_glyph(&[]));
        assert!(!holds_every_glyph(&[0]));
        // a heart with VS16, a keycap, a ZWJ family: shaped in a Latin font, not all .notdef
        assert!(!holds_every_glyph(&[0, 861]));
        assert!(!holds_every_glyph(&[676, 861, 0]));
        assert!(!holds_every_glyph(&[0, 861, 0, 861, 0]));
    }

    #[test]
    fn natively_a_partly_missing_grapheme_is_handed_on_too() {
        // no system font has U+0378; the VS16 after it shapes to a space glyph
        let mut native = system_glyphs(1.25);
        let Some(font) = native.font_mut() else {
            return;
        };
        let (w, h) = (font.cell().width as u16, font.cell().height as u16);
        assert_eq!(font.draw("\u{0378}\u{FE0F}", w, h), None);
        assert_eq!(font.draw("\u{0378}", w, h), None);
    }

    #[test]
    fn natively_a_glyph_the_font_holds_without_ink_is_blank_not_a_box() {
        // U+2800 (braille blank, the empty areas of braille graphs): Cascadia Mono has it as an
        // empty glyph, drawn blank. DejaVu Sans Mono lacks it, but cosmic-text falls back to
        // DejaVu Sans, whose U+2800 is blank too: only where no font here has it is it the box
        let mut native = system_glyphs(1.25);
        let Some(font) = native.font_mut() else {
            return;
        };
        let ids = glyph_ids(font, "\u{2800}");
        let (w, h) = (font.cell().width as u16, font.cell().height as u16);
        let drawn = crate::glyphs::GlyphSource::rasterize(&mut native, "\u{2800}", w, h);
        if ids.is_empty() || ids.contains(&0) {
            eprintln!("no font here has U+2800 ({ids:?}): the box");
            assert!(drawn.iter().any(|&p| p > 0), "the missing box");
            return;
        }
        assert_eq!(drawn, vec![0; usize::from(w) * usize::from(h)], "{ids:?}");
    }

    #[test]
    fn every_glyph_sits_on_the_grid_fonts_baseline() {
        let mut native = system_glyphs(1.25);
        let Some(font) = native.font_mut() else {
            return;
        };
        let (w, h) = (font.cell().width as u16, font.cell().height as u16);
        // the bottom of a flat-bottomed letter is the baseline (the row above it is its last)
        let bottom = |c: &[u8], w: u16| {
            (0..usize::from(h)).rev().find(|&y| {
                c[y * usize::from(w)..(y + 1) * usize::from(w)]
                    .iter()
                    .any(|&p| p > 128)
            })
        };
        let Some(x) = font.draw("x", w, h) else {
            return;
        };
        let baseline = font.baseline() as usize;
        assert_eq!(bottom(&x, w), Some(baseline - 1));
        // 修 and 🙂 from fallback fonts (whose own lines sit lower): each glyph image's top is
        // exactly the grid baseline less the image's own height above its baseline
        for (text, cells) in [("修", 2u16), ("🙂", 2)] {
            let Some(drawn) = font.draw(text, w * cells, h) else {
                continue;
            };
            let buffer = font.shaped(text);
            let run = buffer.layout_runs().next().unwrap();
            let glyph = &run.glyphs[0];
            let physical = glyph.physical((0.0, 0.0), 1.0);
            let image = font
                .swash
                .get_image(&mut font.fonts, physical.cache_key)
                .clone()
                .unwrap();
            // the image's first row with anything in it (an emoji's may start transparent)
            let bytes = match image.content {
                SwashContent::Mask => 1,
                _ => 4,
            };
            let row = image.placement.width as usize * bytes;
            let lead = image
                .data
                .chunks(row)
                .position(|r| r.iter().skip(bytes - 1).step_by(bytes).any(|&c| c > 0))
                .unwrap() as i32;
            let want = font.baseline() + physical.y - image.placement.top + lead;
            let stride = usize::from(w * cells);
            let first = (0..usize::from(h))
                .find(|&y| drawn[y * stride..(y + 1) * stride].iter().any(|&p| p > 0))
                .unwrap() as i32;
            assert_eq!(
                first,
                want.max(0),
                "{text}: its own line puts its top at {}",
                run.line_y.round() as i32 + physical.y - image.placement.top
            );
        }
    }

    /// A font's bytes with the table directory alone: `tags`, each a record of 16 bytes.
    fn directory(tags: &[&[u8; 4]]) -> Vec<u8> {
        let mut out = vec![0, 1, 0, 0];
        out.extend((tags.len() as u16).to_be_bytes());
        out.extend([0; 6]);
        for tag in tags {
            out.extend(tag.as_slice());
            out.extend([0; 12]);
        }
        out
    }

    #[test]
    fn a_table_is_found_in_a_font_and_in_a_face_of_a_collection() {
        let colr = directory(&[b"cmap", b"COLR", b"glyf"]);
        let plain = directory(&[b"cmap", b"glyf", b"loca"]);
        assert!(has_table(&colr, 0, *b"COLR"));
        assert!(!has_table(&plain, 0, *b"COLR"));
        assert!(has_table(&plain, 0, *b"loca"));
        // a collection: the plain face first, the colour one second
        let mut ttc = b"ttcf".to_vec();
        ttc.extend([0, 1, 0, 0]);
        ttc.extend(2u32.to_be_bytes());
        let first = 12 + 8;
        ttc.extend((first as u32).to_be_bytes());
        ttc.extend(((first + plain.len()) as u32).to_be_bytes());
        ttc.extend(&plain);
        ttc.extend(&colr);
        assert!(!has_table(&ttc, 0, *b"COLR"));
        assert!(has_table(&ttc, 1, *b"COLR"));
        assert!(!has_table(&ttc, 2, *b"COLR"), "no third face");
        // what is not a font, or is cut short, has no table
        for broken in [&b""[..], b"ttcf", &colr[..20], &ttc[..14]] {
            assert!(!has_table(broken, 0, *b"COLR"), "{broken:?}");
        }
        // the system's own files, where they are: Cascadia Mono has none, Segoe UI Emoji has one
        for (path, colour) in [
            ("C:/Windows/Fonts/CascadiaMono.ttf", false),
            ("C:/Windows/Fonts/seguiemj.ttf", true),
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                assert_eq!(has_table(&bytes, 0, *b"COLR"), colour, "{path}");
            }
        }
    }

    #[test]
    fn only_an_inkless_glyph_of_a_colour_font_that_should_show_counts_as_missing() {
        // a colour emoji swash painted nothing of (COLRv1): handed on, never a blank cell
        assert!(inkless_counts_as_missing(false, true, "\u{1F642}"));
        assert!(inkless_counts_as_missing(
            false,
            true,
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}"
        ));
        // drawn: kept
        assert!(!inkless_counts_as_missing(true, true, "\u{1F642}"));
        // a blank glyph of a font without COLR (U+2800 in Cascadia Mono, a space): blank
        assert!(!inkless_counts_as_missing(false, false, "\u{2800}"));
        assert!(!inkless_counts_as_missing(false, false, " "));
        // a colour font's own blanks and joiners show nothing anyway
        for quiet in [" ", "\u{FE0F}", "\u{200D}", "\u{E0067}\u{E007F}", ""] {
            assert!(invisible(quiet), "{quiet:?}");
            assert!(!inkless_counts_as_missing(false, true, quiet), "{quiet:?}");
        }
        for shown in ["\u{2800}", "a", "\u{20E3}", "修"] {
            assert!(!invisible(shown), "{shown:?}");
        }
    }

    /// Original two-glyph fixture. Glyph 1 is either a triangle or an empty
    /// outline. An optional COLR table has no layers for swash to render.
    fn test_font(family: &str, codepoint: char, colr: bool, right_tip: Option<bool>) -> Vec<u8> {
        fn be(parts: &[&[u8]]) -> Vec<u8> {
            parts.concat()
        }
        let (u16b, i16b, u32b) = (
            |v: u16| v.to_be_bytes().to_vec(),
            |v: i16| v.to_be_bytes().to_vec(),
            |v: u32| v.to_be_bytes().to_vec(),
        );
        let head = be(&[
            &u16b(1),
            &u16b(0),
            &u32b(0x0001_0000),
            &u32b(0),
            &u32b(0x5F0F_3CF5),
            &u16b(0x000B),
            &u16b(1000),
            &[0; 16],
            &i16b(0),
            &i16b(-200),
            &i16b(600),
            &i16b(800),
            &u16b(0),
            &u16b(8),
            &i16b(2),
            &i16b(0),
            &i16b(0),
        ]);
        assert_eq!(head.len(), 54);
        let hhea = be(&[
            &u16b(1),
            &u16b(0),
            &i16b(800),
            &i16b(-200),
            &i16b(0),
            &u16b(600),
            &i16b(0),
            &i16b(0),
            &i16b(600),
            &i16b(1),
            &i16b(0),
            &i16b(0),
            &[0; 8],
            &i16b(0),
            &u16b(2),
        ]);
        assert_eq!(hhea.len(), 36);
        let maxp = be(&[&u32b(0x0000_5000), &u16b(2)]);
        let hmtx = be(&[&u16b(600), &i16b(0), &u16b(600), &i16b(0)]);
        // format 12 (Windows, full Unicode): one group mapping to glyph 1
        let grid = family == "Grid" && codepoint != '0';
        let mut cmap = be(&[
            &u16b(0),
            &u16b(1),
            &u16b(3),
            &u16b(10),
            &u32b(12),
            &u16b(12),
            &u16b(0),
            &u32b(if grid { 40 } else { 28 }),
            &u32b(0),
            &u32b(if grid { 2 } else { 1 }),
        ]);
        if grid {
            cmap.extend(be(&[&u32b(48), &u32b(48), &u32b(1)]));
        }
        cmap.extend(be(&[
            &u32b(codepoint.into()),
            &u32b(codepoint.into()),
            &u32b(1),
        ]));
        // A triangle offset inside the glyph box, with three on-curve points.
        let mut glyf = Vec::new();
        if let Some(right) = right_tip {
            let (start, dx) = if right { (100, 400) } else { (500, -400) };
            glyf = be(&[
                &i16b(1),
                &i16b(100),
                &i16b(0),
                &i16b(500),
                &i16b(500),
                &u16b(2),
                &u16b(0),
                &[1, 1, 1],
                &i16b(start),
                &i16b(dx),
                &i16b(-dx),
                &i16b(0),
                &i16b(250),
                &i16b(250),
                &[0],
            ]);
        }
        let loca = be(&[&u16b(0), &u16b(0), &u16b((glyf.len() / 2) as u16)]);
        glyf.resize(glyf.len().max(4), 0);
        let postscript = family.replace(' ', "");
        let names: [(u16, &str); 2] = [(1, family), (6, &postscript)];
        let strings: Vec<Vec<u8>> = names
            .iter()
            .map(|(_, s)| s.encode_utf16().flat_map(u16::to_be_bytes).collect())
            .collect();
        let mut name = be(&[&u16b(0), &u16b(2), &u16b(6 + 12 * 2)]);
        let mut at = 0u16;
        for ((id, _), s) in names.iter().zip(&strings) {
            let len = s.len() as u16;
            name.extend(be(&[
                &u16b(3),
                &u16b(1),
                &u16b(0x409),
                &u16b(*id),
                &u16b(len),
                &u16b(at),
            ]));
            at += len;
        }
        name.extend(strings.concat());
        let post = be(&[
            &u32b(0x0003_0000),
            &u32b(0),
            &i16b(-100),
            &i16b(50),
            &u32b(u32::from(!matches!(
                family,
                "Symbols Nerd Font" | "JetBrainsMono Nerd Font"
            ))),
            &[0; 16],
        ]);
        let colr_table = be(&[&u16b(0), &u16b(0), &u32b(14), &u32b(14), &u16b(0)]);
        let mut tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
            (b"cmap", cmap),
            (b"glyf", glyf),
            (b"head", head),
            (b"hhea", hhea),
            (b"hmtx", hmtx),
            (b"loca", loca),
            (b"maxp", maxp),
            (b"name", name),
            (b"post", post),
        ];
        if colr {
            tables.push((b"COLR", colr_table));
        }
        tables.sort_by_key(|(tag, _)| **tag);
        let count = tables.len() as u16;
        let mut out = be(&[&u32b(0x0001_0000), &u16b(count), &[0; 6]]);
        let mut offset = 12 + 16 * tables.len();
        let mut data = Vec::new();
        for (tag, table) in &tables {
            out.extend(be(&[
                tag.as_slice(),
                &u32b(0),
                &u32b(offset as u32),
                &u32b(table.len() as u32),
            ]));
            data.extend(table);
            while data.len() % 4 != 0 {
                data.push(0);
            }
            offset = 12 + 16 * tables.len() + data.len();
        }
        out.extend(data);
        out
    }

    #[test]
    fn banner_prefetch_supplies_the_rasterizers_exact_face_hash() {
        let mut db = fontdb::Database::new();
        db.load_font_data(test_font("Grid", '0', false, Some(true)));
        let cjk = test_font("Banner fallback", '修', false, Some(false));
        let expected = xiu_glyphs::face_hash(&cjk);
        db.load_font_data(cjk);
        let fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
        let mut glyphs = FontGlyphs::new(fonts, Some("Grid".into()), 1., "fixtures");
        glyphs.prefetch_banner_faces();
        let id = *glyphs
            .pending_hashes
            .keys()
            .next()
            .expect("banner fallback queued");
        assert_eq!(glyphs.face(id), (expected, 0));
        glyphs.prefetch_banner_faces();
        assert!(glyphs.pending_hashes.is_empty());
    }

    #[test]
    fn draw_hands_on_an_inkless_glyph_of_a_colour_font_and_keeps_a_plain_fonts_blank() {
        // the same empty glyph for U+1F642: from a font with a COLR table it is a colour glyph
        // swash could not paint (handed on, never a blank cell); from one without, the font's own
        // blank (drawn blank). Without the rule in `draw` the first would come out blank too.
        let text = "\u{1F642}";
        let colour = test_font("Xiu Inkless Test", '🙂', true, None);
        let plain = test_font("Xiu Inkless Test", '🙂', false, None);
        assert!(has_table(&colour, 0, *b"COLR") && !has_table(&plain, 0, *b"COLR"));
        let mut plain = FontGlyphs::from_bytes(plain, 1.25).expect("the plain font reads");
        let (w, h) = (plain.cell().width as u16 * 2, plain.cell().height as u16);
        assert_eq!(glyph_ids(&mut plain, text), vec![1], "found, not .notdef");
        let blank = plain.draw(text, w, h).expect("found and rendered: drawn");
        assert!(
            blank.iter().all(|&c| c == 0),
            "and blank, as the font has it"
        );
        let mut colour = FontGlyphs::from_bytes(colour, 1.25).expect("the colour font reads");
        assert_eq!(glyph_ids(&mut colour, text), vec![1]);
        assert_eq!(colour.draw(text, w, h), None, "handed on");
    }

    #[test]
    fn powerline_uses_grid_then_covering_mono_then_procedure_and_fills_the_cell() {
        use crate::glyphs::{GlyphSource, powerline};
        let mut db = fontdb::Database::new();
        for (name, codepoint, right) in [
            ("Symbols Nerd Font", '\u{e0b0}', false),
            ("JetBrainsMono Nerd Font", '\u{e0b3}', true),
            ("JetBrainsMono Nerd Font Propo", '\u{e0b2}', false),
            ("A Mono PL", '\u{e0b0}', false),
            ("B Mono NF", '\u{e0b1}', false),
            ("Grid", '\u{e0b0}', true),
        ] {
            db.load_font_data(test_font(name, codepoint, false, Some(right)));
        }
        let fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
        let font = FontGlyphs::new(fonts, Some("Grid".into()), 1., "fixtures");
        let mut source = Layered::new(Some(font), MissingBoxes::new(1.));
        for (w, h) in [(19, 27), (3, 3)] {
            let right = source.rasterize("\u{e0b0}", w, h);
            let left = source.rasterize("\u{e0b1}", w, h);
            let width = usize::from(w);
            for mask in [&right, &left] {
                assert!(mask[..width].iter().any(|&p| p > 0));
                assert!(mask[mask.len() - width..].iter().any(|&p| p > 0));
                assert!(mask.chunks(width).any(|row| row[0] > 0));
                assert!(mask.chunks(width).any(|row| row[width - 1] > 0));
            }
            let edge_ink = |mask: &[u8], col| {
                mask.chunks(width)
                    .map(|row| u32::from(row[col]))
                    .sum::<u32>()
            };
            assert!(
                edge_ink(&right, 0) > edge_ink(&right, width - 1),
                "grid face"
            );
            assert!(
                edge_ink(&left, 0) < edge_ink(&left, width - 1),
                "covering Mono NF"
            );
            assert_eq!(
                source.rasterize("\u{e0b2}", w, h),
                powerline("\u{e0b2}", w, h).unwrap()
            );
            assert_eq!(
                source.rasterize("\u{e0b3}", w, h),
                powerline("\u{e0b3}", w, h).unwrap()
            );
        }
    }

    #[test]
    fn changing_the_covering_symbol_face_invalidates_only_its_grapheme_key() {
        use crate::glyphs::GlyphSource;
        let system = |symbol| {
            let mut db = fontdb::Database::new();
            db.load_font_data(test_font("Grid", '0', false, Some(true)));
            if let Some(right) = symbol {
                db.load_font_data(test_font("Installed NF", '\u{e0b1}', false, Some(right)));
            }
            Layered::new(
                Some(FontGlyphs::new(
                    FontSystem::new_with_locale_and_db("en-US".into(), db),
                    Some("Grid".into()),
                    1.,
                    "fixtures",
                )),
                MissingBoxes::new(1.),
            )
        };
        let mut absent = system(None);
        let mut installed = system(Some(true));
        let mut replaced = system(Some(false));
        assert_eq!(absent.grid_face(), installed.grid_face());
        assert_eq!(absent.source("0"), installed.source("0"));
        assert_ne!(absent.source("\u{e0b1}"), installed.source("\u{e0b1}"));
        assert_ne!(installed.source("\u{e0b1}"), replaced.source("\u{e0b1}"));
    }

    /// Fonts with a COLR table to draw emoji with: the files XIU_TEST_FONTS names (paths as the
    /// OS separates them; e.g. a COLRv1-only Noto Color Emoji, which no OS here has as the
    /// emoji font Xiu falls back to) and the system's own colour faces.
    fn colour_fonts() -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        if let Some(given) = std::env::var_os("XIU_TEST_FONTS") {
            for path in std::env::split_paths(&given) {
                let bytes = std::fs::read(&path).expect("a font XIU_TEST_FONTS names");
                out.push((path.display().to_string(), bytes));
            }
        }
        let fonts = FontSystem::new();
        let mut seen = std::collections::HashSet::new();
        // the emoji faces only: reading every file's table directory would map every font
        for face in fonts
            .db()
            .faces()
            .filter(|f| f.families.iter().any(|(name, _)| name.contains("Emoji")))
        {
            let path = match &face.source {
                fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => path.clone(),
                fontdb::Source::Binary(_) => continue,
            };
            if !seen.insert(path.clone()) {
                continue;
            }
            let colour = fonts
                .db()
                .with_face_data(face.id, |data, index| has_table(data, index, *b"COLR"))
                .unwrap_or(false);
            if colour && let Ok(bytes) = std::fs::read(&path) {
                out.push((path.display().to_string(), bytes));
            }
        }
        out.retain(|(_, bytes)| has_table(bytes, 0, *b"COLR"));
        out
    }

    #[test]
    fn an_emoji_from_a_colour_font_is_drawn_or_handed_on_never_left_blank() {
        // a COLRv1 glyph swash cannot paint comes out without ink: it is handed on whole (the
        // browser's fallback, natively the hollow box) instead of vanishing
        let fonts = colour_fonts();
        if fonts.is_empty() {
            eprintln!("no font with a COLR table here: skipped");
        }
        for (path, bytes) in fonts {
            let Some(mut font) = FontGlyphs::from_bytes(bytes, 1.25) else {
                continue;
            };
            let (w, h) = (font.cell().width as u16 * 2, font.cell().height as u16);
            for text in [
                "\u{1F642}",
                "\u{2764}\u{FE0F}",
                "1\u{FE0F}\u{20E3}",
                "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
            ] {
                let ids = glyph_ids(&mut font, text);
                let drawn = font.draw(text, w, h);
                eprintln!(
                    "{path}: {text:?} shapes to {ids:?}: {}",
                    match &drawn {
                        None => "handed on",
                        Some(d) if d.iter().any(|&c| c > 0) => "drawn",
                        Some(_) => "BLANK",
                    }
                );
                if let Some(d) = drawn {
                    assert!(d.iter().any(|&c| c > 0), "{path}: {text:?} left blank");
                }
            }
        }
    }

    #[test]
    fn a_browser_without_abort_signal_timeout_still_bounds_the_fetch() {
        assert_eq!(fetch_timeout(true, true), FetchTimeout::Signal);
        assert_eq!(fetch_timeout(true, false), FetchTimeout::Signal);
        // Safari before 16, Chrome before 103, Firefox before 100: the controller and a timer
        assert_eq!(fetch_timeout(false, true), FetchTimeout::Controller);
        assert_eq!(fetch_timeout(false, false), FetchTimeout::None);
    }

    #[test]
    fn the_browsers_fetch_aborts_through_a_controller_and_a_rust_timer() {
        // canvas.rs is built for wasm32 only, and no test here runs a browser: what it does is
        // read from its source (the wasm32 build and clippy check that it compiles)
        let source = include_str!("canvas.rs")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for part in [
            "crate::fonts::fetch_timeout(has_abort_timeout(), has_abort_controller())",
            "web_sys::AbortSignal::timeout_with_u32(",
            "web_sys::AbortController::new()",
            "controller.abort();",
            "Closure::<dyn FnMut()>::new(move || {",
            "set_timeout_with_callback_and_timeout_and_arguments_0(",
            "GRID_FONT_TIMEOUT_MS as i32,",
            "init.set_signal(Some(&signal));",
            "self.window.clear_timeout_with_handle(self.handle);",
            "impl Drop for AbortTimer {",
            "_abort: Closure<dyn FnMut()>,",
            "AbortTimer::start(&window, &init)",
        ] {
            assert!(source.contains(part), "{part}");
        }
        // the timer is held until the fetch and the body's reading are over: bound to a name,
        // not dropped at once, and made before the request goes out
        let held = source
            .find("let (way, _timer) = match")
            .expect("the timer held");
        let fetched = source.find("window.fetch_with_str_and_init(").unwrap();
        let read = source.find(".array_buffer()").unwrap();
        assert!(held < fetched && fetched < read);
        assert!(!source.contains("let _ = AbortTimer"));
    }
}
