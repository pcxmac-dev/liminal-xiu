//! Draws the shell's view on a texture (the window's surface, the browser's canvas, or a
//! snapshot's texture off-screen): a black background, the background scheme chosen behind the
//! text when the animation runs (xiu-scheme's host runs it, 0.22.5) and the four symbols (the
//! overlay's circle, then the window's controls: the triangle, the square and the X) in the
//! upper-left corner over it (their own pass, first: [`crate::backdrop`], [`crate::toggle`]), then
//! in the text's pass the cursor and the underlines as solid boxes and every grapheme in its cells,
//! through Xiu's shared glyph cache.

use std::cell::OnceCell;
use std::collections::HashMap;
use xiu_core::controls::Chrome;
use xiu_core::grid::{CellSize, Margins, cell_origin, grid_size, margins};
use xiu_core::shell::{LineKind, View};
use xiu_core::text::cells;
use xiu_draw::text::{Quad, Text};
use xiu_glyphs::{CacheError, GlyphCache, GlyphKey, Placement};
use xiu_scheme::{Gpu, Host, Registry, SEED, Theme};

use crate::backdrop::Backdrop;
use crate::glyphs::{GlyphSource, bitmap, strike, terminal_key};
use crate::toggle;

/// A colour as sRGB bytes.
pub type Rgb = (u8, u8, u8);

/// A plug-in's own way of hearing whether the shell's text is shown over its schemes (0.22.6):
/// xiu-scheme's interface has no word for it at the commit the plug-ins build against (7519b3e),
/// so each plug-in that cares has a function of its own (`xiu_demos::set_text_shown`), which the
/// app hands the painter with its schemes ([`Schemes`]) and the painter calls before every frame
/// it draws ([`run_scheme`]).
pub type TextShown = fn(bool);

/// The schemes to draw behind the text and the plug-ins' functions to tell, before every frame,
/// whether the shell's text is shown over them: handed to the painter together
/// ([`Painter::set_schemes`]), so the schemes never come without their listeners.
pub struct Schemes {
    pub registry: Registry,
    pub text_listeners: Vec<TextShown>,
}

/// A frame of the scheme, the painter's only way to run it: tells `listeners` whether the shell's
/// text is shown (`overlay`) first, then hands `frame` the surface the scheme moves and draws on,
/// `size` in the target's physical pixels at `scale` (the size its lines bounce in and are
/// mapped on, so they reach every edge of what is shown).
pub fn run_scheme(
    listeners: &[TextShown],
    overlay: bool,
    size: (u32, u32),
    scale: f64,
    frame: impl FnOnce(xiu_scheme::Viewport),
) {
    tell_text_shown(listeners, overlay);
    frame(xiu_scheme::Viewport { size, scale });
}

/// Tells each of `listeners` whether the shell's text is shown (`shown`), as every frame does
/// before the scheme is moved on and prepared.
pub fn tell_text_shown(listeners: &[TextShown], shown: bool) {
    for tell in listeners {
        tell(shown);
    }
}

/// The background.
pub const BACKGROUND: Rgb = (0, 0, 0);
/// The cursor's box; the character it stands on is drawn in the background's colour.
pub const CURSOR: Rgb = (220, 220, 220);

/// The colour of a line of each kind.
pub fn line_colour(kind: LineKind) -> Rgb {
    match kind {
        LineKind::Banner => (126, 200, 255),
        LineKind::Input => (236, 236, 236),
        LineKind::Output => (196, 196, 196),
        LineKind::Error => (255, 138, 128),
    }
}

/// Xiu's colours as a scheme is given them (0.22.5): the background, the colour of what commands
/// print, and the banner's.
pub fn theme() -> Theme {
    let rgb = |(r, g, b): Rgb| [r, g, b];
    Theme {
        background: rgb(BACKGROUND),
        text: rgb(line_colour(LineKind::Output)),
        accent: rgb(line_colour(LineKind::Banner)),
    }
}

#[derive(Debug)]
pub struct CellQuad {
    pub grapheme: Option<Box<str>>,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub color: Rgb,
}

/// The boxes to draw for `view` on a grid of `cell`s inside `margins`: the cursor and the
/// underlines first (solid boxes), then each character in its cells, the one under the cursor
/// in the background's colour. A space draws nothing.
pub fn lay_out(view: &View, cell: CellSize, margins: Margins, scale: f64) -> Vec<CellQuad> {
    let estimated: usize = usize::from(view.cursor.is_some())
        + view.underlines.len()
        + view.rows.iter().map(|r| r.text.len()).sum::<usize>();
    let mut drawn = Vec::with_capacity(estimated);
    let boxed = |row: usize, col: usize, cols: usize, top: u32, height: u32, rgb: Rgb| {
        let (x, y) = cell_origin(row, col, cell, margins);
        CellQuad {
            grapheme: None,
            left: x as f32,
            top: (y + top) as f32,
            width: (cols as u32 * cell.width) as f32,
            height: height as f32,
            color: rgb,
        }
    };
    if let Some(c) = view.cursor {
        drawn.push(boxed(c.row, c.col, c.width, 0, cell.height, CURSOR));
    }
    // an underline one pixel thick at scale 1, two at scale 2
    let thickness = scale.max(1.0).round() as u32;
    for u in &view.underlines {
        let kind = view.rows.get(u.row).map_or(LineKind::Input, |r| r.kind);
        let top = cell.height.saturating_sub(thickness);
        drawn.push(boxed(
            u.row,
            u.col,
            u.width,
            top,
            thickness,
            line_colour(kind),
        ));
    }
    for (r, row) in view.rows.iter().enumerate() {
        for (col, grapheme, width) in cells(&row.text) {
            if grapheme.trim().is_empty() {
                continue;
            }
            let under_cursor = view.cursor.is_some_and(|c| c.row == r && c.col == col);
            let rgb = if under_cursor {
                BACKGROUND
            } else {
                line_colour(row.kind)
            };
            let (x, y) = cell_origin(r, col, cell, margins);
            drawn.push(CellQuad {
                grapheme: Some(grapheme.into()),
                left: x as f32,
                top: y as f32,
                width: (width as u32 * cell.width) as f32,
                height: cell.height as f32,
                color: rgb,
            });
        }
    }
    drawn
}

