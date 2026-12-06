//! Draws the shell's view on a texture (the window's surface, the browser's canvas, or a
//! snapshot's texture off-screen): a black background, the background scheme chosen behind the
//! text when the animation runs (xiu-scheme's host runs it, 0.22.5) and the four symbols (the
//! overlay's circle, the triangle, the square and the X) in the upper-left corner over it, with the
//! window's controls in the upper-right one
//! while shown (their own pass, first: [`crate::backdrop`], [`crate::toggle`], [`crate::caption`]), then
//! in the text's pass the cursor and the underlines as solid boxes and every grapheme in its cells,
//! through glyphon's atlas and pipeline.

use glyphon::{
    Buffer, Cache, Color, ColorMode, ContentType, CustomGlyph, FontSystem, Metrics,
    RasterizedCustomGlyph, Resolution, SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer,
    Viewport, fontdb,
};
use xiu_core::controls::{self, Chrome, Symbol};
use xiu_core::grid::{CellSize, Margins, cell_origin, grid_size, margins};
use xiu_core::shell::{LineKind, View};
use xiu_core::text::cells;
use xiu_scheme::{Gpu, Host, Registry, SEED, Theme};

use crate::backdrop::Backdrop;
use crate::caption;
use crate::glyphs::{GlyphIds, GlyphSource, SOLID, fit_coverage, solid};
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

fn colour((r, g, b): Rgb) -> Color {
    Color::rgb(r, g, b)
}

/// The boxes to draw for `view` on a grid of `cell`s inside `margins`: the cursor and the
/// underlines first (solid boxes), then each character in its cells, the one under the cursor
/// in the background's colour. A space draws nothing.
pub fn lay_out(
    view: &View,
    cell: CellSize,
    margins: Margins,
    scale: f64,
    ids: &mut GlyphIds,
) -> Vec<CustomGlyph> {
    let mut drawn = Vec::new();
    let boxed = |row: usize, col: usize, cols: usize, top: u32, height: u32, rgb: Rgb| {
        let (x, y) = cell_origin(row, col, cell, margins);
        CustomGlyph {
            id: SOLID,
            left: x as f32,
            top: (y + top) as f32,
            width: (cols as u32 * cell.width) as f32,
            height: height as f32,
            color: Some(colour(rgb)),
            snap_to_physical_pixel: true,
            metadata: 0,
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
            drawn.push(CustomGlyph {
                id: ids.id(grapheme),
                left: x as f32,
                top: y as f32,
                width: (width as u32 * cell.width) as f32,
                height: cell.height as f32,
                color: Some(colour(rgb)),
                snap_to_physical_pixel: true,
                metadata: 0,
            });
        }
    }
    drawn
}

/// What the text was last prepared for (0.22.1): glyphon lays out and uploads the text only when
/// the view (its text, cursor, underlines, scroll), the surface's size or the scale changed; a
/// frame drawn only for the animation behind it draws the text prepared before.
#[derive(Debug, Default)]
pub struct PrepareCache {
    last: Option<(View, (u32, u32), f64)>,
}

impl PrepareCache {
    /// Whether the text must be prepared for `view` at `size` and `scale`; remembers them.
    pub fn wants(&mut self, view: &View, size: (u32, u32), scale: f64) -> bool {
        if let Some((v, s, k)) = &self.last
            && v == view
            && *s == size
            && *k == scale
        {
            return false;
        }
        self.last = Some((view.clone(), size, scale));
        true
    }

    /// Forgets what was prepared (a new atlas: everything is prepared again).
    pub fn forget(&mut self) {
        self.last = None;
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
}

/// What glyphon draws with, made for one texture format.
struct Text {
    atlas: TextAtlas,
    renderer: TextRenderer,
}

impl Text {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &Cache,
        format: wgpu::TextureFormat,
    ) -> Self {
        // an sRGB target is written in linear light; any other as the colours are given
        let mode = if format.is_srgb() {
            ColorMode::Accurate
        } else {
            ColorMode::Web
        };
        let mut atlas = TextAtlas::with_color_mode(device, queue, cache, format, mode);
        let renderer =
            TextRenderer::new(&mut atlas, device, wgpu::MultisampleState::default(), None);
        Text { atlas, renderer }
    }
}

