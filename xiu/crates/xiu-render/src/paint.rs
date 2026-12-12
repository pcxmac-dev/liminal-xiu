//! Retained console rows, scheme, depth-tested panel and optional post-pass.
//! Window symbols, flash and menus stay in surface coordinates above the page.
//! Terminal and page glyphs share one atlas for the entire frame.

use std::collections::HashMap;
use xiu_core::controls::Chrome;
use xiu_core::grid::{CellSize, Margins, grid_size, margins};
use xiu_core::shell::{LineKind, View};
#[cfg(test)]
use xiu_draw::text::Text;
use xiu_draw::text::{Layer, Quad, RowClear, RowText};
use xiu_glyphs::{CacheError, GlyphCache, GlyphKey, Placement};
use xiu_scheme::{Gpu, Host, Registry, SEED, Theme};
use xiu_term::Term;

use crate::backdrop::Backdrop;
#[cfg(test)]
use crate::cells::prepare_cells;
use crate::cells::{CellInstance, CellLayers, CellLook, Grid};
use crate::console::{Console, Painted, PanelPass, Repaint, row_band, view_damage};
use crate::glyphs::{Face, GlyphSource, bitmap_for, key_for, strike};
use crate::view_term::ViewTerm;
use crate::viewport::{Row, RowCache, TermExtras, Viewport};
use crate::{scene, toggle};
use xiu_core::scene::{Camera, Grid as HitGrid, Pose};

#[path = "chrome.rs"]
pub mod chrome;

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

/// Either source presented by the window, browser or offscreen snapshot.
#[derive(Clone, Copy)]
pub enum PaintInput<'a> {
    View(&'a View),
    Term(&'a Term, CellLook),
}

impl<'a> From<&'a View> for PaintInput<'a> {
    fn from(view: &'a View) -> Self {
        Self::View(view)
    }
}

/// A console repaint recorded for this frame. All glyphs, row instances and damage
/// are renderer-owned. Consume it before preparing another frame on this painter.
#[must_use]
pub struct Prepared {
    camera: Camera,
    grid: HitGrid,
    flat: bool,
    console: Option<wgpu::CommandBuffer>,
    changed: bool,
    painted: Option<Painted>,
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

    #[cfg(test)]
    pub(crate) fn view_clones(&self) -> usize {
        self.view_clones.get()
    }

    #[cfg(test)]
    pub(crate) fn view_compares(&self) -> usize {
        self.view_compares.get()
    }

