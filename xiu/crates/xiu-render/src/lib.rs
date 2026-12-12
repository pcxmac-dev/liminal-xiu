//! Xiu's drawing surface and the shell drawn on it (D10, O6). Natively it is wgpu on Vulkan,
//! with wgpu's OpenGL as the fallback; in a browser WebGPU, with WebGL as the fallback. No other
//! wgpu backend is compiled in (xiu-render's Cargo.toml turns wgpu's default features off and
//! names the backends per target), and each attempt's instance is limited to the one backend it
//! tries.
//!
//! Every frame clears the surface black and draws the shell's view on it ([`paint`]); a resize
//! reconfigures the surface before the next frame, so nothing is stretched. The same painter
//! draws a snapshot off-screen, without a window ([`snapshot`]).
//!
//! Behind the text, in the frame's first pass, the background scheme chosen is drawn (0.22.5):
//! the app hands the renderer its schemes ([`Renderer::set_schemes`], an `xiu_scheme::Registry`),
//! the shell chooses among them (`scheme set`: [`Renderer::set_scheme`]), and xiu-scheme's host
//! runs the one chosen ([`paint`]).

use std::fmt;
use xiu_draw::device_descriptor;
pub use xiu_draw::wgpu_backends;
use xiu_glyphs::GlyphCache;
#[cfg(not(target_arch = "wasm32"))]
mod persistence;

use xiu_core::RenderBackend;
use xiu_core::controls::Chrome;
use xiu_core::frame::{Acquired, FrameOutcome, FrameSurface, present};
use xiu_core::grid::{CellSize, Margins, fit_surface};
use xiu_core::scene::{Camera, Grid, Pose};
use xiu_core::shell::View;

pub mod backdrop;
mod builtin;
#[cfg(target_arch = "wasm32")]
pub mod canvas;
mod cells;
mod console;
pub use cells::CellLook;
pub mod fonts;
pub mod glyphs;
#[cfg(feature = "page")]
pub mod page;
pub mod paint;
pub use paint::Prepared;
pub use paint::chrome::Widgets;
pub mod scene;
#[cfg(not(target_arch = "wasm32"))]
pub mod snapshot;
pub mod toggle;
mod view_term;
mod viewport;
pub use viewport::TermExtras;

use paint::Painter;

/// Why no renderer could start: each one tried, and what failed.
#[derive(Debug)]
pub struct StartError {
    pub failures: Vec<(RenderBackend, String)>,
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self
            .failures
            .iter()
            .map(|(b, why)| format!("{b}: {why}"))
            .collect();
        write!(f, "no renderer started ({})", parts.join("; "))
    }
}

impl std::error::Error for StartError {}

/// A running renderer: the surface on the window (or the page's canvas), the device and the
/// painter that draws the shell on it.
pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: xiu_glyphs::SharedDevice,
    glyph_cache: GlyphCache,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    backend: RenderBackend,
    adapter: wgpu::AdapterInfo,
    painter: Painter,
    last_presented: Option<(Camera, Grid)>,
    #[cfg(feature = "page")]
    page: Option<page::Page>,
}

/// What one renderer attempt gave before its painter is made.
struct Started {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    backend: RenderBackend,
    adapter: wgpu::AdapterInfo,
    anisotropy: u16,
}

/// Configures `surface` for `adapter` and `device` at `size` (within the device's largest
/// texture), in a format that is not sRGB when the surface offers one, else its first.
fn configure(
    surface: &wgpu::Surface<'static>,
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    size: (u32, u32),
) -> Result<wgpu::SurfaceConfiguration, String> {
    let (w, h) = fit_surface(size, device.limits().max_texture_dimension_2d);
    let mut config = surface
        .get_default_config(adapter, w, h)
        .ok_or_else(|| "the adapter cannot present to this window".to_string())?;
    let formats = surface.get_capabilities(adapter).formats;
    config.format = pick_format(&formats, config.format);
    // Fifo is always there; it paces frames to the display and does not tear
    config.present_mode = wgpu::PresentMode::AutoVsync;
    surface.configure(device, &config);
    Ok(config)
}

