//! Instanced terminal quads. Each instance carries clip-space geometry and an atlas texel rectangle.
use crate::paint::CellQuad;
use wgpu::util::DeviceExt;
use xiu_glyphs::{GlyphCache, Kind, Placement};

const INSTANCE_BYTES: usize = 13 * 4;

pub(crate) struct Text {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    buffer: Option<wgpu::Buffer>,
    count: u32,
    srgb: bool,
}

impl Text {
    pub(crate) fn new(
        device: &wgpu::Device,
        cache: &GlyphCache,
        format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("text.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Xiu grid text"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: INSTANCE_BYTES as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0=>Float32x4, 1=>Float32x4, 2=>Float32x4, 3=>Uint32],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[("srgb_target", f64::from(format.is_srgb()))],
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            multisample: Default::default(),
            depth_stencil: None,
            multiview_mask: None,
            cache: None,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Xiu glyph atlases"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[Kind::Mask, Kind::Colour].map(|kind| wgpu::BindGroupEntry {
                binding: u32::from(kind == Kind::Colour),
                resource: wgpu::BindingResource::TextureView(
                    cache.view(device, kind).expect("same renderer device"),
                ),
            }),
        });
        Self {
            pipeline,
            bindings,
            buffer: None,
            count: 0,
            srgb: format.is_srgb(),
        }
    }

    pub(crate) fn instance(
        &self,
        bytes: &mut Vec<u8>,
        q: &CellQuad,
        size: (u32, u32),
        placement: Option<Placement>,
    ) {
        let (sx, sy) = (2. / size.0 as f32, -2. / size.1 as f32);
        let (origin, kind) = placement.map_or(([0, 0], 0u32), |p| {
            (p.origin, if p.kind == Kind::Mask { 1 } else { 2 })
        });
        let channel = |c: u8| {
            let c = f32::from(c) / 255.;
            if self.srgb {
                crate::backdrop::linear(c)
            } else {
                c
            }
        };
        let (r, g, b) = q.color;
        for v in [
            q.left * sx - 1.,
            q.top * sy + 1.,
            q.width * sx,
            q.height * sy,
            origin[0] as f32,
            origin[1] as f32,
            q.width,
            q.height,
            channel(r),
            channel(g),
            channel(b),
            1.,
        ] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&kind.to_le_bytes());
    }

    pub(crate) fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) {
        self.count = (bytes.len() / INSTANCE_BYTES) as u32;
        if bytes.is_empty() {
            return;
        }
        if let Some(buffer) = &self.buffer
            && buffer.size() >= bytes.len() as u64
        {
            queue.write_buffer(buffer, 0, bytes);
        } else {
            self.buffer = Some(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Xiu text instances"),
                    contents: bytes,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                }),
            );
        }
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.set_vertex_buffer(0, self.buffer.as_ref().unwrap().slice(..));
        pass.draw(0..4, 0..self.count);
    }
}
