//! The shell drawn off-screen, without a window: the same renderers in the same order (Vulkan,
//! then OpenGL), the same painter, onto a texture whose pixels are read back. It is how Xiu's
//! drawing is checked on a computer whose screen cannot be looked at (locked, or none).

use std::time::{Duration, Instant};

use xiu_core::RenderBackend;
use xiu_core::controls::Chrome;
use xiu_core::grid::fit_surface;
use xiu_core::shell::View;

use crate::glyphs::GlyphSource;
use crate::paint::{Painter, Schemes};
use crate::{StartError, device_descriptor, wgpu_backends};

/// The texture a snapshot is drawn on: 8-bit RGBA, not sRGB, as the window's surface is given
/// where it can be (`pick_format`): the colours are written as they are given, sRGB values, as a
/// PNG holds them.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A snapshot's pixels, and what drew them.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// RGBA, 4 bytes a pixel, row by row from the top, no padding.
    pub rgba: Vec<u8>,
    pub backend: RenderBackend,
    pub adapter: String,
    /// What drawing frames after it cost, when asked (`--bench`).
    pub bench: Option<BenchReport>,
}

/// A run of frames drawn off-screen after the snapshot, as a window draws them while the
/// animation runs: `seconds` long, `hz` frames a second, the animation's time going on from the
/// snapshot's, each frame's view asked again of the caller (as the window asks its shell: a
/// resize to the grid, then the view), each frame waited for on the GPU. `cpu` reads the
/// process's CPU time (on Windows in steps of the clock's tick, 15.6 ms by default: over 10 s a
/// step is 0.16% of one core).
#[derive(Clone, Copy)]
pub struct Bench {
    pub seconds: f64,
    pub hz: f64,
    pub cpu: fn() -> Option<Duration>,
}

/// What a bench's frames cost.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchReport {
    pub frames: usize,
    /// How long the run took.
    pub wall: Duration,
    /// The process's CPU time over the run (all its threads), when the OS says.
    pub cpu: Option<Duration>,
    /// Each frame's time from the start of its drawing to the GPU having finished it.
    pub mean_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    /// Of that, the time spent on the CPU drawing it (asking the view, laying out, preparing,
    /// recording, submitting), on average: what preparing the text costs shows here.
    pub paint_ms: f64,
    /// How many frames prepared the text (the others drew the text prepared before).
    pub prepared: usize,
}

impl BenchReport {
    pub fn new(
        frame_times: &[Duration],
        paint_times: &[Duration],
        prepared: usize,
        wall: Duration,
        cpu: Option<Duration>,
    ) -> Self {
        let paint_ms = if paint_times.is_empty() {
            0.0
        } else {
            paint_times
                .iter()
                .map(|d| d.as_secs_f64() * 1000.0)
                .sum::<f64>()
                / paint_times.len() as f64
        };
        let mut ms: Vec<f64> = frame_times
            .iter()
            .map(|d| d.as_secs_f64() * 1000.0)
            .collect();
        ms.sort_by(f64::total_cmp);
        let n = ms.len();
        let at = |q: f64| {
            if n == 0 {
                0.0
            } else {
                ms[((q * n as f64).ceil() as usize).clamp(1, n) - 1]
            }
        };
        BenchReport {
            frames: n,
            wall,
            cpu,
            mean_ms: if n == 0 {
                0.0
            } else {
                ms.iter().sum::<f64>() / n as f64
            },
            p99_ms: at(0.99),
            max_ms: at(1.0),
            paint_ms,
            prepared,
        }
    }

    /// The CPU the run took, in percent of one core.
    pub fn cpu_percent(&self) -> Option<f64> {
        let wall = self.wall.as_secs_f64();
        self.cpu
            .filter(|_| wall > 0.0)
            .map(|c| c.as_secs_f64() / wall * 100.0)
    }

    /// One line for the terminal.
    pub fn line(&self) -> String {
        let cpu = match self.cpu_percent() {
            Some(p) => format!("{p:.1}% of one core (counted in the OS's steps)"),
            None => "CPU time not known here".into(),
        };
        format!(
            "{} frames in {:.1} s: {cpu}; a frame {:.3} ms on the CPU, {:.2} ms in all on \
             average, {:.2} ms at the 99th percentile, {:.2} ms at most; the text prepared in {} \
             of them",
            self.frames,
            self.wall.as_secs_f64(),
            self.paint_ms,
            self.mean_ms,
            self.p99_ms,
            self.max_ms,
            self.prepared
        )
    }
}