/// The shell's painter: its glyph source, the glyphs' ids, and glyphon's state.
pub struct Painter {
    glyphs: Box<dyn GlyphSource>,
    ids: GlyphIds,
    cache: Cache,
    text: Text,
    viewport: Viewport,
    format: wgpu::TextureFormat,
    /// glyphon shapes no text here (every cell is a custom glyph): its font system is empty
    fonts: FontSystem,
    swash: SwashCache,
    empty: Buffer,
    scale: f64,
    drawn: Vec<CustomGlyph>,
    /// The scheme drawn behind the text, run by its host: none until the app gives the painter its
    /// schemes ([`Painter::set_schemes`]).
    host: Host,
    /// Xiu's own shapes over the scheme: the four symbols and the controls.
    backdrop: Backdrop,
    /// Told before every frame whether the shell's text is shown (0.22.6): none until the app
    /// hands them over with its schemes ([`Painter::set_schemes`]).
    text_listeners: Vec<TextShown>,
    prepared: PrepareCache,
}

impl Painter {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        glyphs: Box<dyn GlyphSource>,
        scale: f64,
    ) -> Self {
        let cache = Cache::new(device);
        let text = Text::new(device, queue, &cache, format);
        let viewport = Viewport::new(device, &cache);
        log::info!("glyphs from {}", glyphs.describe());
        Painter {
            glyphs,
            ids: GlyphIds::new(),
            text,
            viewport,
            format,
            cache,
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), fontdb::Database::new()),
            swash: SwashCache::new(),
            empty: Buffer::new_empty(Metrics::new(1.0, 1.0)),
            scale,
            drawn: Vec::new(),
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
    pub fn set_scale(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scale: f64) {
        if scale == self.scale {
            return;
        }
        self.scale = scale;
        self.glyphs.set_scale(scale);
        // the atlas holds the glyphs at the old size: a new one is drawn at the new size
        self.text = Text::new(device, queue, &self.cache, self.format);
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

    /// Lays `view` out and prepares glyphon's text for it (the atlas and the vertex buffer).
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
        view: &View,
    ) -> Result<(), glyphon::PrepareError> {
        self.drawn = lay_out(view, self.cell(), self.margins(), self.scale, &mut self.ids);
        self.viewport.update(
            queue,
            Resolution {
                width: size.0,
                height: size.1,
            },
        );
        let area = TextArea {
            buffer: &self.empty,
            left: 0.0,
            top: 0.0,
            scale: 1.0,
            bounds: TextBounds {
                left: 0,
                top: 0,
                right: size.0 as i32,
                bottom: size.1 as i32,
            },
            default_color: colour(line_colour(LineKind::Output)),
            custom_glyphs: &self.drawn,
        };
        let (ids, glyphs) = (&self.ids, &mut self.glyphs);
        let prepared = self.text.renderer.prepare_with_custom(
            device,
            queue,
            &mut self.fonts,
            &mut self.text.atlas,
            &self.viewport,
            [area],
            &mut self.swash,
            |request| {
                let (w, h) = (request.width, request.height);
                let data = match ids.text(request.id)? {
                    _ if request.id == SOLID => solid(w, h),
                    grapheme => fit_coverage(glyphs.rasterize(grapheme, w, h), w, h),
                };
                Some(RasterizedCustomGlyph {
                    data,
                    content_type: ContentType::Mask,
                })
            },
        );
        prepared?;
        log::debug!(
            "{} boxes prepared at {}x{}",
            self.drawn.len(),
            size.0,
            size.1
        );
        Ok(())
    }

    /// Draws `view` on `target` (a texture of `size`, in this painter's format), and submits it:
    /// behind it the animation as it is `animation` seconds in, or none, and over it the `chrome`:
    /// the overlay's circle (red when the shell's text is shown, else grey), the triangle (green
    /// when the controls are shown, else grey), the square and the X (blue and yellow when lit, else
    /// grey) and the controls themselves. Whether the text was
    /// prepared for it (false: the text prepared before was drawn again).
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: &View,
        animation: Option<f64>,
        chrome: Chrome,
    ) -> bool {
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
        // the four symbols (the overlay's circle, the triangle, the square, the X) and the
        // controls, drawn over the scheme in the same pass
        let srgb = self.backdrop.srgb();
        let mut shapes = Vec::new();
        for symbol in Symbol::ALL {
            shapes.extend(toggle::triangles(
                controls::symbol(symbol, self.scale),
                symbol,
                chrome.lit(symbol),
                self.scale,
                size,
                srgb,
            ));
        }
        shapes.extend(caption::triangles(&chrome, size, self.scale, srgb));
        self.backdrop.prepare(device, queue, &shapes);
        let mut cache = std::mem::take(&mut self.prepared);
        let changed = cache.frame(view, size, self.scale, || {
            self.prepare(device, queue, size, view)
        });
        self.prepared = cache;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("liminal-xiu frame"),
        });
        {
            // the background pass: cleared, the scheme drawn on it, then the symbols and the
            // controls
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
            if let Err(e) = self
                .text
                .renderer
                .render(&self.text.atlas, &self.viewport, &mut pass)
            {
                log::warn!("the text could not be drawn: {e}");
            }
        }
        queue.submit([encoder.finish()]);
        if changed {
            self.text.atlas.trim();
        }
        log::debug!("the frame is submitted");
        changed
    }

    /// The boxes the last view was laid out as (for tests and logs).
    pub fn laid_out(&self) -> &[CustomGlyph] {
        &self.drawn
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
        let mut ids = GlyphIds::new();
        let view = View {
            rows: vec![row("a 修b", LineKind::Output)],
            cursor: None,
            underlines: vec![],
        };
        let drawn = lay_out(&view, CELL, Margins::even(5), 1.0, &mut ids);
        // the space draws nothing: a, 修, b
        let boxes: Vec<(f32, f32, f32, f32, Option<&str>)> = drawn
            .iter()
            .map(|g| (g.left, g.top, g.width, g.height, ids.text(g.id)))
            .collect();
        assert_eq!(
            boxes,
            [
                (5.0, 5.0, 10.0, 20.0, Some("a")),
                (25.0, 5.0, 20.0, 20.0, Some("修")),
                (45.0, 5.0, 10.0, 20.0, Some("b")),
            ]
        );
        assert!(drawn.iter().all(|g| g.snap_to_physical_pixel));
    }

    #[test]
    fn the_cursor_is_a_box_under_its_character_drawn_in_the_background_colour() {
        let mut ids = GlyphIds::new();
        let view = View {
            rows: vec![row("x", LineKind::Banner), row("λ 修", LineKind::Input)],
            cursor: Some(Cursor {
                row: 1,
                col: 2,
                width: 2,
            }),
            underlines: vec![],
        };
        let drawn = lay_out(&view, CELL, Margins::even(0), 1.0, &mut ids);
        // the cursor's box comes first, so the character is drawn over it
        assert_eq!(drawn[0].id, SOLID);
        assert_eq!((drawn[0].left, drawn[0].top), (20.0, 20.0));
        assert_eq!((drawn[0].width, drawn[0].height), (20.0, 20.0));
        assert_eq!(drawn[0].color, Some(colour(CURSOR)));
        let xiu = drawn.iter().find(|g| ids.text(g.id) == Some("修")).unwrap();
        assert_eq!(xiu.color, Some(colour(BACKGROUND)));
        let banner = drawn.iter().find(|g| ids.text(g.id) == Some("x")).unwrap();
        assert_eq!(banner.color, Some(colour(line_colour(LineKind::Banner))));
    }

    #[test]
    fn an_underline_is_a_thin_box_at_the_bottom_of_its_cells() {
        let mut ids = GlyphIds::new();
        let view = View {
            rows: vec![row("λ し", LineKind::Input)],
            cursor: None,
            underlines: vec![Underline {
                row: 0,
                col: 2,
                width: 2,
            }],
        };
        let drawn = lay_out(&view, CELL, Margins::even(0), 2.0, &mut ids);
        assert_eq!(drawn[0].id, SOLID);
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
}
