//! A local page shares the terminal's device and glyph cache. Its white canvas occupies
//! the window below the symbols while the shell text is hidden.
//!
//! The shared renderer atlas can grow to 80 MiB. In `xiu-glyphs/src/atlas.rs`,
//! `DEFAULT_GPU_BYTES` budgets 1.25 MiB for a pair of 512 × 512 mask and colour
//! textures (R8 and RGBA8), and `MAX_RENDER_PAGES` allows 64 such pairs.
//! Allocated pages stay in the cache for its lifetime.

use std::sync::Mutex;

pub use lhtml_display_list as display_list;
use lhtml_display_list::{Color, DisplayList};
use xiu_draw::{DrawError, DrawReport, Drawer, Target};
pub use xiu_draw::{ImageSource, PageGlyph, PageRasterizer, Rgba8Image};
pub use xiu_glyphs as glyphs;
use xiu_glyphs::{GlyphCache, SharedDevice};

/// The host owns the document, fonts and resource policy. Layout and scrolling use CSS
/// pixels. Lending all three paint inputs together keeps the rasterizer and image source
/// paired with the list they serve.
pub trait PageSource: Send {
    fn layout(&mut self, viewport_css: [f32; 2], scale: f32) -> Result<(), String>;
    fn document_size(&self) -> [f32; 2];
    fn set_scroll(&mut self, origin_css: [f32; 2]);
    fn parts(&mut self) -> (&DisplayList, &mut dyn PageRasterizer, &mut dyn ImageSource);
}

static STARTUP: Mutex<Option<Box<dyn PageSource>>> = Mutex::new(None);

/// Pass a loaded page through window startup until the first renderer owns it.
pub fn open_at_start(source: Box<dyn PageSource>) {
    *STARTUP.lock().expect("page startup slot") = Some(source);
}

/// Called by the first successfully started renderer. A later renderer starts empty.
pub fn take_at_start() -> Option<Box<dyn PageSource>> {
    STARTUP.lock().expect("page startup slot").take()
}

pub(crate) struct Page {
    source: Box<dyn PageSource>,
    drawer: Drawer,
    origin: [f32; 2],
    layout: Option<([f32; 2], f32)>,
    // One bit per DrawError kind. Never retain page-provided messages.
    errors: u8,
    warned_layout: bool,
}

impl Page {
    pub(crate) fn new(
        source: Box<dyn PageSource>,
        scroll_y: f32,
        device: &SharedDevice,
        queue: &wgpu::Queue,
    ) -> Self {
        Self {
            source,
            drawer: Drawer::new(device, queue),
            origin: [0., scroll_y],
            layout: None,
            errors: 0,
            warned_layout: false,
        }
    }

    fn warn_once(&mut self, error: DrawError, format: wgpu::TextureFormat) {
        let bit = match error {
            DrawError::InvalidList(_) => 1,
            DrawError::InvalidScale => 2,
            DrawError::InvalidTarget => 4,
            DrawError::TargetTooLarge => 8,
            DrawError::Budget(_) => 16,
            DrawError::Cache(_) => 32,
            #[cfg(not(target_arch = "wasm32"))]
            DrawError::Readback(_) => 64,
        };
        if self.errors & bit == 0 {
            self.errors |= bit;
            log::warn!("could not draw the page on a {format:?} target: {error}");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn preload_strikes(
        &mut self,
        size: (u32, u32),
        scale: f64,
        format: wgpu::TextureFormat,
    ) -> Vec<glyphs::Strike> {
        let top = xiu_core::grid::margins(scale).top;
        if self
            .layout_viewport(size, top, scale as f32, format)
            .is_none()
        {
            return Vec::new();
        }
        let (list, rasterizer, _) = self.source.parts();
        // A failed preload is only a cold start. draw reports invalid lists.
        xiu_draw::page_strikes(list, scale as f32, rasterizer).unwrap_or_default()
    }

    fn layout_viewport(
        &mut self,
        size: (u32, u32),
        top: u32,
        scale: f32,
        format: wgpu::TextureFormat,
    ) -> Option<[u32; 4]> {
        let (width, height) = (size.0, size.1.saturating_sub(top));
        if width == 0 || height == 0 {
            return None;
        }
        if !matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
        ) {
            self.warn_once(DrawError::InvalidTarget, format);
            return None;
        }
        if !scale.is_finite() || scale <= 0. {
            self.warn_once(DrawError::InvalidScale, format);
            return None;
        }
        let viewport = [width as f32 / scale, height as f32 / scale];
        if !viewport.iter().all(|side| side.is_finite()) {
            self.warn_once(DrawError::InvalidScale, format);
            return None;
        }
        if self.layout != Some((viewport, scale)) {
            if let Err(why) = self.source.layout(viewport, scale) {
                self.layout = None;
                if !self.warned_layout {
                    log::warn!("could not lay out the page: {why}");
                    self.warned_layout = true;
                }
                return None;
            }
            self.layout = Some((viewport, scale));
            let extent = self.source.document_size();
            for axis in 0..2 {
                self.origin[axis] = self.origin[axis]
                    .max(0.)
                    .min((extent[axis] - viewport[axis]).max(0.));
            }
            self.source.set_scroll(self.origin);
        }
        Some([0, top, width, height])
    }

    /// Called after Painter::paint submitted the terminal. The frame's pins remain live
    /// through this submit. The caller can still present if layout or drawing failed.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &mut GlyphCache,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        top: u32,
        scale: f32,
        overlay: bool,
    ) -> Option<DrawReport> {
        if overlay {
            return None;
        }
        let rect = self.layout_viewport(size, top, scale, format)?;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Xiu page"),
        });
        let (list, rasterizer, images) = self.source.parts();
        let result = self.drawer.draw(
            list,
            scale,
            cache,
            rasterizer,
            images,
            Target {
                encoder: &mut encoder,
                view,
                format,
                size: [size.0, size.1],
                rect: Some(rect),
                origin: self.origin,
                underlay: Some(Color::rgba(255, 255, 255, 255)),
            },
        );
        match result {
            Ok(report) => {
                queue.submit([encoder.finish()]);
                Some(report)
            }
            Err(error) => {
                self.warn_once(error, format);
                None
            }
        }
    }
}