/// The bytes a row of `width` RGBA pixels takes in a buffer a texture is copied to (wgpu wants
/// each row a multiple of 256 bytes).
pub fn padded_row(width: u32) -> u32 {
    let unpadded = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    unpadded.div_ceil(align) * align
}

/// The rows of a copied buffer without their padding.
pub fn unpad(data: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (row, padded) = ((width * 4) as usize, padded_row(width) as usize);
    let mut out = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        out.extend_from_slice(&data[y * padded..y * padded + row]);
    }
    out
}

#[allow(clippy::too_many_arguments)]
/// Draws a snapshot of `size` (within the device's largest texture) at `scale`: the first
/// renderer of `order` that gives an adapter and a device draws the view that `view_for` makes,
/// given that renderer, its adapter's name and the grid's columns and rows, with whether the
/// animation runs behind it (then drawn as it is `time` seconds in: the same picture each time)
/// and the chrome over it: whether the shell's text is shown (the overlay's circle red when shown,
/// grey when hidden; the schemes' listeners told it, as every frame tells them, 0.22.6), and the
/// window's controls, the triangle, the square and the X (2026-12-07), coloured or grey.
pub fn snapshot(
    schemes: Schemes,
    chosen: impl FnOnce() -> Option<String>,
    order: &[RenderBackend],
    size: (u32, u32),
    scale: f64,
    time: f64,
    mut glyphs: Box<dyn GlyphSource>,
    view_for: impl FnOnce(RenderBackend, &str, (usize, usize)) -> (View, bool, Chrome),
    bench: Option<(Bench, impl FnMut(usize, (usize, usize)) -> View)>,
) -> Result<Picture, StartError> {
    let preload = crate::persistence::Preload::snapshot(
        crate::glyphs::strike(glyphs.as_ref(), scale),
        std::env::var_os("XIU_SNAPSHOT_CACHE_DIR").map(Into::into),
    );
    let mut failures = Vec::new();
    let mut found = None;
    for &backend in order {
        match device_for(backend) {
            Ok(got) => {
                found = Some((backend, got));
                break;
            }
            Err(why) => {
                log::warn!("{backend} could not draw: {why}");
                failures.push((backend, why));
            }
        }
    }
    let Some((backend, (adapter, device, queue))) = found else {
        return Err(StartError { failures });
    };
    let info = adapter.get_info();
    let (width, height) = fit_surface(size, device.limits().max_texture_dimension_2d);
    log::info!(
        "a snapshot of {width}x{height} at scale {scale} with {backend} on {}",
        info.name
    );
    let device = std::sync::Arc::new(device);
    let mut cache = xiu_glyphs::GlyphCache::for_renderer(&device, &queue);
    if let Some(preload) = preload {
        preload.finish(&device, &mut cache, glyphs.as_mut());
    }
    let mut painter = Painter::new(&device, &queue, &cache, FORMAT, glyphs, scale);
    let (view, animated, chrome) = view_for(backend, &info.name, painter.grid((width, height)));
    let animation = animated.then_some(time);
    // behind the text (0.22.5): the schemes' first, or the one `chosen` names now that the view
    // is made (a typed `scheme set`)
    painter.set_schemes(&device, &queue, schemes);
    if let Some(name) = chosen() {
        painter.set_scheme(&device, &queue, &name);
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("liminal-xiu snapshot"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
    cache.begin_frame();
    painter.paint(
        &device,
        &queue,
        &mut cache,
        &target,
        (width, height),
        &view,
        animation,
        chrome,
    );

    let rgba = read_pixels(&device, &queue, &texture, width, height, backend)?;
    let bench = bench.map(|(b, mut next_view)| {
        let (mut frame_times, mut paint_times, mut prepared) = (Vec::new(), Vec::new(), 0);
        let grid = painter.grid((width, height));
        let gap = Duration::from_secs_f64(1.0 / b.hz.max(1.0));
        let (start, cpu_start) = (Instant::now(), (b.cpu)());
        while start.elapsed().as_secs_f64() < b.seconds {
            let due = start + gap * frame_times.len() as u32;
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
            let began = Instant::now();
            let t = time + (began - start).as_secs_f64();
            let view = next_view(frame_times.len(), grid);
            cache.begin_frame();
            if painter.paint(
                &device,
                &queue,
                &mut cache,
                &target,
                (width, height),
                &view,
                animated.then_some(t),
                chrome,
            ) {
                prepared += 1;
            }
            paint_times.push(began.elapsed());
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            frame_times.push(began.elapsed());
        }
        let wall = start.elapsed();
        let cpu = (b.cpu)()
            .zip(cpu_start)
            .map(|(end, begin)| end.saturating_sub(begin));
        BenchReport::new(&frame_times, &paint_times, prepared, wall, cpu)
    });
    Ok(Picture {
        width,
        height,
        rgba,
        backend,
        adapter: info.name,
        bench,
    })
}

fn read_pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    backend: RenderBackend,
) -> Result<Vec<u8>, StartError> {
    let padded = padded_row(width);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("liminal-xiu snapshot pixels"),
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("liminal-xiu snapshot copy"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let (sent, mapped) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ = sent.send(result);
    });
    let fail = |why: String| StartError {
        failures: vec![(backend, why)],
    };
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| fail(format!("the snapshot was not drawn: {e}")))?;
    match mapped.recv() {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            return Err(fail(format!(
                "the snapshot's pixels could not be read: {e}"
            )));
        }
        Err(_) => return Err(fail("the snapshot's pixels never came".into())),
    }
    let rgba = {
        let view = buffer
            .get_mapped_range(..)
            .map_err(|e| fail(format!("the snapshot's pixels could not be read: {e:?}")))?;
        unpad(&view, width, height)
    };
    buffer.unmap();
    Ok(rgba)
}