    /// A frame's text: `prepare` runs only when the text must be prepared, and when it fails the
    /// next frame tries again. Returns whether it ran.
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

/// Per-frame resolution for one grapheme and face, at either terminal cell width.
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

/// Resolves each distinct (grapheme, face, width) once across all layers. Each face has
/// a direct table for printable narrow ASCII and a reusable map for the other cells.
fn resolve_frame_glyph(
    ascii: &mut [[Option<Resolved>; 128]; 4],
    non_ascii: &mut [HashMap<Box<str>, FrameEntry>; 4],
    grapheme: &str,
    width: usize,
    face: Face,
    resolve: impl FnOnce() -> Resolved,
) -> Resolved {
    let ascii = &mut ascii[face as usize];
    let non_ascii = &mut non_ascii[face as usize];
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

/// Placements live for a single submission. Both the ASCII table and the other
/// grapheme map span every changed row and all three layers of that submission.
struct GlyphFrame<'a> {
    raster: Raster,
    device: &'a wgpu::Device,
    cache: &'a mut GlyphCache,
    source: &'a mut dyn GlyphSource,
    strike: xiu_glyphs::Strike,
    ascii: [[Option<Resolved>; 128]; 4],
    non_ascii: &'a mut [HashMap<Box<str>, FrameEntry>; 4],
    cluster: String,
    skipped: usize,
    full: usize,
    #[cfg(test)]
    lookups: usize,
}

impl GlyphFrame<'_> {
    fn resolve(
        &mut self,
        term: &Term,
        row: Option<Row>,
        preedit: &str,
        instances: &[CellInstance],
    ) -> Vec<Quad> {
        let mut quads = Vec::with_capacity(instances.len());
        for instance in instances {
            let placement = if let Some(glyph) = instance.glyph {
                let grapheme = glyph.visible_text(term, row, preedit, &mut self.cluster);
                let cell_px = self.raster.glyph_size(instance.rect);
                let resolved = resolve_frame_glyph(
                    &mut self.ascii,
                    self.non_ascii,
                    grapheme,
                    glyph.width,
                    glyph.face,
                    || {
                        let key = key_for(self.source, self.strike, grapheme, cell_px, glyph.face);
                        #[cfg(test)]
                        {
                            self.lookups += 1;
                        }
                        match self.cache.get(self.device, &key, &mut |k: &GlyphKey| {
                            bitmap_for(self.source, grapheme, k, glyph.face)
                        }) {
                            Ok(p) => Resolved::Placed(p),
                            Err(CacheError::Full) => Resolved::Full,
                            Err(_) => Resolved::Skipped,
                        }
                    },
                );
                match resolved {
                    Resolved::Placed(p) => Some(p),
                    Resolved::Full => {
                        self.full += 1;
                        continue;
                    }
                    Resolved::Skipped => {
                        self.skipped += 1;
                        continue;
                    }
                }
            } else {
                None
            };
            quads.push(Quad {
                rect: self.raster.rect(instance.rect),
                tint: instance.tint,
                placement,
            });
        }
        quads
    }
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct RecordedFrame {
    pub(crate) passes: Vec<&'static str>,
    pub(crate) draws: usize,
    pub(crate) mip_passes: usize,
    pub(crate) unresolved: (usize, usize),
    pub(crate) lookups: usize,
    pub(crate) presented: Option<(Camera, HitGrid)>,
    pub(crate) row_uploads: usize,
    pub(crate) uniform_writes: usize,
    pub(crate) symbol_uploads: usize,
    pub(crate) glyph_size: Option<[u16; 2]>,
}

#[cfg(test)]
#[derive(Default, PartialEq, Eq)]
pub(crate) enum TestPath {
    #[default]
    Console,
    Direct,
    Background,
}

/// Map absolute edges, including scissor edges, exactly once. Rounding a
/// repeated width instead would accumulate gaps across the grid.
#[derive(Clone, Copy)]
struct Raster {
    size: (u32, u32),
    surface_height: u32,
    x: f64,
    y: f64,
}

impl Raster {
    fn new(surface: (u32, u32), size: (u32, u32)) -> Self {
        Self {
            size,
            surface_height: surface.1,
            x: f64::from(size.0) / f64::from(surface.0),
            y: f64::from(size.1) / f64::from(surface.1),
        }
    }

    fn rect(self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        if self.x == 1. && self.y == 1. {
            return [x, y, w, h];
        }
        let horizontal = |p| (f64::from(p) * self.x).round() as f32;
        let vertical = |p| (f64::from(p) * self.y).round() as f32;
        let (left, top) = (horizontal(x), vertical(y));
        [left, top, horizontal(x + w) - left, vertical(y + h) - top]
    }

    fn band(self, band: std::ops::Range<u32>) -> std::ops::Range<u32> {
        let edge = |y| (f64::from(y) * self.y).round() as u32;
        edge(band.start)..edge(band.end)
    }

    fn glyph_ratio(self) -> f64 {
        // A receding grid can be much smaller than the minimum font size.
        // Keep native ink in that case and shrink the destination rectangles.
        self.x.max(self.y).max(1.)
    }

    fn glyph_size(self, [_, _, w, h]: [f32; 4]) -> [u16; 2] {
        [w, h].map(|v| (f64::from(v) * self.glyph_ratio()).ceil() as u16)
    }
}

struct Depth {
    size: (u32, u32),
    view: wgpu::TextureView,
}

impl Depth {
    fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scene depth"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: scene::depth_state().format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Self {
            size,
            view: texture.create_view(&Default::default()),
        }
    }
}