#[derive(Debug)]
enum CacheKey {
    View(View),
    Generation(u64),
}

/// What the text was last prepared for (0.22.1): Xiu lays out and uploads the text only when
/// the view (its text, cursor, underlines, scroll), the surface's size or the scale changed; a
/// frame drawn only for the animation behind it draws the text prepared before.
#[derive(Debug, Default)]
pub struct PrepareCache {
    last: Option<(CacheKey, (u32, u32), f64)>,
    valid: bool,
    #[cfg(test)]
    view_clones: std::cell::Cell<usize>,
    #[cfg(test)]
    view_compares: std::cell::Cell<usize>,
}

impl PrepareCache {
    /// Whether the text must be prepared for `view` at `size` and `scale`; remembers them.
    pub fn wants(&mut self, view: &View, size: (u32, u32), scale: f64) -> bool {
        if self.matches(view, size, scale) {
            return false;
        }
        #[cfg(test)]
        self.view_clones.set(self.view_clones.get() + 1);
        self.last = Some((CacheKey::View(view.clone()), size, scale));
        self.valid = true;
        true
    }

    /// Whether the text must be prepared for a view at `generation`, `size` and `scale`;
    /// remembers the generation without cloning or comparing a [`View`].
    pub fn wants_generation(&mut self, generation: u64, size: (u32, u32), scale: f64) -> bool {
        if self.matches_generation(generation, size, scale) {
            return false;
        }
        self.last = Some((CacheKey::Generation(generation), size, scale));
        self.valid = true;
        true
    }

    /// Whether the prepared text already matches `generation` at `size` and `scale`.
    pub fn matches_generation(&self, generation: u64, size: (u32, u32), scale: f64) -> bool {
        self.valid
            && matches!(
                self.last.as_ref(),
                Some((CacheKey::Generation(g), s, k))
                    if *g == generation && *s == size && *k == scale
            )
    }

    fn matches(&self, view: &View, size: (u32, u32), scale: f64) -> bool {
        if !self.valid {
            return false;
        }
        let Some((CacheKey::View(v), s, k)) = self.last.as_ref() else {
            return false;
        };
        if *s != size || *k != scale {
            return false;
        }
        #[cfg(test)]
        self.view_compares.set(self.view_compares.get() + 1);
        v == view
    }

    /// Invalidates prepared geometry.
    pub fn forget(&mut self) {
        self.valid = false;
    }