/// The surface's format: the first the surface offers that is not sRGB, so the text is blended
/// as a browser or a terminal blends it (in sRGB, not linear light, which thickens light text
/// on black); else the default.
pub fn pick_format(
    offered: &[wgpu::TextureFormat],
    default: wgpu::TextureFormat,
) -> wgpu::TextureFormat {
    offered
        .iter()
        .copied()
        .find(|f| {
            matches!(
                f,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
            )
        })
        .unwrap_or(default)
}

impl Renderer {
    /// Tries each backend in `order` on the window `target` until one gives a surface, an
    /// adapter that can present to it, and a device; the shell is drawn with `glyphs` at `scale`.
    /// `display` gives the platform's display handle for each attempt (winit's
    /// `OwnedDisplayHandle`); `size` is the surface's size in physical pixels.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn start<T, D>(
        target: T,
        display: impl Fn() -> D,
        size: (u32, u32),
        order: &[RenderBackend],
        glyphs: Box<dyn glyphs::GlyphSource>,
        scale: f64,
    ) -> Result<Renderer, StartError>
    where
        T: Into<wgpu::SurfaceTarget<'static>> + Clone,
        D: wgpu::rwh::HasDisplayHandle + fmt::Debug + Send + Sync + 'static,
    {
        let preload = persistence::Preload::start(glyphs::strike(glyphs.as_ref(), scale));
        let mut failures = Vec::new();
        for &backend in order {
            match Self::try_backend(target.clone(), display(), size, backend) {
                Ok(started) => return Ok(Self::finish(started, glyphs, scale, preload)),
                Err(why) => {
                    log::warn!("{backend} could not draw: {why}");
                    failures.push((backend, why));
                }
            }
        }
        Err(StartError { failures })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn try_backend<T, D>(
        target: T,
        display: D,
        size: (u32, u32),
        backend: RenderBackend,
    ) -> Result<Started, String>
    where
        T: Into<wgpu::SurfaceTarget<'static>>,
        D: wgpu::rwh::HasDisplayHandle + fmt::Debug + Send + Sync + 'static,
    {
        let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display));
        desc.backends = wgpu_backends(backend);
        let instance = wgpu::Instance::new(desc);
        let surface = instance
            .create_surface(target)
            .map_err(|e| format!("no surface: {e}"))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no adapter: {e}"))?;
        let info = adapter.get_info();
        if !wgpu_backends(backend).contains(info.backend.into()) {
            return Err(format!("the adapter is {:?}, not {backend}", info.backend));
        }
        let (device, queue) =
            pollster::block_on(adapter.request_device(&device_descriptor(&adapter)))
                .map_err(|e| format!("no device: {e}"))?;
        let config = configure(&surface, &adapter, &device, size)?;
        Ok(Started {
            surface,
            device,
            queue,
            config,
            backend,
            adapter: info,
            anisotropy: xiu_draw::anisotropy(&adapter),
        })
    }

    /// Tries each backend in `order` on the page's `canvas`: WebGPU only when the browser gives
    /// a WebGPU adapter (asked before any surface is made, so a canvas WebGPU cannot draw on is
    /// still free for WebGL), then WebGL. The shell's glyphs are drawn from the grid font the
    /// login serves (the native window's own file), and by the browser for what it lacks, or for
    /// everything when there is none (0.22.7).
    #[cfg(target_arch = "wasm32")]
    pub async fn start_web(
        canvas: web_sys::HtmlCanvasElement,
        size: (u32, u32),
        order: &[RenderBackend],
        scale: f64,
    ) -> Result<Renderer, StartError> {
        let mut font = match canvas::fetch_grid_font().await {
            Ok(bytes) => {
                log::info!(
                    "the grid font from the login: {} bytes ({})",
                    bytes.len(),
                    canvas::GRID_FONT_URL
                );
                Some(bytes)
            }
            Err(why) => {
                log::warn!(
                    "no grid font from the login ({why}): the browser's fonts draw every glyph"
                );
                None
            }
        };
        let mut failures = Vec::new();
        for &backend in order {
            match Self::try_web(canvas.clone(), size, backend).await {
                Ok(started) => match canvas::web_glyphs(scale, font.take()) {
                    Ok(glyphs) => return Ok(Self::finish(started, Box::new(glyphs), scale)),
                    Err(why) => {
                        failures.push((backend, format!("the browser cannot draw text: {why}")));
                        break;
                    }
                },
                Err(why) => {
                    log::warn!("{backend} could not draw: {why}");
                    failures.push((backend, why));
                }
            }
        }
        Err(StartError { failures })
    }

    #[cfg(target_arch = "wasm32")]
    async fn try_web(
        canvas: web_sys::HtmlCanvasElement,
        size: (u32, u32),
        backend: RenderBackend,
    ) -> Result<Started, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu_backends(backend);
        let instance = wgpu::Instance::new(desc);
        let options = |surface| wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: surface,
            apply_limit_buckets: false,
        };
        let (surface, adapter) = if backend == RenderBackend::WebGpu {
            let adapter = instance
                .request_adapter(&options(None))
                .await
                .map_err(|e| format!("no adapter: {e}"))?;
            let surface = instance
                .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
                .map_err(|e| format!("no surface: {e}"))?;
            (surface, adapter)
        } else {
            let surface = instance
                .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
                .map_err(|e| format!("no surface: {e}"))?;
            let adapter = instance
                .request_adapter(&options(Some(&surface)))
                .await
                .map_err(|e| format!("no adapter: {e}"))?;
            (surface, adapter)
        };
        let info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(&device_descriptor(&adapter))
            .await
            .map_err(|e| format!("no device: {e}"))?;
        let config = configure(&surface, &adapter, &device, size)?;
        Ok(Started {
            surface,
            device,
            queue,
            config,
            backend,
            adapter: info,
            anisotropy: xiu_draw::anisotropy(&adapter),
        })
    }

    fn finish(
        started: Started,
        #[allow(unused_mut)] mut glyphs: Box<dyn glyphs::GlyphSource>,
        scale: f64,
        #[cfg(not(target_arch = "wasm32"))] preload: persistence::Preload,
    ) -> Renderer {
        let Started {
            surface,
            device,
            queue,
            config,
            backend,
            adapter,
            anisotropy,
        } = started;
        log::info!(
            "drawing with {backend} on {} ({:?}, driver {} {}), {:?} at {}x{}",
            adapter.name,
            adapter.device_type,
            adapter.driver,
            adapter.driver_info,
            config.format,
            config.width,
            config.height
        );
        let device = xiu_glyphs::SharedDevice::new(device);
        #[allow(unused_mut)]
        let mut glyph_cache = GlyphCache::for_renderer(&device, &queue);
        #[cfg(feature = "page")]
        #[allow(unused_mut)]
        let mut page =
            page::take_at_start().map(|source| page::Page::new(source, 0., &device, &queue));
        #[cfg(all(feature = "page", not(target_arch = "wasm32")))]
        let preload = preload.with_page(
            page.as_mut(),
            (config.width, config.height),
            scale,
            config.format,
        );
        #[cfg(not(target_arch = "wasm32"))]
        preload.finish(&device, &mut glyph_cache, glyphs.as_mut());
        let mut painter = Painter::new(&device, &queue, &glyph_cache, config.format, glyphs, scale);
        painter.set_anisotropy(anisotropy);
        Renderer {
            last_presented: None,
            #[cfg(feature = "page")]
            page,
            glyph_cache,
            surface,
            device,
            queue,
            config,
            backend,
            adapter,
            painter,
        }
    }

    /// Pass the window's transient pose before preparing either shell or tab.
    pub fn set_scene(&mut self, pose: Pose, refresh: bool) {
        self.painter.set_scene(pose, refresh);
    }

    /// A missed frame leaves pointing tied to the image still on screen.
    pub fn last_presented(&self) -> Option<(Camera, Grid)> {
        self.last_presented
    }

    pub fn set_post_pass(&mut self, post: Option<Box<dyn scene::PostPass>>) {
        self.painter.set_post_pass(post);
    }

    pub fn backend(&self) -> RenderBackend {
        self.backend
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter.name
    }

    /// The surface's size now, in physical pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// The size of one cell of the grid, in physical pixels.
    pub fn cell(&self) -> CellSize {
        self.painter.cell()
    }

    /// The margins around the grid, in physical pixels (the top one below the overlay's circle).
    pub fn margins(&self) -> Margins {
        self.painter.margins()
    }

    /// The grid's columns and rows on the surface as it is now.
    pub fn grid(&self) -> (usize, usize) {
        self.painter.grid(self.size())
    }

    /// The text at the monitor's new scale factor.
    pub fn set_scale(&mut self, scale: f64) {
        self.painter.set_scale(scale);
    }

    /// The schemes to draw behind the text (0.22.5: the app's registry): its first is drawn from the
    /// next frame on, until another is chosen; with their plug-ins' functions told before every
    /// frame whether the shell's text is shown over them (0.22.6: [`paint::Schemes`]).
    pub fn set_schemes(&mut self, schemes: paint::Schemes) {
        self.painter.set_schemes(&self.device, &self.queue, schemes);
    }

    /// Draws the scheme called `name` from the next frame on (the shell's `scheme set`); whether
    /// there is one by that name. The one drawn already goes on as it is.
    pub fn set_scheme(&mut self, name: &str) -> bool {
        self.painter.set_scheme(&self.device, &self.queue, name)
    }

    /// Fits the surface to the window's new inner size (a minimised window, 0x0, is skipped),
    /// within the largest texture the device holds.
    pub fn resize(&mut self, size: (u32, u32)) {
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        let size = fit_surface(size, self.device.limits().max_texture_dimension_2d);
        if size == self.size() {
            return;
        }
        self.config.width = size.0;
        self.config.height = size.1;
        self.surface.configure(&self.device, &self.config);
    }

    /// Draws a frame of `view` and says whether it was presented: a surface out of date or lost
    /// is reconfigured and asked once more, a timeout asked once more
    /// (`xiu_core::frame::present`); when no frame was presented the caller asks for a redraw
    /// now, or once the window can be seen again.
    /// Behind the text, the animation as it is `animation` seconds in, or none; in the upper-left
    /// corner the four symbols (the overlay's circle, then the window's controls: the triangle,
    /// the square, the X), coloured or grey as `chrome` has them (`xiu_core::controls`).
    pub fn render(&mut self, view: &View, animation: Option<f64>, chrome: Chrome) -> FrameOutcome {
        self.render_with_widgets(view, animation, chrome, Widgets::default())
    }

    pub fn menu_layout(&self, menu: &xiu_core::menu::Menu) -> xiu_core::menu::Layout {
        paint::chrome::menu_layout(menu, self.size(), self.cell(), self.painter.scale())
    }

    /// Root and the hidden-text view can both own a question.
    pub fn render_with_widgets(
        &mut self,
        view: &View,
        animation: Option<f64>,
        chrome: Chrome,
        widgets: Widgets<'_>,
    ) -> FrameOutcome {
        present(&mut WgpuSurface {
            renderer: self,
            input: SurfaceInput::View(view),
            animation,
            chrome,
            widgets,
        })
    }

    /// Presents a tab's terminal cells on the same surface as the line shell.
    pub fn render_term(
        &mut self,
        term: &xiu_term::Term,
        look: CellLook,
        animation: Option<f64>,
        chrome: Chrome,
    ) -> FrameOutcome {
        let prepared = self.prepare_term(term, look, &TermExtras::default());
        self.present_prepared(prepared, animation, chrome, Widgets::default())
    }

    /// Record console texture updates while the caller holds the terminal lock.
    pub fn prepare_term(
        &mut self,
        term: &xiu_term::Term,
        look: CellLook,
        extras: &TermExtras,
    ) -> Prepared {
        let size = self.size();
        self.glyph_cache.begin_frame();
        self.painter.prepare_viewport(
            &self.device,
            &self.queue,
            &mut self.glyph_cache,
            size,
            term,
            look,
            extras,
        )
    }

    /// Acquire and present after unlocking. Surface retries reuse the recorded repaint.
    pub fn present_prepared(
        &mut self,
        prepared: Prepared,
        animation: Option<f64>,
        chrome: Chrome,
        widgets: Widgets<'_>,
    ) -> FrameOutcome {
        present(&mut WgpuSurface {
            renderer: self,
            input: SurfaceInput::Prepared(&mut Some(prepared)),
            animation,
            chrome,
            widgets,
        })
    }

    fn draw(
        &mut self,
        frame: wgpu::SurfaceTexture,
        input: &mut SurfaceInput<'_>,
        animation: Option<f64>,
        chrome: Chrome,
        widgets: Widgets<'_>,
    ) {
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let size = self.size();
        #[cfg(feature = "page")]
        {
            self.painter.defer_symbols = self.page.is_some();
        }
        match input {
            SurfaceInput::View(view) => {
                self.glyph_cache.begin_frame();
                self.painter.paint(
                    &self.device,
                    &self.queue,
                    &mut self.glyph_cache,
                    &target,
                    size,
                    *view,
                    animation,
                    chrome,
                );
            }
            SurfaceInput::Prepared(slot) => {
                self.painter.paint_prepared(
                    &self.device,
                    &self.queue,
                    &target,
                    size,
                    slot.take().expect("one draw per acquired frame"),
                    animation,
                    chrome,
                );
            }
        }
        #[cfg(feature = "page")]
        if let Some(page) = &mut self.page {
            page.draw(
                &self.device,
                &self.queue,
                &mut self.glyph_cache,
                &target,
                self.config.format,
                size,
                self.painter.margins().top,
                self.painter.scale() as f32,
                chrome.overlay,
            );
            self.painter
                .symbols_after_page(&self.device, &self.queue, &target);
        }
        self.painter.paint_widgets(
            &self.device,
            &self.queue,
            &mut self.glyph_cache,
            &target,
            size,
            widgets,
        );
        self.queue.present(frame);
        self.last_presented = self.painter.submitted;
    }
}