/// An adapter and a device of one backend, without a surface.
fn device_for(
    backend: RenderBackend,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu_backends(backend);
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("no adapter: {e}"))?;
    let info = adapter.get_info();
    if !wgpu_backends(backend).contains(info.backend.into()) {
        return Err(format!("the adapter is {:?}, not {backend}", info.backend));
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&device_descriptor(&adapter)))
        .map_err(|e| format!("no device: {e}"))?;
    Ok((adapter, device, queue))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bench_report_gives_the_mean_the_99th_percentile_and_the_cpu() {
        let times: Vec<Duration> = (1..=100).map(Duration::from_millis).collect();
        let paints: Vec<Duration> = (1..=100).map(|_| Duration::from_micros(500)).collect();
        let r = BenchReport::new(
            &times,
            &paints,
            7,
            Duration::from_secs(10),
            Some(Duration::from_millis(250)),
        );
        assert_eq!(r.frames, 100);
        assert!((r.mean_ms - 50.5).abs() < 1e-9);
        assert_eq!((r.p99_ms, r.max_ms), (99.0, 100.0));
        assert!((r.cpu_percent().unwrap() - 2.5).abs() < 1e-9);
        assert!(r.line().contains("2.5% of one core"));
        assert!((r.paint_ms - 0.5).abs() < 1e-9);
        assert!(r.line().contains("the text prepared in 7 of them"));
        let none = BenchReport::new(&[], &[], 0, Duration::ZERO, None);
        assert_eq!(
            (none.frames, none.mean_ms, none.cpu_percent()),
            (0, 0.0, None)
        );
    }

    #[test]
    fn each_row_is_padded_to_256_bytes_and_unpadded_back() {
        assert_eq!(padded_row(64), 256);
        assert_eq!(padded_row(65), 512);
        assert_eq!(padded_row(960), 3840);
        // two rows of 2 pixels (8 bytes) each padded to 256
        let mut data = vec![0u8; 512];
        data[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        data[256..264].copy_from_slice(&[9, 10, 11, 12, 13, 14, 15, 16]);
        assert_eq!(unpad(&data, 2, 2), (1..=16).collect::<Vec<u8>>());
    }
}

#[cfg(test)]
mod cached_glyphs;