    fn view(&self) -> Option<&View> {
        match self.last.as_ref() {
            Some((CacheKey::View(v), _, _)) => Some(v),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn view_clones(&self) -> usize {
        self.view_clones.get()
    }

    #[cfg(test)]
    pub(crate) fn view_compares(&self) -> usize {
        self.view_compares.get()
    }

    /// A frame's text: `prepare` runs only when the text must be prepared, and when it fails the
    /// next frame tries again. Whether it ran. (Painter::paint draws every frame through this.)
    pub fn frame<E: std::fmt::Display>(
        &mut self,
        view: &View,
        size: (u32, u32),
        scale: f64,
        prepare: impl FnOnce() -> Result<(), E>,
    ) -> bool {
        if !self.wants(view, size, scale) {
            return false;
        }
        if let Err(e) = prepare() {
            log::warn!("the text could not all be prepared ({e}): drawn as far as it was");
            // tried again at the next frame
            self.forget();
        }
        true
    }

    /// Generation-keyed [`PrepareCache::frame`]: skips [`View`] clones and string comparisons on
    /// unchanged frames; `prepare` runs only when `generation`, `size` or `scale` changed (or
    /// after [`PrepareCache::forget`]).
    pub fn frame_generation<E: std::fmt::Display>(
        &mut self,
        generation: u64,
        size: (u32, u32),
        scale: f64,
        prepare: impl FnOnce() -> Result<(), E>,
    ) -> bool {
        if !self.wants_generation(generation, size, scale) {
            return false;
        }
        if let Err(e) = prepare() {
            log::warn!("the text could not all be prepared ({e}): drawn as far as it was");
            // tried again at the next frame
            self.forget();
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resolved {
    Placed(Placement),
    Full,
    Skipped,
}

/// Per-frame resolution for one non-ASCII or non-printable grapheme, keyed by cell width
/// (`xiu_core::text::cells` yields 1 or 2).
#[derive(Clone, Copy, Default)]
struct FrameEntry {
    narrow: Option<Resolved>,
    wide: Option<Resolved>,
}

impl FrameEntry {
    fn get(self, width: usize) -> Option<Resolved> {
        match width {
            1 => self.narrow,
            2 => self.wide,
            _ => None,
        }
    }

    fn set(&mut self, width: usize, resolved: Resolved) {
        match width {
            1 => self.narrow = Some(resolved),
            2 => self.wide = Some(resolved),
            _ => {}
        }
    }
}

/// Resolves each distinct `(grapheme, width)` at most once per frame: printable ASCII
/// `0x20..=0x7E` of width 1 hits a 128-entry direct table, and everything else uses the
/// reusable `non_ascii` map.
fn resolve_frame_glyph(
    ascii: &mut [Option<Resolved>; 128],
    non_ascii: &mut HashMap<Box<str>, FrameEntry>,
    grapheme: &str,
    width: usize,
    resolve: impl FnOnce() -> Resolved,
) -> Resolved {
    if let (&[b @ 0x20..=0x7E], 1) = (grapheme.as_bytes(), width) {
        let idx = usize::from(b);
        if let Some(resolved) = ascii[idx] {
            return resolved;
        }
        let resolved = resolve();
        ascii[idx] = Some(resolved);
        return resolved;
    }
    if width == 1 || width == 2 {
        if let Some(resolved) = non_ascii.get(grapheme).and_then(|e| e.get(width)) {
            return resolved;
        }
        let resolved = resolve();
        if let Some(entry) = non_ascii.get_mut(grapheme) {
            entry.set(width, resolved);
        } else {
            let mut entry = FrameEntry::default();
            entry.set(width, resolved);
            non_ascii.insert(grapheme.into(), entry);
        }
        return resolved;
    }
    resolve()
}

/// Terminal geometry and the placements it last referenced.
pub struct Painter {
    glyphs: Box<dyn GlyphSource>,
    placements: HashMap<GlyphKey, Placement>,
    frame_glyphs: HashMap<Box<str>, FrameEntry>,
    text: Text,
    format: wgpu::TextureFormat,
    scale: f64,
    drawn: OnceCell<Vec<CellQuad>>,
    drawn_metrics: Option<(CellSize, Margins, f64)>,
    /// The last view moved in through [`Painter::paint_generation`], kept (without cloning) for
    /// lazy [`Painter::laid_out`].
    last_view: Option<View>,
    /// The scheme drawn behind the text, run by its host: none until the app gives the painter its
    /// schemes ([`Painter::set_schemes`]).
    host: Host,
    /// Xiu's own shapes over the scheme: the four symbols ([`toggle::symbols`]).
    backdrop: Backdrop,
    /// Told before every frame whether the shell's text is shown (0.22.6): none until the app
    /// hands them over with its schemes ([`Painter::set_schemes`]).
    text_listeners: Vec<TextShown>,
    prepared: PrepareCache,
    warned_full: bool,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    cache_lookups: usize,
}

impl Painter {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &GlyphCache,
        format: wgpu::TextureFormat,
        glyphs: Box<dyn GlyphSource>,
        scale: f64,
    ) -> Self {
        let text = Text::new(device, cache, format);
        log::info!("glyphs from {}", glyphs.describe());
        Painter {
            glyphs,
            placements: HashMap::new(),
            frame_glyphs: HashMap::new(),
            text,
            format,
            scale,
            drawn: OnceCell::new(),
            drawn_metrics: None,
            last_view: None,
            host: Host::new(
                &Gpu {
                    device,
                    queue,
                    format,
                },
                Registry::new(),
                SEED,
                theme(),
            ),
            backdrop: Backdrop::new(device, format),
            text_listeners: Vec::new(),
            prepared: PrepareCache::default(),
            warned_full: false,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            cache_lookups: 0,
        }
    }

    pub fn cell(&self) -> CellSize {
        self.glyphs.cell()
    }

    pub fn margins(&self) -> Margins {
        margins(self.scale)
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The grid's columns and rows on a texture of `size`.
    pub fn grid(&self, size: (u32, u32)) -> (usize, usize) {
        grid_size(size, self.cell(), self.margins())
    }

    /// The text at a new scale: measured again, and the glyphs drawn before forgotten.
    pub fn set_scale(&mut self, scale: f64) {
        if scale == self.scale {
            return;
        }
        self.scale = scale;
        self.glyphs.set_scale(scale);
        self.prepared.forget();
    }

    /// The schemes to draw behind the text (0.22.5): the registry's first is drawn from the next
    /// frame on, made with Xiu's seed in its colours ([`theme`]); and their plug-ins' functions,
    /// told before every frame whether the shell's text is shown over them (0.22.6: the overlay).
    pub fn set_schemes(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, schemes: Schemes) {
        let gpu = Gpu {
            device,
            queue,
            format: self.format,
        };
        self.host = Host::new(&gpu, schemes.registry, SEED, theme());
        self.text_listeners = schemes.text_listeners;
    }

    /// Draws the scheme called `name` from the next frame on; whether there is one by that name.
    pub fn set_scheme(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, name: &str) -> bool {
        let gpu = Gpu {
            device,
            queue,
            format: self.format,
        };
        self.host.select(&gpu, name)
    }

    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &mut GlyphCache,
        size: (u32, u32),
        view: &View,
    ) -> Result<(), String> {
        let cell = self.cell();
        let margins = self.margins();
        let scale = self.scale;
        let srgb = self.format.is_srgb();
        self.drawn.take();
        self.drawn_metrics = Some((cell, margins, scale));
        self.placements.clear();
        #[cfg(all(test, not(target_arch = "wasm32")))]
        {
            self.cache_lookups = 0;
        }
        let (cols, rows) = self.grid(size);
        self.glyphs.prepare_cells(cols.saturating_mul(rows));
        let strike = strike(self.glyphs.as_ref(), scale);

        let visible_bytes: usize = view
            .rows
            .iter()
            .take(rows.saturating_add(1))
            .map(|row| row.text.len())
            .sum();
        let mut quads = Vec::with_capacity(
            usize::from(view.cursor.is_some()) + view.underlines.len() + visible_bytes,
        );
        let tint_of = |(r, g, b): Rgb| {
            let [r, g, b] = Theme::colour([r, g, b], srgb);
            [r, g, b, 1.0]
        };

        if let Some(c) = view.cursor {
            let (x, y) = cell_origin(c.row, c.col, cell, margins);
            let (left, top) = (x as f32, y as f32);
            if left < size.0 as f32 && top < size.1 as f32 {
                quads.push(Quad {
                    rect: [
                        left,
                        top,
                        (c.width as u32 * cell.width) as f32,
                        cell.height as f32,
                    ],
                    tint: tint_of(CURSOR),
                    placement: None,
                });
            }
        }

        // an underline one pixel thick at scale 1, two at scale 2
        let thickness = scale.max(1.0).round() as u32;
        let underline_top = cell.height.saturating_sub(thickness);
        for u in &view.underlines {
            let (x, y) = cell_origin(u.row, u.col, cell, margins);
            let (left, top) = (x as f32, (y + underline_top) as f32);
            if left >= size.0 as f32 || top >= size.1 as f32 {
                continue;
            }
            let kind = view.rows.get(u.row).map_or(LineKind::Input, |r| r.kind);
            quads.push(Quad {
                rect: [
                    left,
                    top,
                    (u.width as u32 * cell.width) as f32,
                    thickness as f32,
                ],
                tint: tint_of(line_colour(kind)),
                placement: None,
            });
        }

        let cursor_fg = tint_of(BACKGROUND);
        let mut ascii: [Option<Resolved>; 128] = [None; 128];
        self.frame_glyphs.clear();
        let frame_glyphs = &mut self.frame_glyphs;
        let glyphs = self.glyphs.as_mut();
        let placements = &mut self.placements;
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let cache_lookups = &mut self.cache_lookups;
        let mut full = 0;
        let mut skipped = 0;

        for (r, row) in view.rows.iter().enumerate() {
            let row_y = margins.top + r as u32 * cell.height;
            let top = row_y as f32;
            if top >= size.1 as f32 {
                continue;
            }
            let row_tint = tint_of(line_colour(row.kind));
            let cursor_col = view.cursor.and_then(|c| (c.row == r).then_some(c.col));
            for (col, grapheme, width) in cells(&row.text) {
                match grapheme.as_bytes() {
                    [b' '] => continue,
                    [b] if b.is_ascii_graphic() => {}
                    _ if grapheme.trim().is_empty() => continue,
                    _ => {}
                }
                let left = (margins.left + col as u32 * cell.width) as f32;
                if left >= size.0 as f32 {
                    continue;
                }
                let quad_w = (width as u32 * cell.width) as f32;
                let quad_h = cell.height as f32;
                let cell_px = [quad_w as u16, quad_h as u16];
                let resolved =
                    resolve_frame_glyph(&mut ascii, frame_glyphs, grapheme, width, || {
                        let source = glyphs.source(grapheme);
                        let mut key = terminal_key(strike, grapheme, cell_px, source);
                        key.kind = glyphs.kind(grapheme);
                        #[cfg(all(test, not(target_arch = "wasm32")))]
                        {
                            *cache_lookups += 1;
                        }
                        match cache.get(device, &key, &mut |k: &GlyphKey| {
                            bitmap(glyphs, grapheme, k)
                        }) {
                            Ok(p) => {
                                placements.insert(key, p);
                                Resolved::Placed(p)
                            }
                            Err(CacheError::Full) => Resolved::Full,
                            Err(_) => Resolved::Skipped,
                        }
                    });
                let placement = match resolved {
                    Resolved::Placed(p) => Some(p),
                    Resolved::Full => {
                        full += 1;
                        continue;
                    }
                    Resolved::Skipped => {
                        skipped += 1;
                        continue;
                    }
                };
                let tint = if cursor_col == Some(col) {
                    cursor_fg
                } else {
                    row_tint
                };
                quads.push(Quad {
                    rect: [left, top, quad_w, quad_h],
                    tint,
                    placement,
                });
            }
        }

        self.text.upload_terminal(device, queue, cache, size, quads);
        if full > 0 && !self.warned_full {
            log::warn!("terminal atlas capacity exceeded, skipped {full} cells");
            self.warned_full = true;
        }
        if skipped > 0 {
            return Err(format!("{skipped} glyphs could not be placed"));
        }
        Ok(())
    }

    fn prepare_backdrop(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
        animation: Option<f64>,
        chrome: Chrome,
    ) {
        // the scheme moved on to the animation's time and its buffers written (while the
        // animation is off nothing is moved or drawn: it waits where it is)
        let gpu = Gpu {
            device,
            queue,
            format: self.format,
        };
        // the plug-ins hear whether the text is shown over their schemes before they move on and
        // write their buffers (the ball and its ripples dimmed under the text); the scheme is given
        // the target's own size, in physical pixels
        let host = &mut self.host;
        run_scheme(
            &self.text_listeners,
            chrome.overlay,
            size,
            self.scale,
            |surface| host.frame(&gpu, surface, animation),
        );
        // the four symbols (the overlay's circle, the triangle, the square, the X), drawn over
        // the scheme in the same pass
        let shapes = toggle::symbols(chrome, self.scale, size, self.backdrop.srgb());
        self.backdrop.prepare(device, queue, &shapes);
    }

    fn repin_placements(&self, device: &wgpu::Device, glyph_cache: &mut GlyphCache) -> bool {
        self.placements
            .iter()
            .all(|(key, p)| glyph_cache.repin(device, key, *p) == Ok(true))
    }

    fn submit_frame(&self, device: &wgpu::Device, queue: &wgpu::Queue, target: &wgpu::TextureView) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("liminal-xiu frame"),
        });
        {
            // the background pass: cleared, the scheme drawn on it, then the symbols
            let (r, g, b) = BACKGROUND;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("the background"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(r) / 255.0,
                            g: f64::from(g) / 255.0,
                            b: f64::from(b) / 255.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.host.draw(&mut pass);
            self.backdrop.draw(&mut pass);
        }
        {
            // the text's pass, over what the background pass left
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("the shell"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.text.draw(&mut pass);
        }
        queue.submit([encoder.finish()]);
        log::debug!("the frame is submitted");
    }

    /// Draws `view` on `target` (a texture of `size`, in this painter's format), and submits it:
    /// behind it the animation as it is `animation` seconds in, or none, and over it the `chrome`:
    /// the overlay's circle (red when the shell's text is shown, else grey), and the triangle, the
    /// square and the X (green, blue and yellow while each can act where Xiu runs, else grey).
    /// Whether the text was prepared for it (false: the text prepared before was drawn again).
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        glyph_cache: &mut GlyphCache,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: &View,
        animation: Option<f64>,
        chrome: Chrome,
    ) -> bool {
        self.prepare_backdrop(device, queue, size, animation, chrome);
        let mut cache = std::mem::take(&mut self.prepared);
        // A reused instance buffer still references atlas texels. Re-pin its distinct
        // keys before either consumer can allocate in this frame.
        let unchanged =
            cache.matches(view, size, self.scale) && self.repin_placements(device, glyph_cache);
        let changed = if unchanged {
            false
        } else {
            cache.forget();
            self.last_view = None;
            cache.frame(view, size, self.scale, || {
                self.prepare(device, queue, glyph_cache, size, view)
            })
        };
        self.prepared = cache;
        self.submit_frame(device, queue, target);
        changed
    }

    /// Like [`Painter::paint`], but keys [`PrepareCache`] by a monotonic `generation` counter
    /// (such as [`xiu_core::shell::Shell::view_generation`]) and calls `view` only when the
    /// generation, surface size, scale or atlas residency requires re-preparing the text.
    /// Unchanged idle frames skip calling `view` and perform no [`View`] clones or comparisons.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_generation(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        glyph_cache: &mut GlyphCache,
        target: &wgpu::TextureView,
        size: (u32, u32),
        generation: u64,
        view: impl FnOnce() -> View,
        animation: Option<f64>,
        chrome: Chrome,
    ) -> bool {
        self.prepare_backdrop(device, queue, size, animation, chrome);
        let mut cache = std::mem::take(&mut self.prepared);
        // A reused instance buffer still references atlas texels. Re-pin its distinct
        // keys before either consumer can allocate in this frame.
        let unchanged = cache.matches_generation(generation, size, self.scale)
            && self.repin_placements(device, glyph_cache);
        let changed = if unchanged {
            false
        } else {
            cache.forget();
            let current = view();
            let ran = cache.frame_generation(generation, size, self.scale, || {
                self.prepare(device, queue, glyph_cache, size, &current)
            });
            self.last_view = Some(current);
            ran
        };
        self.prepared = cache;
        self.submit_frame(device, queue, target);
        changed
    }

    /// The boxes the last view was laid out as (for tests and logs).
    pub fn laid_out(&self) -> &[CellQuad] {
        self.drawn
            .get_or_init(|| {
                let view = self.prepared.view().or(self.last_view.as_ref());
                let (Some(view), Some((cell, margins, scale))) = (view, self.drawn_metrics) else {
                    return Vec::new();
                };
                lay_out(view, cell, margins, scale)
            })
            .as_slice()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_core::shell::{Cursor, Underline, ViewRow};

    const CELL: CellSize = CellSize {
        width: 10,
        height: 20,
    };

    fn row(text: &str, kind: LineKind) -> ViewRow {
        ViewRow {
            text: text.into(),
            kind,
        }
    }

    #[test]
    fn each_character_is_drawn_in_its_cells_and_a_wide_one_in_two() {
        let view = View {
            rows: vec![row("a 修b", LineKind::Output)],
            cursor: None,
            underlines: vec![],
        };
        let drawn = lay_out(&view, CELL, Margins::even(5), 1.0);
        // the space draws nothing: a, 修, b
        let boxes: Vec<(f32, f32, f32, f32, Option<&str>)> = drawn
            .iter()
            .map(|g| (g.left, g.top, g.width, g.height, g.grapheme.as_deref()))
            .collect();
        assert_eq!(
            boxes,
            [
                (5.0, 5.0, 10.0, 20.0, Some("a")),
                (25.0, 5.0, 20.0, 20.0, Some("修")),
                (45.0, 5.0, 10.0, 20.0, Some("b")),
            ]
        );
    }

    #[test]
    fn the_cursor_is_a_box_under_its_character_drawn_in_the_background_colour() {
        let view = View {
            rows: vec![row("x", LineKind::Banner), row("λ 修", LineKind::Input)],
            cursor: Some(Cursor {
                row: 1,
                col: 2,
                width: 2,
            }),
            underlines: vec![],
        };
        let drawn = lay_out(&view, CELL, Margins::even(0), 1.0);
        // the cursor's box comes first, so the character is drawn over it
        assert_eq!(drawn[0].grapheme, None);
        assert_eq!((drawn[0].left, drawn[0].top), (20.0, 20.0));
        assert_eq!((drawn[0].width, drawn[0].height), (20.0, 20.0));
        assert_eq!(drawn[0].color, CURSOR);
        let xiu = drawn
            .iter()
            .find(|g| g.grapheme.as_deref() == Some("修"))
            .unwrap();
        assert_eq!(xiu.color, BACKGROUND);
        let banner = drawn
            .iter()
            .find(|g| g.grapheme.as_deref() == Some("x"))
            .unwrap();
        assert_eq!(banner.color, line_colour(LineKind::Banner));
    }

    #[test]
    fn an_underline_is_a_thin_box_at_the_bottom_of_its_cells() {
        let view = View {
            rows: vec![row("λ し", LineKind::Input)],
            cursor: None,
            underlines: vec![Underline {
                row: 0,
                col: 2,
                width: 2,
            }],
        };
        let drawn = lay_out(&view, CELL, Margins::even(0), 2.0);
        assert_eq!(drawn[0].grapheme, None);
        assert_eq!((drawn[0].left, drawn[0].top), (20.0, 18.0));
        assert_eq!((drawn[0].width, drawn[0].height), (20.0, 2.0));
    }

    #[test]
    fn the_text_is_prepared_again_only_when_what_it_shows_changes() {
        let mut cache = PrepareCache::default();
        let view = View {
            rows: vec![row("λ ", LineKind::Input)],
            cursor: Some(Cursor {
                row: 0,
                col: 2,
                width: 1,
            }),
            underlines: vec![],
        };
        assert!(cache.wants(&view, (800, 600), 1.0));
        // frames for the animation alone: nothing to prepare
        for _ in 0..3 {
            assert!(!cache.wants(&view, (800, 600), 1.0));
        }
        let mut typed = view.clone();
        typed.rows[0].text.push('x');
        assert!(cache.wants(&typed, (800, 600), 1.0));
        let mut moved = typed.clone();
        moved.cursor = Some(Cursor {
            row: 0,
            col: 3,
            width: 1,
        });
        assert!(cache.wants(&moved, (800, 600), 1.0));
        assert!(cache.wants(&moved, (801, 600), 1.0));
        assert!(cache.wants(&moved, (801, 600), 1.5));
        assert!(!cache.wants(&moved, (801, 600), 1.5));
        cache.forget();
        assert!(cache.wants(&moved, (801, 600), 1.5));
    }

    #[test]
    fn a_frame_prepares_only_a_changed_text_and_tries_a_failed_one_again() {
        let mut cache = PrepareCache::default();
        let view = View {
            rows: vec![row("λ ", LineKind::Input)],
            cursor: None,
            underlines: vec![],
        };
        let runs = std::cell::Cell::new(0);
        let frame = |cache: &mut PrepareCache, fail: bool| {
            cache.frame(&view, (640, 480), 1.0, || {
                runs.set(runs.get() + 1);
                if fail {
                    Err("the atlas is full")
                } else {
                    Ok(())
                }
            })
        };
        assert!(frame(&mut cache, false));
        assert!(!frame(&mut cache, false));
        assert!(!frame(&mut cache, false));
        assert_eq!(runs.get(), 1);
        // a failed prepare is tried again at the next frame, and then no more
        cache.forget();
        assert!(frame(&mut cache, true));
        assert!(frame(&mut cache, false));
        assert!(!frame(&mut cache, false));
        assert_eq!(runs.get(), 3);
    }

    #[test]
    fn every_listener_is_told_whether_the_text_is_shown() {
        use std::sync::atomic::{AtomicU8, Ordering};
        static HEARD: AtomicU8 = AtomicU8::new(0);
        static ALSO: AtomicU8 = AtomicU8::new(0);
        let listeners: [TextShown; 2] = [
            |shown| HEARD.store(1 + u8::from(shown), Ordering::Relaxed),
            |shown| ALSO.store(1 + u8::from(shown), Ordering::Relaxed),
        ];
        tell_text_shown(&listeners, true);
        assert_eq!(
            (HEARD.load(Ordering::Relaxed), ALSO.load(Ordering::Relaxed)),
            (2, 2)
        );
        tell_text_shown(&listeners, false);
        assert_eq!(
            (HEARD.load(Ordering::Relaxed), ALSO.load(Ordering::Relaxed)),
            (1, 1)
        );
        tell_text_shown(&[], true);
    }

    #[test]
    fn a_scheme_frame_tells_the_listeners_first_then_gives_the_scheme_the_physical_size() {
        // what Painter::paint does every frame: removing the telling, telling after the scheme
        // has moved on, or giving it another size (the logical one) each fails here
        use std::sync::atomic::{AtomicU8, Ordering};
        static HEARD: AtomicU8 = AtomicU8::new(0);
        let listeners: [TextShown; 1] =
            [|shown| HEARD.store(1 + u8::from(shown), Ordering::Relaxed)];
        for (overlay, size, scale) in [
            (true, (1455, 1298), 1.25),
            (false, (1455, 1298), 1.25),
            (true, (2560, 1440), 2.0),
            (false, (1280, 720), 1.0),
        ] {
            HEARD.store(0, Ordering::Relaxed);
            let mut ran = None;
            run_scheme(&listeners, overlay, size, scale, |surface| {
                ran = Some((surface, HEARD.load(Ordering::Relaxed)));
            });
            let (surface, heard) = ran.expect("the scheme runs every frame");
            assert_eq!(
                heard,
                1 + u8::from(overlay),
                "told before the scheme moved on"
            );
            assert_eq!(surface, xiu_scheme::Viewport { size, scale });
        }
    }

    #[test]
    fn a_scheme_is_given_xius_own_colours() {
        let t = theme();
        assert_eq!(t.background, [0, 0, 0]);
        assert_eq!(t.text, [196, 196, 196]);
        assert_eq!(t.accent, [126, 200, 255]);
    }

    #[test]
    fn each_kind_of_line_has_its_own_colour() {
        let kinds = [
            LineKind::Banner,
            LineKind::Input,
            LineKind::Output,
            LineKind::Error,
        ];
        for (i, a) in kinds.iter().enumerate() {
            assert_ne!(line_colour(*a), BACKGROUND);
            for b in &kinds[i + 1..] {
                assert_ne!(line_colour(*a), line_colour(*b), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn resolve_frame_glyph_deduplicates_ascii_and_reuses_non_ascii_map() {
        let fake_placement = |id: u32| Placement {
            kind: xiu_glyphs::Kind::Mask,
            page: 0,
            origin: [id, 0],
            size: [10, 20],
            left: 0,
            top: 0,
        };
        let mut ascii: [Option<Resolved>; 128] = [None; 128];
        let mut non_ascii: HashMap<Box<str>, FrameEntry> = HashMap::new();
        let mut resolves = 0u32;
        let alphabet: Vec<String> = (0x21u8..=0x60u8)
            .map(|b| char::from(b).to_string())
            .collect();
        assert_eq!(alphabet.len(), 64);

        for i in 0..(200 * 60) {
            let g = &alphabet[i % 64];
            let res = resolve_frame_glyph(&mut ascii, &mut non_ascii, g, 1, || {
                resolves += 1;
                Resolved::Placed(fake_placement(u32::from(g.as_bytes()[0])))
            });
            assert_eq!(
                res,
                Resolved::Placed(fake_placement(u32::from(g.as_bytes()[0])))
            );
        }
        assert!(resolves <= 64);
        assert_eq!(resolves, 64);
        assert!(non_ascii.is_empty());

        // Non-ASCII and control glyphs share the reusable map keyed by (grapheme, width).
        let mut non_ascii_resolves = 0u32;
        for _ in 0..50 {
            let r1 = resolve_frame_glyph(&mut ascii, &mut non_ascii, "修", 2, || {
                non_ascii_resolves += 1;
                Resolved::Placed(fake_placement(1000))
            });
            let r2 = resolve_frame_glyph(&mut ascii, &mut non_ascii, "λ", 1, || {
                non_ascii_resolves += 1;
                Resolved::Placed(fake_placement(1001))
            });
            let r3 = resolve_frame_glyph(&mut ascii, &mut non_ascii, "\x07", 1, || {
                non_ascii_resolves += 1;
                Resolved::Placed(fake_placement(1002))
            });
            assert_eq!(r1, Resolved::Placed(fake_placement(1000)));
            assert_eq!(r2, Resolved::Placed(fake_placement(1001)));
            assert_eq!(r3, Resolved::Placed(fake_placement(1002)));
        }
        assert_eq!(non_ascii_resolves, 3);
        let cap = non_ascii.capacity();
        assert!(cap >= 3);
        non_ascii.clear();
        assert_eq!(non_ascii.capacity(), cap);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn prepare_resolves_each_distinct_glyph_once_on_a_200x60_ascii_view() {
        use crate::glyphs::MissingBoxes;
        use std::{cell::Cell, rc::Rc};
        use xiu_core::controls::Host as ChromeHost;

        struct CountingSource {
            inner: MissingBoxes,
            source_calls: Rc<Cell<usize>>,
            rasterize_calls: Rc<Cell<usize>>,
        }

        impl GlyphSource for CountingSource {
            fn cell(&self) -> CellSize {
                self.inner.cell()
            }
            fn set_scale(&mut self, scale: f64) {
                self.inner.set_scale(scale);
            }
            fn rasterize(&mut self, grapheme: &str, width: u16, height: u16) -> Vec<u8> {
                self.rasterize_calls.set(self.rasterize_calls.get() + 1);
                self.inner.rasterize(grapheme, width, height)
            }
            fn source(&mut self, grapheme: &str) -> [u8; 32] {
                self.source_calls.set(self.source_calls.get() + 1);
                self.inner.source(grapheme)
            }
            fn describe(&self) -> String {
                "counting test source".into()
            }
        }

        let Some(xiu_draw::HeadlessDevice { device, queue, .. }) = xiu_draw::headless_device()
        else {
            return;
        };
        let source_calls = Rc::new(Cell::new(0));
        let rasterize_calls = Rc::new(Cell::new(0));
        let source = Box::new(CountingSource {
            inner: MissingBoxes::new(1.0),
            source_calls: source_calls.clone(),
            rasterize_calls: rasterize_calls.clone(),
        });
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut cache = GlyphCache::for_renderer(&device, &queue);
        let mut painter = Painter::new(&device, &queue, &cache, format, source, 1.0);

        let cell = painter.cell();
        let margins = painter.margins();
        let size = (
            margins.left + 200 * cell.width + margins.right,
            margins.top + 60 * cell.height + margins.bottom,
        );
        assert_eq!(painter.grid(size), (200, 60));

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("xiu prepare dedup test target"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());

        let alphabet: Vec<u8> = (0x21u8..=0x60u8).collect();
        assert_eq!(alphabet.len(), 64);
        let mut rows = Vec::with_capacity(60);
        for r in 0..60 {
            let mut text = String::with_capacity(200);
            for c in 0..200 {
                text.push(char::from(alphabet[(r * 200 + c) % 64]));
            }
            rows.push(ViewRow {
                text,
                kind: LineKind::Output,
            });
        }
        let view = View {
            rows,
            cursor: None,
            underlines: Vec::new(),
        };
        let chrome = Chrome::at_start(true, ChromeHost::Native);

        // Cold 200x60 frame: 12,000 visible cells over 64 distinct printable ASCII characters.
        cache.begin_frame();
        assert!(painter.paint(
            &device,
            &queue,
            &mut cache,
            &target_view,
            size,
            &view,
            None,
            chrome,
        ));
        assert!(
            source_calls.get() <= 64,
            "expected <= 64 source() calls, got {}",
            source_calls.get()
        );
        assert_eq!(source_calls.get(), 64);
        assert!(
            painter.cache_lookups <= 64,
            "expected <= 64 cache lookups, got {}",
            painter.cache_lookups
        );
        assert_eq!(painter.cache_lookups, 64);
        assert_eq!(rasterize_calls.get(), 64);
        assert_eq!(painter.placements.len(), 64);
        assert!(
            painter.drawn.get().is_none(),
            "hot prepare path must not eagerly build CellQuad / Box<str> entries"
        );

        // Warm changed frame (1 character edited within the same 64-char alphabet):
        // still <= 64 source() calls and <= 64 cache lookups, with 0 rasterizations.
        let mut edited = view.clone();
        edited.rows[0].text.replace_range(..1, "\"");
        source_calls.set(0);
        rasterize_calls.set(0);
        cache.begin_frame();
        assert!(painter.paint(
            &device,
            &queue,
            &mut cache,
            &target_view,
            size,
            &edited,
            None,
            chrome,
        ));
        assert!(source_calls.get() <= 64);
        assert_eq!(source_calls.get(), 64);
        assert!(painter.cache_lookups <= 64);
        assert_eq!(painter.cache_lookups, 64);
        assert_eq!(rasterize_calls.get(), 0);
        assert!(painter.drawn.get().is_none());

        // `laid_out()` lazily matches `lay_out()` exactly.
        let expected = lay_out(&edited, cell, margins, painter.scale());
        let actual = painter.laid_out();
        assert_eq!(actual.len(), 12_000);
        let project = |q: &CellQuad| {
            (
                q.grapheme.as_deref().map(str::to_owned),
                q.left,
                q.top,
                q.width,
                q.height,
                q.color,
            )
        };
        assert!(
            actual.len() == expected.len()
                && actual
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| project(a) == project(b))
        );

        // Non-ASCII repeated graphemes also resolve once per distinct (grapheme, width).
        let unicode_view = View {
            rows: vec![row(&"修λ".repeat(20), LineKind::Input); 10],
            cursor: None,
            underlines: Vec::new(),
        };
        source_calls.set(0);
        cache.begin_frame();
        assert!(painter.paint(
            &device,
            &queue,
            &mut cache,
            &target_view,
            size,
            &unicode_view,
            None,
            chrome,
        ));
        assert_eq!(source_calls.get(), 2);
        assert_eq!(painter.cache_lookups, 2);
        assert!(painter.frame_glyphs.capacity() >= 2);
    }

    #[test]
    fn generation_keyed_prepare_cache_skips_view_clones_and_compares_on_idle_frames() {
        use xiu_core::shell::{Key, Platform, Shell, ShellInfo};

        let mut shell = Shell::new(ShellInfo {
            version: "0.23.4".into(),
            renderer: "Vulkan".into(),
            adapter: "test".into(),
            account: "tester".into(),
            platform: Platform::Native,
        });
        shell.set_overlay(true);
        shell.resize(200, 60);

        let mut cache = PrepareCache::default();
        let mut view_builds = 0usize;

        // First frame prepares once without cloning or comparing a View inside PrepareCache.
        let ran = cache.frame_generation(
            shell.view_generation(),
            (1600, 1200),
            1.0,
            || -> Result<(), &'static str> {
                view_builds += 1;
                let _view = shell.view();
                Ok(())
            },
        );
        assert!(ran);
        assert_eq!(view_builds, 1);
        assert_eq!(cache.view_clones(), 0);
        assert_eq!(cache.view_compares(), 0);

        // Unchanged idle frames: zero View builds, zero View clones, zero string compares.
        for _ in 0..10 {
            let ran = cache.frame_generation(
                shell.view_generation(),
                (1600, 1200),
                1.0,
                || -> Result<(), &'static str> {
                    view_builds += 1;
                    let _view = shell.view();
                    Ok(())
                },
            );
            assert!(!ran);
        }
        assert_eq!(view_builds, 1);
        assert_eq!(cache.view_clones(), 0);
        assert_eq!(cache.view_compares(), 0);

        // Mutating the shell bumps view_generation and triggers exactly one prepare.
        shell.key(Key::Text("x".into()));
        let ran = cache.frame_generation(
            shell.view_generation(),
            (1600, 1200),
            1.0,
            || -> Result<(), &'static str> {
                view_builds += 1;
                let _view = shell.view();
                Ok(())
            },
        );
        assert!(ran);
        assert_eq!(view_builds, 2);
        assert_eq!(cache.view_clones(), 0);
        assert_eq!(cache.view_compares(), 0);

        // Size change, scale change, forget(), and failed prepare retry all work cleanly.
        assert!(cache.wants_generation(shell.view_generation(), (1601, 1200), 1.0));
        assert!(cache.wants_generation(shell.view_generation(), (1601, 1200), 1.5));
        assert!(!cache.wants_generation(shell.view_generation(), (1601, 1200), 1.5));
        cache.forget();
        let failed = cache.frame_generation(
            shell.view_generation(),
            (1601, 1200),
            1.5,
            || -> Result<(), &'static str> {
                view_builds += 1;
                Err("atlas full")
            },
        );
        assert!(failed);
        let retried = cache.frame_generation(
            shell.view_generation(),
            (1601, 1200),
            1.5,
            || -> Result<(), &'static str> {
                view_builds += 1;
                Ok(())
            },
        );
        assert!(retried);
        assert!(!cache.wants_generation(shell.view_generation(), (1601, 1200), 1.5));
        assert_eq!(view_builds, 4);
        assert_eq!(cache.view_clones(), 0);
        assert_eq!(cache.view_compares(), 0);

        // Switching to View-based wants() clones once on miss and zero times on idle hits.
        let view = shell.view();
        assert!(cache.wants(&view, (1601, 1200), 1.5));
        assert_eq!(cache.view_clones(), 1);
        assert!(!cache.wants(&view, (1601, 1200), 1.5));
        assert_eq!(cache.view_clones(), 1);
        assert_eq!(cache.view_compares(), 1);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn paint_generation_skips_view_build_and_clones_on_idle_frames() {
        use crate::glyphs::MissingBoxes;
        use xiu_core::controls::Host as ChromeHost;
        use xiu_core::shell::{Key, Platform, Shell, ShellInfo};

        let Some(xiu_draw::HeadlessDevice { device, queue, .. }) = xiu_draw::headless_device()
        else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut cache = GlyphCache::for_renderer(&device, &queue);
        let source = Box::new(MissingBoxes::new(1.0));
        let mut painter = Painter::new(&device, &queue, &cache, format, source, 1.0);
        let size = (640, 480);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("xiu paint_generation idle test target"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let chrome = Chrome::at_start(true, ChromeHost::Native);

        let (cols, rows) = painter.grid(size);
        let mut shell = Shell::new(ShellInfo {
            version: "0.23.4".into(),
            renderer: "Vulkan".into(),
            adapter: "test".into(),
            account: "tester".into(),
            platform: Platform::Native,
        });
        shell.set_overlay(true);
        shell.resize(cols, rows);

        let mut view_builds = 0usize;
        cache.begin_frame();
        assert!(painter.paint_generation(
            &device,
            &queue,
            &mut cache,
            &target_view,
            size,
            shell.view_generation(),
            || {
                view_builds += 1;
                shell.view()
            },
            None,
            chrome,
        ));
        assert_eq!(view_builds, 1);
        assert_eq!(painter.prepared.view_clones(), 0);
        assert_eq!(painter.prepared.view_compares(), 0);

        // Five unchanged idle frames: view closure never runs, zero View clones or compares.
        for _ in 0..5 {
            cache.begin_frame();
            assert!(!painter.paint_generation(
                &device,
                &queue,
                &mut cache,
                &target_view,
                size,
                shell.view_generation(),
                || {
                    view_builds += 1;
                    shell.view()
                },
                None,
                chrome,
            ));
        }
        assert_eq!(view_builds, 1);
        assert_eq!(painter.prepared.view_clones(), 0);
        assert_eq!(painter.prepared.view_compares(), 0);

        // Lazy laid_out() still matches lay_out() on the moved View.
        let expected = lay_out(
            &shell.view(),
            painter.cell(),
            painter.margins(),
            painter.scale(),
        );
        assert_eq!(painter.laid_out().len(), expected.len());

        // Typing bumps generation and prepares once more, still with zero View clones.
        shell.key(Key::Text("hi".into()));
        cache.begin_frame();
        assert!(painter.paint_generation(
            &device,
            &queue,
            &mut cache,
            &target_view,
            size,
            shell.view_generation(),
            || {
                view_builds += 1;
                shell.view()
            },
            None,
            chrome,
        ));
        assert_eq!(view_builds, 2);
        assert_eq!(painter.prepared.view_clones(), 0);
        assert_eq!(painter.prepared.view_compares(), 0);

        // On the legacy View-based paint() path, an idle frame does 0 new clones and 1 compare
        // (eliminating the previous double View::eq check).
        let view = shell.view();
        cache.begin_frame();
        assert!(painter.paint(
            &device,
            &queue,
            &mut cache,
            &target_view,
            size,
            &view,
            None,
            chrome,
        ));
        let clones_after_first = painter.prepared.view_clones();
        let compares_after_first = painter.prepared.view_compares();
        cache.begin_frame();
        assert!(!painter.paint(
            &device,
            &queue,
            &mut cache,
            &target_view,
            size,
            &view,
            None,
            chrome,
        ));
        assert_eq!(painter.prepared.view_clones(), clones_after_first);
        assert_eq!(painter.prepared.view_compares(), compares_after_first + 1);
    }
}
