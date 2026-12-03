//! The lines behind the text ([`xiu_core::mystify`]): each one a thin quad (two triangles) built
//! here on the CPU, in clip space, and drawn by a pipeline of its own in a pass before the text's,
//! blended over the background. A few hundred vertices a frame, one buffer written and one draw;
//! the overlay's circle ([`crate::toggle`]) is drawn in the same buffer, after the lines.

use wgpu::util::DeviceExt;
use xiu_core::mystify::Segment;

/// A vertex: its place in clip space and its colour (RGBA, not premultiplied).
pub const VERTEX_FLOATS: usize = 6;
const VERTEX_BYTES: u64 = (VERTEX_FLOATS * 4) as u64;

const SHADER: &str = "
struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) colour: vec4<f32>,
};

@vertex
fn vs(@location(0) position: vec2<f32>, @location(1) colour: vec4<f32>) -> Out {
    var out: Out;
    out.position = vec4<f32>(position, 0.0, 1.0);
    out.colour = colour;
    return out;
}

@fragment
fn fs(input: Out) -> @location(0) vec4<f32> {
    return input.colour;
}
";

/// The triangles for `segments` on a surface of `size` pixels, each line `width` pixels wide:
/// six vertices a line (x, y in clip space, then r, g, b, a), a line of no length skipped. On an
/// sRGB target the colours are given in linear light, so they show as on any other.
pub fn triangles(segments: &[Segment], width: f32, size: (u32, u32), srgb: bool) -> Vec<f32> {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let half = width.max(1.0) / 2.0;
    let clip = |x: f32, y: f32| [x / w * 2.0 - 1.0, 1.0 - y / h * 2.0];
    let mut out = Vec::with_capacity(segments.len() * 6 * VERTEX_FLOATS);
    for s in segments {
        let (dx, dy) = (s.to.0 - s.from.0, s.to.1 - s.from.1);
        let length = (dx * dx + dy * dy).sqrt();
        if length < f32::EPSILON {
            continue;
        }
        // across the line, half its width each way (pixel centres: +0.5)
        let (nx, ny) = (-dy / length * half, dx / length * half);
        let (ax, ay) = (s.from.0 + 0.5, s.from.1 + 0.5);
        let (bx, by) = (s.to.0 + 0.5, s.to.1 + 0.5);
        let corners = [
            clip(ax + nx, ay + ny),
            clip(ax - nx, ay - ny),
            clip(bx + nx, by + ny),
            clip(bx - nx, by - ny),
        ];
        let [r, g, b, a] = s.rgba;
        let rgba = if srgb {
            [linear(r), linear(g), linear(b), a]
        } else {
            [r, g, b, a]
        };
        for i in [0, 1, 2, 2, 1, 3] {
            out.extend_from_slice(&corners[i]);
            out.extend_from_slice(&rgba);
        }
    }
    out
}

/// An sRGB-encoded channel in linear light.
pub(crate) fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The pipeline and its vertex buffer, made for one texture format.
pub struct Backdrop {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    srgb: bool,
    vertices: u32,
}

impl Backdrop {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liminal-xiu backdrop"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("liminal-xiu backdrop"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("liminal-xiu backdrop"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: VERTEX_BYTES,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let buffer = Self::buffer(device, &[0.0; VERTEX_FLOATS * 6 * 96]);
        Backdrop {
            pipeline,
            buffer,
            srgb: format.is_srgb(),
            vertices: 0,
        }
    }

    fn buffer(device: &wgpu::Device, contents: &[f32]) -> wgpu::Buffer {
        let bytes: Vec<u8> = contents.iter().flat_map(|f| f.to_le_bytes()).collect();
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("liminal-xiu backdrop"),
            contents: &bytes,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        })
    }

    /// Whether the target is sRGB (its colours are then given in linear light).
    pub fn srgb(&self) -> bool {
        self.srgb
    }

    /// Puts `segments`' triangles in the buffer, then `after` (more triangles in the same vertex
    /// format: the overlay's circle), a larger buffer made when they outgrow it.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        segments: &[Segment],
        width: f32,
        size: (u32, u32),
        after: &[f32],
    ) {
        let mut floats = triangles(segments, width, size, self.srgb);
        floats.extend_from_slice(after);
        self.vertices = (floats.len() / VERTEX_FLOATS) as u32;
        if floats.is_empty() {
            return;
        }
        let bytes = (floats.len() * 4) as u64;
        if bytes > self.buffer.size() {
            self.buffer = Self::buffer(device, &floats);
        } else {
            let data: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
            queue.write_buffer(&self.buffer, 0, &data);
        }
    }

    /// Draws what was prepared.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.vertices == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..self.vertices, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(from: (f32, f32), to: (f32, f32)) -> Segment {
        Segment {
            from,
            to,
            rgba: [0.5, 0.25, 0.125, 0.5],
        }
    }

    #[test]
    fn a_line_is_two_triangles_across_its_width_in_clip_space() {
        // a horizontal line along the middle of a 100x100 surface, 2 px wide
        let v = triangles(&[seg((10.0, 49.5), (89.0, 49.5))], 2.0, (100, 100), false);
        assert_eq!(v.len(), 6 * VERTEX_FLOATS);
        let points: Vec<(f32, f32)> = v
            .chunks(VERTEX_FLOATS)
            .map(|c| (c[0] * 50.0 + 50.0, 50.0 - c[1] * 50.0))
            .collect();
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        // back in pixels: from x 10.5 to 89.5, y 1 px either side of 50
        assert!(points.iter().all(|p| close(p.0, 10.5) || close(p.0, 89.5)));
        assert!(points.iter().all(|p| close(p.1, 49.0) || close(p.1, 51.0)));
        assert!(
            v.chunks(VERTEX_FLOATS)
                .all(|c| c[2..] == [0.5, 0.25, 0.125, 0.5])
        );
    }

    #[test]
    fn a_line_of_no_length_draws_nothing_and_srgb_gets_linear_colours() {
        assert!(triangles(&[seg((5.0, 5.0), (5.0, 5.0))], 1.5, (10, 10), false).is_empty());
        let v = triangles(&[seg((0.0, 0.0), (9.0, 9.0))], 1.5, (10, 10), true);
        assert!((v[2] - linear(0.5)).abs() < 1e-6 && v[2] < 0.5);
        assert_eq!(v[5], 0.5, "alpha is not converted");
    }
}