enum SurfaceInput<'a> {
    View(&'a View),
    Prepared(&'a mut Option<Prepared>),
}

/// The renderer's wgpu surface as `xiu_core::frame` asks for one, with the view to draw.
struct WgpuSurface<'a> {
    renderer: &'a mut Renderer,
    input: SurfaceInput<'a>,
    animation: Option<f64>,
    chrome: Chrome,
    widgets: Widgets<'a>,
}

impl FrameSurface for WgpuSurface<'_> {
    type Texture = wgpu::SurfaceTexture;

    fn acquire(&mut self) -> Acquired<wgpu::SurfaceTexture> {
        match self.renderer.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => Acquired::Ready(frame),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Acquired::Suboptimal(frame),
            wgpu::CurrentSurfaceTexture::Outdated => Acquired::Outdated,
            wgpu::CurrentSurfaceTexture::Lost => Acquired::Lost,
            wgpu::CurrentSurfaceTexture::Timeout => Acquired::Timeout,
            wgpu::CurrentSurfaceTexture::Occluded => Acquired::Occluded,
            wgpu::CurrentSurfaceTexture::Validation => Acquired::Validation,
        }
    }

    fn reconfigure(&mut self) {
        let r = &mut self.renderer;
        r.surface.configure(&r.device, &r.config);
    }

    fn draw(&mut self, texture: wgpu::SurfaceTexture) {
        self.renderer.draw(
            texture,
            &mut self.input,
            self.animation,
            self.chrome,
            self.widgets,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_renderer_asks_wgpu_for_exactly_its_own_backend() {
        assert_eq!(wgpu_backends(RenderBackend::Vulkan), wgpu::Backends::VULKAN);
        assert_eq!(wgpu_backends(RenderBackend::Gl), wgpu::Backends::GL);
        assert_eq!(
            wgpu_backends(RenderBackend::WebGpu),
            wgpu::Backends::BROWSER_WEBGPU
        );
        assert_eq!(wgpu_backends(RenderBackend::WebGl), wgpu::Backends::GL);
    }

    #[test]
    fn the_default_order_asks_wgpu_for_vulkan_then_opengl_and_nothing_else() {
        let asked: Vec<wgpu::Backends> = xiu_core::backend::attempt_order(None)
            .into_iter()
            .map(wgpu_backends)
            .collect();
        assert_eq!(asked, vec![wgpu::Backends::VULKAN, wgpu::Backends::GL]);
        let never = wgpu::Backends::DX12 | wgpu::Backends::METAL | wgpu::Backends::BROWSER_WEBGPU;
        for b in asked {
            assert!(!b.intersects(never), "{b:?}");
        }
    }

    #[test]
    fn a_browser_asks_wgpu_for_webgpu_then_webgl_and_nothing_else() {
        let asked: Vec<wgpu::Backends> = xiu_core::backend::web_attempt_order(None)
            .into_iter()
            .map(wgpu_backends)
            .collect();
        assert_eq!(
            asked,
            vec![wgpu::Backends::BROWSER_WEBGPU, wgpu::Backends::GL]
        );
    }

    #[test]
    fn wgpu_is_built_with_vulkan_and_opengl_only() {
        let built = wgpu::Instance::enabled_backend_features();
        assert!(
            !built.intersects(
                wgpu::Backends::DX12 | wgpu::Backends::METAL | wgpu::Backends::BROWSER_WEBGPU
            ),
            "wgpu was built with {built:?}"
        );
        if cfg!(any(windows, target_os = "linux")) {
            assert!(
                built.contains(wgpu::Backends::VULKAN | wgpu::Backends::GL),
                "{built:?}"
            );
        }
    }

    #[test]
    fn the_surface_is_given_an_8_bit_format_that_is_not_srgb_when_there_is_one() {
        use wgpu::TextureFormat as F;
        let srgb_first = [F::Bgra8UnormSrgb, F::Bgra8Unorm, F::Rgba8UnormSrgb];
        assert_eq!(pick_format(&srgb_first, F::Bgra8UnormSrgb), F::Bgra8Unorm);
        assert_eq!(
            pick_format(&[F::Rgba8UnormSrgb, F::Rgba8Unorm], F::Rgba8UnormSrgb),
            F::Rgba8Unorm
        );
        // only sRGB, or only a wider format: the default
        assert_eq!(
            pick_format(&[F::Bgra8UnormSrgb], F::Bgra8UnormSrgb),
            F::Bgra8UnormSrgb
        );
        assert_eq!(
            pick_format(&[F::Rgba16Float, F::Rgb10a2Unorm], F::Rgba16Float),
            F::Rgba16Float
        );
        assert_eq!(pick_format(&[], F::Bgra8UnormSrgb), F::Bgra8UnormSrgb);
    }

    #[test]
    fn the_start_error_names_each_renderer_tried() {
        let e = StartError {
            failures: vec![
                (RenderBackend::Vulkan, "no adapter".into()),
                (RenderBackend::Gl, "no surface".into()),
            ],
        };
        assert_eq!(
            e.to_string(),
            "no renderer started (Vulkan: no adapter; OpenGL: no surface)"
        );
    }
}