/// Persistent row buffers, console texture and panel for one target format.
pub struct Painter {
    glyphs: Box<dyn GlyphSource>,
    widget_layers: Option<[xiu_draw::text::Text; 2]>,
    frame_glyphs: [HashMap<Box<str>, FrameEntry>; 4],
    back: RowText,
    text: RowText,
    front: RowText,
    clear: RowClear,
    console: Option<Console>,
    panel: PanelPass,
    scene: scene::PanelPass,
    depth: Option<Depth>,
    pose: Pose,
    refresh: bool,
    anisotropy: u16,
    max_side: u32,
    pub(crate) submitted: Option<(Camera, HitGrid)>,
    symbols: Option<(Chrome, (u32, u32), f64)>,
    pub(crate) defer_symbols: bool,
    #[cfg(test)]
    pub(crate) force_nearest: bool,
    #[cfg(test)]
    pub(crate) depth_probe: Option<wgpu::RenderPipeline>,
    layers: CellLayers,
    history: RowCache,
    scrollbar: Option<xiu_core::menu::Rect>,
    /// Taken temporarily when lending its Term to paint_term.
    view_term: Option<Box<ViewTerm>>,
    view_generation: Option<(u64, (usize, usize))>,
    format: wgpu::TextureFormat,
    scale: f64,
    /// The scheme drawn behind the text, run by its host: none until the app gives the painter its
    /// schemes ([`Painter::set_schemes`]).
    host: Host,
    /// Xiu's own shapes over the scheme: the four symbols ([`toggle::symbols`]).
    backdrop: Backdrop,
    /// Told before every frame whether the shell's text is shown (0.22.6): none until the app
    /// hands them over with its schemes ([`Painter::set_schemes`]).
    text_listeners: Vec<TextShown>,
    painted: Option<Painted>,
    warned_full: bool,
    #[cfg(test)]
    pub(crate) recorded: RecordedFrame,
    #[cfg(test)]
    pub(crate) path: TestPath,
    #[cfg(test)]
    direct: Option<[Text; 3]>,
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
        log::info!("glyphs from {}", glyphs.describe());
        Painter {
            glyphs,
            widget_layers: None,
            frame_glyphs: Default::default(),
            back: RowText::new(device, cache, format, Layer::Back),
            text: RowText::new(device, cache, format, Layer::Text),
            front: RowText::new(device, cache, format, Layer::Front),
            console: None,
            clear: RowClear::new(device, format),
            panel: PanelPass::new(device, format),
            scene: scene::PanelPass::default(),
            depth: None,
            pose: Pose::FLAT,
            refresh: true,
            anisotropy: 1,
            max_side: device.limits().max_texture_dimension_2d,
            submitted: None,
            symbols: None,
            defer_symbols: false,
            #[cfg(test)]
            force_nearest: false,
            #[cfg(test)]
            depth_probe: None,
            layers: CellLayers::default(),
            history: RowCache::default(),
            scrollbar: None,
            view_term: Some(Box::default()),
            view_generation: None,
            format,
            scale,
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
            painted: None,
            warned_full: false,
            #[cfg(test)]
            recorded: Default::default(),
            #[cfg(test)]
            path: Default::default(),
            #[cfg(test)]
            direct: None,
        }
    }

    pub(crate) fn set_anisotropy(&mut self, cap: u16) {
        self.anisotropy = cap;
    }

    pub(crate) fn set_scene(&mut self, pose: Pose, refresh: bool) {
        self.pose = pose;
        self.refresh = refresh;
    }

    pub(crate) fn set_post_pass(&mut self, post: Option<Box<dyn scene::PostPass>>) {
        self.scene.set_post_pass(post);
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
        self.painted = None;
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

    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &mut GlyphCache,
        raster: Raster,
        term: &Term,
        look: CellLook,
        repaint: &Repaint,
        view: Viewport,
    ) -> bool {
        let grid = Grid {
            cell: self.cell(),
            margins: self.margins(),
            scale: self.scale,
            srgb: self.format.is_srgb(),
        };
        let size = raster.size;
        let ink_scale = self.scale * raster.glyph_ratio();
        if ink_scale != self.scale {
            self.glyphs.set_scale(ink_scale);
        }
        self.glyphs.prepare_cells(term.cols() * term.rows());
        self.frame_glyphs.iter_mut().for_each(HashMap::clear);
        let mut glyphs = GlyphFrame {
            raster,
            device,
            cache,
            strike: strike(self.glyphs.as_ref(), ink_scale),
            source: self.glyphs.as_mut(),
            ascii: [[None; 128]; 4],
            non_ascii: &mut self.frame_glyphs,
            cluster: String::new(),
            skipped: 0,
            full: 0,
            #[cfg(test)]
            lookups: 0,
        };
        #[cfg(test)]
        if self.path == TestPath::Direct {
            // R2's whole-screen layout and straight-alpha draw directly onto the target.
            prepare_cells(
                term,
                look,
                grid.cell,
                grid.margins,
                grid.scale,
                grid.srgb,
                &mut self.layers,
            );
            let layers = self.direct.get_or_insert_with(|| {
                std::array::from_fn(|_| Text::new(device, glyphs.cache, self.format))
            });
            for (text, instances) in
                layers
                    .iter_mut()
                    .zip([&self.layers.back, &self.layers.text, &self.layers.front])
            {
                let quads = glyphs.resolve(term, None, "", instances);
                text.upload_terminal(device, queue, glyphs.cache, size, quads);
            }
            return glyphs.skipped == 0;
        }

        let mut updates: [Vec<_>; 3] = Default::default();
        let mut cluster = String::new();
        for row in repaint.rows(term.rows()) {
            let source = self.history.visible(term, look.identity, view, row);
            grid.prepare(
                term,
                row,
                look,
                view,
                source,
                &mut cluster,
                &mut self.layers,
            );
            for (rows, instances) in
                updates
                    .iter_mut()
                    .zip([&self.layers.back, &self.layers.text, &self.layers.front])
            {
                rows.push((
                    row,
                    glyphs.resolve(term, Some(source), view.extras.preedit, instances),
                ));
            }
        }
        for (text, rows) in [&mut self.back, &mut self.text, &mut self.front]
            .into_iter()
            .zip(updates)
        {
            #[cfg(test)]
            {
                self.recorded.row_uploads += rows.len();
                if self.recorded.glyph_size.is_none() {
                    self.recorded.glyph_size = rows
                        .iter()
                        .flat_map(|(_, q)| q)
                        .find_map(|q| q.placement.map(|p| p.size));
                }
            }
            text.upload_rows(device, queue, glyphs.cache, size, term.rows(), rows);
        }
        let (full, skipped) = (glyphs.full, glyphs.skipped);
        #[cfg(test)]
        {
            self.recorded.lookups = glyphs.lookups;
            self.recorded.unresolved = (full, skipped);
        }
        // The public layout and all chrome always use the original strike.
        if ink_scale != self.scale {
            self.glyphs.set_scale(self.scale);
        }
        if full > 0 && !self.warned_full {
            log::warn!("terminal atlas capacity exceeded, skipped {full} cells");
            self.warned_full = true;
        }
        if skipped > 0 {
            log::warn!("{skipped} glyphs could not be placed; retrying next frame");
        }
        skipped == 0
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
        let key = (chrome, size, self.scale);
        if self.symbols != Some(key) {
            self.symbols = Some(key);
            let shapes = toggle::symbols(chrome, self.scale, size, self.backdrop.srgb());
            self.backdrop.prepare(device, queue, &shapes);
            #[cfg(test)]
            {
                self.recorded.symbol_uploads += 1;
            }
        }
    }

    fn draw_symbols(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let mut pass = colour_pass(encoder, "window symbols", target, wgpu::LoadOp::Load);
        self.backdrop.draw(&mut pass);
    }

    /// A page submits its own commands between the panel and window chrome.
    #[cfg(feature = "page")]
    pub(crate) fn symbols_after_page(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
    ) {
        let mut encoder = device.create_command_encoder(&Default::default());
        self.draw_symbols(&mut encoder, target);
        queue.submit([encoder.finish()]);
    }

    fn submit_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        prepared: Prepared,
    ) {
        if prepared.changed {
            self.painted = prepared.painted;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("liminal-xiu frame"),
        });
        self.submitted = Some((prepared.camera, prepared.grid));
        #[cfg(test)]
        {
            self.recorded.presented = self.submitted;
            if prepared.console.is_some() {
                self.recorded.passes.push("console");
            }
        }
        let console = self.console.as_mut().unwrap();
        if prepared.changed {
            console.mips_valid = false;
        }
        let flat = prepared.flat;
        #[cfg(test)]
        let flat = flat || self.force_nearest;
        if !flat {
            // A flat repaint can leave stale levels even on a damage-free turn.
            let _count = self.panel.encode_mips(&mut encoder, console);
            #[cfg(test)]
            {
                self.recorded.mip_passes = _count;
            }
        }
        {
            // Clear the surface and draw only the scheme behind the scene.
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
        }
        #[cfg(test)]
        {
            self.recorded.passes.push("background");
            if self.path != TestPath::Console {
                if self.path == TestPath::Direct {
                    let mut pass =
                        colour_pass(&mut encoder, "R2 direct cells", target, wgpu::LoadOp::Load);
                    for layer in self.direct.as_ref().unwrap() {
                        layer.draw(&mut pass);
                    }
                }
                self.draw_symbols(&mut encoder, target);
                queue.submit([encoder.finish()]);
                return;
            }
        }
        let _wrote = self.panel.update(queue, &prepared.camera);
        #[cfg(test)]
        {
            self.recorded.uniform_writes = usize::from(_wrote);
        }
        self.draw_panel(&mut encoder, target, flat);
        if !self.defer_symbols {
            self.draw_symbols(&mut encoder, target);
        }
        queue.submit(prepared.console.into_iter().chain([encoder.finish()]));
        log::debug!("the frame is submitted");
    }

    fn record_console(
        &mut self,
        device: &wgpu::Device,
        repaint: &Repaint,
        rows: usize,
        raster: Raster,
    ) -> Option<wgpu::CommandBuffer> {
        if *repaint == Repaint::None {
            return None;
        }
        #[cfg(test)]
        if self.path != TestPath::Console {
            return None;
        }
        let console = self.console.as_ref().unwrap();
        let size = (console.texture.width(), console.texture.height());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("prepared terminal rows"),
        });
        {
            let partial = matches!(repaint, Repaint::Rows(_));
            let load = if partial {
                wgpu::LoadOp::Load
            } else {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            };
            let mut pass = colour_pass(&mut encoder, "console rows", &console.view, load);
            let top = self.margins().top;
            let cell_height = self.cell().height;
            for r in repaint.rows(rows) {
                let band = raster.band(row_band(r, top, cell_height, raster.surface_height));
                if band.is_empty() {
                    continue;
                }
                if partial {
                    pass.set_scissor_rect(0, band.start, size.0, band.end - band.start);
                    self.clear.draw(&mut pass);
                }
                let _calls = self.back.draw_row(&mut pass, r)
                    + self.text.draw_row(&mut pass, r)
                    + self.front.draw_row(&mut pass, r);
                #[cfg(test)]
                {
                    self.recorded.draws += _calls + usize::from(partial);
                }
            }
        }
        Some(encoder.finish())
    }

    fn draw_panel(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        flat: bool,
    ) {
        self.scene.record(encoder, target, |encoder, target| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("console panel"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth.as_ref().unwrap().view,
                    depth_ops: Some(scene::DEPTH_OPS),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            #[cfg(test)]
            if let Some(probe) = &self.depth_probe {
                pass.set_pipeline(probe);
                pass.draw(0..4, 0..1);
            }
            let console = self.console.as_ref().unwrap();
            self.panel.draw(&mut pass, console, flat);
        });
        #[cfg(test)]
        self.recorded.passes.push("panel");
    }

    /// Draws `view` on `target` (a texture of `size`, in this painter's format), and submits it:
    /// behind it the animation as it is `animation` seconds in, or none, and over it the `chrome`:
    /// the overlay's circle (red when the shell's text is shown, else grey), and the triangle, the
    /// square and the X (green, blue and yellow while each can act where Xiu runs, else grey).
    /// Whether the text was prepared for it (false: the text prepared before was drawn again).
    #[allow(clippy::too_many_arguments)]
    pub fn paint<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        glyph_cache: &mut GlyphCache,
        target: &wgpu::TextureView,
        size: (u32, u32),
        input: impl Into<PaintInput<'a>>,
        animation: Option<f64>,
        chrome: Chrome,
    ) -> bool {
        match input.into() {
            PaintInput::View(view) => {
                let (cols, rows) = self.grid(size);
                let mut adapter = self.view_term.take().unwrap();
                adapter.lay(view, cols, rows);
                self.view_generation = None;
                let changed = self.paint_term(
                    device,
                    queue,
                    glyph_cache,
                    target,
                    size,
                    adapter.term(),
                    CellLook::LINE_SHELL,
                    animation,
                    chrome,
                );
                self.view_term = Some(adapter);
                changed
            }
            PaintInput::Term(term, look) => self.paint_term(
                device,
                queue,
                glyph_cache,
                target,
                size,
                term,
                look,
                animation,
                chrome,
            ),
        }
    }

    /// Repaint damaged rows, then composite the persistent console over the backdrop.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_term(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        glyph_cache: &mut GlyphCache,
        target: &wgpu::TextureView,
        size: (u32, u32),
        term: &Term,
        look: CellLook,
        animation: Option<f64>,
        chrome: Chrome,
    ) -> bool {
        let prepared = self.prepare_term(device, queue, glyph_cache, size, term, look);
        let changed = prepared.changed;
        self.paint_prepared(device, queue, target, size, prepared, animation, chrome);
        changed
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_prepared(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        size: (u32, u32),
        prepared: Prepared,
        animation: Option<f64>,
        chrome: Chrome,
    ) {
        self.prepare_backdrop(device, queue, size, animation, chrome);
        self.submit_frame(device, queue, target, prepared);
    }

    pub(crate) fn prepare_term(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        glyph_cache: &mut GlyphCache,
        size: (u32, u32),
        term: &Term,
        look: CellLook,
    ) -> Prepared {
        self.prepare_viewport(
            device,
            queue,
            glyph_cache,
            size,
            term,
            look,
            &TermExtras::default(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_viewport(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        glyph_cache: &mut GlyphCache,
        size: (u32, u32),
        term: &Term,
        look: CellLook,
        extras: &TermExtras,
    ) -> Prepared {
        let camera = Camera::new(size, self.pose).expect("nonzero configured surface");
        let flat = self.pose == Pose::FLAT;
        let grid = HitGrid {
            cell: self.cell(),
            margins: self.margins(),
            cols: term.cols(),
            rows: term.rows(),
        };
        let resized = self.depth.as_ref().is_none_or(|d| d.size != size);
        if resized {
            self.depth = Some(Depth::new(device, size));
        }
        let current = self
            .console
            .as_ref()
            .map(|c| (c.texture.width(), c.texture.height()));
        let desired = if flat {
            size
        } else if resized || self.refresh {
            scene::raster_size(&camera, self.max_side).unwrap_or(size)
        } else {
            current.unwrap_or(size)
        };
        self.refresh = false;
        if current != Some(desired) {
            self.console =
                Some(
                    self.panel
                        .create_console(device, self.format, desired, self.anisotropy),
                );
            self.painted = None;
        }
        let raster = Raster::new(size, desired);
        #[cfg(test)]
        {
            self.recorded = RecordedFrame::default();
        }
        let view = Viewport::new(term, *extras);
        self.scrollbar = view.scrollbar(term, size, self.cell(), self.margins(), self.scale);
        let repaint = view_damage(
            self.painted.as_ref(),
            term,
            look,
            size,
            self.scale,
            view,
            &mut self.history,
        );
        let changed = repaint != Repaint::None;
        let painted = if changed {
            // Only submit_frame can certify this damage reached the console texture.
            // If surface acquisition misses, the next prepare rebuilds the console.
            self.painted = None;
            self.prepare(
                device,
                queue,
                glyph_cache,
                raster,
                term,
                look,
                &repaint,
                view,
            )
            .then(|| Painted::capture_view(term, look, size, self.scale, view))
        } else {
            None
        };
        Prepared {
            camera,
            grid,
            flat,
            console: self.record_console(device, &repaint, term.rows(), raster),
            changed,
            painted,
        }
    }

    /// Fetches a new View only when the shell generation or grid changes. A scale change
    /// or atlas eviction can re-prepare the existing terminal without rebuilding the View.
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
        let grid = self.grid(size);
        let mut adapter = self.view_term.take().unwrap();
        if self.view_generation != Some((generation, grid)) {
            adapter.lay_owned(view(), grid.0, grid.1);
            self.view_generation = Some((generation, grid));
        }
        let changed = self.paint_term(
            device,
            queue,
            glyph_cache,
            target,
            size,
            adapter.term(),
            CellLook::LINE_SHELL,
            animation,
            chrome,
        );
        self.view_term = Some(adapter);
        changed
    }

    #[cfg(test)]
    pub(crate) fn console_texture(&self) -> &wgpu::Texture {
        &self.console.as_ref().unwrap().texture
    }

    #[cfg(test)]
    pub(crate) fn unresolved_glyphs(&self) -> (usize, usize) {
        self.recorded.unresolved
    }
}

fn colour_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_core::shell::{Cursor, ViewRow};

    fn row(text: &str, kind: LineKind) -> ViewRow {
        ViewRow {
            text: text.into(),
            kind,
        }
    }

    #[derive(Default)]
    struct DamageCache(Option<Painted>);

    impl DamageCache {
        fn wants_term(
            &mut self,
            term: &Term,
            look: CellLook,
            size: (u32, u32),
            scale: f64,
        ) -> bool {
            let changed = crate::console::damage_plan(self.0.as_ref(), term, look, size, scale)
                != Repaint::None;
            self.0 = Some(Painted::capture(term, look, size, scale));
            changed
        }
    }

    #[test]
    fn different_terms_with_equal_damage_have_distinct_prepared_frames() {
        let mut first = Term::new(Default::default());
        let mut second = Term::new(Default::default());
        first.advance(b"a");
        second.advance(b"b");
        assert_eq!(first.generation(), second.generation());
        assert_eq!(first.screen_damage(), second.screen_damage());
        let a = CellLook {
            identity: 1,
            ..CellLook::LINE_SHELL
        };
        let b = CellLook { identity: 2, ..a };
        let mut cache = DamageCache::default();
        assert!(cache.wants_term(&first, a, (640, 480), 1.));
        assert!(!cache.wants_term(&first, a, (640, 480), 1.));
        assert!(cache.wants_term(&second, b, (640, 480), 1.));
        assert!(!cache.wants_term(&second, b, (640, 480), 1.));
        assert!(cache.wants_term(&first, a, (640, 480), 1.));
    }

    #[test]
    fn palette_look_size_and_scale_invalidate_prepared_cells() {
        let mut term = Term::new(Default::default());
        term.advance(b"\x1b[31mX");
        let mut cache = DamageCache::default();
        let look = CellLook::LINE_SHELL;
        let size = (640, 480);
        assert!(cache.wants_term(&term, look, size, 1.));
        assert!(!cache.wants_term(&term, look, size, 1.));
        let colour = |term: &Term| term.color_of(term.row_cells(0)[0].fg, true);
        let before = colour(&term);
        term.advance(b"\x1b]4;1;#112233\x07");
        assert!(cache.wants_term(&term, look, size, 1.));
        assert_ne!(colour(&term), before);
        assert_eq!(colour(&term), [17, 34, 51]);
        assert!(cache.wants_term(&term, look, size, 1.5));
        assert!(cache.wants_term(&term, look, (641, 480), 1.5));
        for look in [
            CellLook {
                cursor_visible: false,
                ..look
            },
            CellLook {
                blink_on: false,
                cursor_visible: false,
                ..look
            },
        ] {
            assert!(cache.wants_term(&term, look, (641, 480), 1.5));
            assert!(!cache.wants_term(&term, look, (641, 480), 1.5));
        }
    }

    #[test]
    fn dense_ascii_term_resolves_each_character_once_per_face() {
        use std::fmt::Write;
        let mut term = Term::new(xiu_term::Config {
            cols: 200,
            rows: 60,
            ..Default::default()
        });
        let mut bytes = String::from("\x1b[?7l\x1b[?25l");
        for row in 0..60 {
            write!(
                bytes,
                "\x1b[{};1H\x1b[{}m",
                row + 1,
                if row % 2 == 0 { 1 } else { 0 }
            )
            .unwrap();
            for col in 0..200 {
                bytes.push(char::from(b'!' + (col % 64) as u8));
            }
        }
        term.advance(bytes.as_bytes());
        let mut layers = CellLayers::default();
        prepare_cells(
            &term,
            CellLook::LINE_SHELL,
            CellSize {
                width: 8,
                height: 16,
            },
            Margins::even(0),
            1.,
            false,
            &mut layers,
        );
        let mut lookups = std::collections::HashSet::new();
        let mut ascii = [[None; 128]; 4];
        let mut non_ascii = Default::default();
        let mut cluster = String::with_capacity(4);
        assert_eq!(layers.text.len(), 12_000);
        for instance in &layers.text {
            let glyph = instance.glyph.unwrap();
            let txt = glyph.text(&term, &mut cluster);
            resolve_frame_glyph(
                &mut ascii,
                &mut non_ascii,
                txt,
                glyph.width,
                glyph.face,
                || {
                    assert!(lookups.insert((txt.as_bytes()[0], glyph.face, glyph.width)));
                    Resolved::Skipped
                },
            );
        }
        assert_eq!(lookups.len(), 128);
        assert!(non_ascii.iter().all(HashMap::is_empty));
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
        let mut ascii = [[None; 128]; 4];
        let mut non_ascii = Default::default();
        let mut resolves = 0u32;
        let alphabet: Vec<String> = (0x21u8..=0x60u8)
            .map(|b| char::from(b).to_string())
            .collect();
        assert_eq!(alphabet.len(), 64);

        for i in 0..(200 * 60) {
            let g = &alphabet[i % 64];
            let res = resolve_frame_glyph(&mut ascii, &mut non_ascii, g, 1, Face::Regular, || {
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
        assert!(non_ascii.iter().all(HashMap::is_empty));

        // Non-ASCII and control glyphs share the reusable map keyed by (grapheme, width).
        let mut non_ascii_resolves = 0u32;
        for _ in 0..50 {
            let r1 =
                resolve_frame_glyph(&mut ascii, &mut non_ascii, "修", 2, Face::Regular, || {
                    non_ascii_resolves += 1;
                    Resolved::Placed(fake_placement(1000))
                });
            let r2 =
                resolve_frame_glyph(&mut ascii, &mut non_ascii, "λ", 1, Face::Regular, || {
                    non_ascii_resolves += 1;
                    Resolved::Placed(fake_placement(1001))
                });
            let r3 =
                resolve_frame_glyph(&mut ascii, &mut non_ascii, "\x07", 1, Face::Regular, || {
                    non_ascii_resolves += 1;
                    Resolved::Placed(fake_placement(1002))
                });
            assert_eq!(r1, Resolved::Placed(fake_placement(1000)));
            assert_eq!(r2, Resolved::Placed(fake_placement(1001)));
            assert_eq!(r3, Resolved::Placed(fake_placement(1002)));
        }
        assert_eq!(non_ascii_resolves, 3);
        let map = &mut non_ascii[Face::Regular as usize];
        let cap = map.capacity();
        assert!(cap >= 3);
        map.clear();
        assert_eq!(map.capacity(), cap);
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
            painter.recorded.lookups <= 64,
            "expected <= 64 cache lookups, got {}",
            painter.recorded.lookups
        );
        assert_eq!(painter.recorded.lookups, 64);
        assert_eq!(rasterize_calls.get(), 64);
        assert_eq!(painter.recorded.unresolved, (0, 0));
        assert_eq!(painter.text.instance_count(), 12_000);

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
        assert!(painter.recorded.lookups <= 64);
        assert_eq!(painter.recorded.lookups, 64);
        assert_eq!(rasterize_calls.get(), 0);
        assert_eq!(painter.text.instance_count(), 12_000);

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
        assert_eq!(painter.recorded.lookups, 2);
        assert!(painter.frame_glyphs[Face::Regular as usize].capacity() >= 2);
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
        assert_eq!(painter.view_term.as_ref().unwrap().view_clones(), 0);
        assert_eq!(painter.view_term.as_ref().unwrap().view_compares(), 0);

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
        assert_eq!(painter.view_term.as_ref().unwrap().view_clones(), 0);
        assert_eq!(painter.view_term.as_ref().unwrap().view_compares(), 0);

        assert!(painter.text.instance_count() > 0);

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
        assert_eq!(painter.view_term.as_ref().unwrap().view_clones(), 0);
        assert_eq!(painter.view_term.as_ref().unwrap().view_compares(), 0);

        // Switching to the equivalent borrowed View also reuses the terminal.
        let view = shell.view();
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
        let clones_after_first = painter.view_term.as_ref().unwrap().view_clones();
        let compares_after_first = painter.view_term.as_ref().unwrap().view_compares();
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
        assert_eq!(
            painter.view_term.as_ref().unwrap().view_clones(),
            clones_after_first
        );
        assert_eq!(
            painter.view_term.as_ref().unwrap().view_compares(),
            compares_after_first + 1
        );
    }
}
