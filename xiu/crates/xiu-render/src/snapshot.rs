//! The shell drawn off-screen, without a window: the same renderers in the same order (Vulkan,
//! then OpenGL), the same painter, onto a texture whose pixels are read back. It is how Xiu's
//! drawing is checked on a computer whose screen cannot be looked at (locked, or none).

use xiu_core::RenderBackend;
use xiu_core::grid::fit_surface;
use xiu_core::shell::View;

use crate::glyphs::GlyphSource;
use crate::paint::Painter;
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

/// Draws a snapshot of `size` (within the device's largest texture) at `scale`: the first
/// renderer of `order` that gives an adapter and a device draws the view that `view_for` makes,
/// given that renderer, its adapter's name and the grid's columns and rows, with whether the
/// animation runs behind it: then drawn as it is `time` seconds in (the same picture each time).
pub fn snapshot(
    order: &[RenderBackend],
    size: (u32, u32),
    scale: f64,
    time: f64,
    glyphs: Box<dyn GlyphSource>,
    view_for: impl FnOnce(RenderBackend, &str, (usize, usize)) -> (View, bool),
) -> Result<Picture, StartError> {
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
    let mut painter = Painter::new(&device, &queue, FORMAT, glyphs, scale);
    let (view, animated) = view_for(backend, &info.name, painter.grid((width, height)));
    let animation = animated.then_some(time);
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
    painter.paint(&device, &queue, &target, (width, height), &view, animation);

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
            texture: &texture,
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
    Ok(Picture {
        width,
        height,
        rgba,
        backend,
        adapter: info.name,
    })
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
