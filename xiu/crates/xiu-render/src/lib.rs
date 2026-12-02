//! Xiu's drawing surface: wgpu on Vulkan, with wgpu's OpenGL as the fallback (D10, O6).
//! No other wgpu backend is compiled in (the workspace's Cargo.toml turns wgpu's default
//! features off), and each attempt's instance is limited to the one backend it tries.
//!
//! This week the surface is black: every frame clears it, and a resize reconfigures it before
//! the next frame, so nothing is stretched.

use std::fmt;

use wgpu::rwh::HasDisplayHandle;
use xiu_core::RenderBackend;
use xiu_core::frame::{Acquired, FrameOutcome, FrameSurface, present};

/// The wgpu backend set for one of Xiu's renderers: exactly one backend, never DX12 or Metal.
pub fn wgpu_backends(backend: RenderBackend) -> wgpu::Backends {
    match backend {
        RenderBackend::Vulkan => wgpu::Backends::VULKAN,
        RenderBackend::Gl => wgpu::Backends::GL,
    }
}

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

/// A running renderer: the surface on the window, the device and what it draws with.
pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    backend: RenderBackend,
    adapter: wgpu::AdapterInfo,
}

impl Renderer {
    /// Tries each backend in `order` on the window `target` until one gives a surface, an
    /// adapter that can present to it, and a device. `display` gives the platform's display
    /// handle for each attempt (winit's `OwnedDisplayHandle`); `size` is the surface's size in
    /// physical pixels.
    pub fn start<T, D>(
        target: T,
        display: impl Fn() -> D,
        size: (u32, u32),
        order: &[RenderBackend],
    ) -> Result<Renderer, StartError>
    where
        T: Into<wgpu::SurfaceTarget<'static>> + Clone,
        D: HasDisplayHandle + fmt::Debug + Send + Sync + 'static,
    {
        let mut failures = Vec::new();
        for &backend in order {
            match Self::try_backend(target.clone(), display(), size, backend) {
                Ok(renderer) => return Ok(renderer),
                Err(why) => {
                    log::warn!("{backend} could not draw: {why}");
                    failures.push((backend, why));
                }
            }
        }
        Err(StartError { failures })
    }

    fn try_backend<T, D>(
        target: T,
        display: D,
        size: (u32, u32),
        backend: RenderBackend,
    ) -> Result<Renderer, String>
    where
        T: Into<wgpu::SurfaceTarget<'static>>,
        D: HasDisplayHandle + fmt::Debug + Send + Sync + 'static,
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
            ..Default::default()
        }))
        .map_err(|e| format!("no adapter: {e}"))?;
        let info = adapter.get_info();
        if !wgpu_backends(backend).contains(info.backend.into()) {
            return Err(format!("the adapter is {:?}, not {backend}", info.backend));
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("liminal-xiu"),
            required_limits:
                wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| format!("no device: {e}"))?;
        let (w, h) = (size.0.max(1), size.1.max(1));
        let mut config = surface
            .get_default_config(&adapter, w, h)
            .ok_or_else(|| "the adapter cannot present to this window".to_string())?;
        // Fifo is always there; it paces frames to the display and does not tear
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);
        log::info!(
            "drawing with {backend} on {} ({:?}, driver {} {})",
            info.name,
            info.device_type,
            info.driver,
            info.driver_info
        );
        Ok(Renderer {
            surface,
            device,
            queue,
            config,
            backend,
            adapter: info,
        })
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

    /// Fits the surface to the window's new inner size (a minimised window, 0x0, is skipped).
    pub fn resize(&mut self, size: (u32, u32)) {
        if size.0 == 0 || size.1 == 0 || size == self.size() {
            return;
        }
        self.config.width = size.0;
        self.config.height = size.1;
        self.surface.configure(&self.device, &self.config);
    }

    /// Draws a frame, the whole surface black, and says whether it was presented: a surface out
    /// of date or lost is reconfigured and asked once more, a timeout asked once more
    /// (`xiu_core::frame::present`); when no frame was presented the caller asks for a redraw now,
    /// or once the window can be seen again.
    pub fn render(&mut self) -> FrameOutcome {
        present(&mut WgpuSurface(self))
    }

    fn draw(&self, frame: wgpu::SurfaceTexture) {
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("liminal-xiu frame"),
            });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("black"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
    }
}

/// The renderer's wgpu surface as `xiu_core::frame` asks for one.
struct WgpuSurface<'a>(&'a mut Renderer);

impl FrameSurface for WgpuSurface<'_> {
    type Texture = wgpu::SurfaceTexture;

    fn acquire(&mut self) -> Acquired<wgpu::SurfaceTexture> {
        match self.0.surface.get_current_texture() {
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
        self.0.surface.configure(&self.0.device, &self.0.config);
    }

    fn draw(&mut self, texture: wgpu::SurfaceTexture) {
        self.0.draw(texture);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_renderer_asks_wgpu_for_exactly_its_own_backend() {
        assert_eq!(wgpu_backends(RenderBackend::Vulkan), wgpu::Backends::VULKAN);
        assert_eq!(wgpu_backends(RenderBackend::Gl), wgpu::Backends::GL);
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
