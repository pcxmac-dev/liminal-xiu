//! Axis-aligned solid and atlas quads. Terminal cells can be grouped by atlas page.
use std::{collections::HashMap, ops::Range};
use wgpu::util::DeviceExt;
use xiu_glyphs::{GlyphCache, Kind, Placement};

const INSTANCE_BYTES: usize = 13 * 4;
type Binding = (Kind, usize);
type Batch = (Binding, Range<u32>);

/// An axis-aligned quad in target pixels.
pub struct Quad {
    /// Left, top, width and height. A glyph draws one atlas texel per target pixel.
    pub rect: [f32; 4],
    /// Straight RGBA channels in 0..=1. Supply linear RGB for an sRGB attachment.
    /// Mask coverage scales alpha. Colour glyphs use their own RGBA.
    pub tint: [f32; 4],
    /// Atlas texels for a glyph, or `None` for a solid box.
    pub placement: Option<Placement>,
}

impl Quad {
    fn write_instance(&self, bytes: &mut Vec<u8>, size: (u32, u32)) {
        let (sx, sy) = (2. / size.0 as f32, -2. / size.1 as f32);
        let [left, top, width, height] = self.rect;
        let (origin, kind) = self.placement.map_or(([0, 0], 0u32), |p| {
            (p.origin, if p.kind == Kind::Mask { 1 } else { 2 })
        });
        for v in [
            left * sx - 1.,
            top * sy + 1.,
            width * sx,
            height * sy,
            origin[0] as f32,
            origin[1] as f32,
            width,
            height,
        ]
        .into_iter()
        .chain(self.tint)
        {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&kind.to_le_bytes());
    }
}

/// Solid boxes share (Mask, 0) with the first page's glyphs. Kind::Mask sorts first,
/// and appending within each bucket keeps boxes submitted before glyphs underneath them.
fn terminal_batches(
    size: (u32, u32),
    quads: impl IntoIterator<Item = Quad>,
) -> (Vec<u8>, Vec<Batch>) {
    let mut buckets: Vec<(Binding, Vec<u8>)> = Vec::new();
    for q in quads {
        let binding = q.placement.map_or((Kind::Mask, 0), |p| (p.kind, p.page));
        let index = buckets
            .binary_search_by_key(&binding, |b| b.0)
            .unwrap_or_else(|index| {
                buckets.insert(index, (binding, Vec::new()));
                index
            });
        q.write_instance(&mut buckets[index].1, size);
    }
    let mut bytes = Vec::with_capacity(buckets.iter().map(|(_, data)| data.len()).sum());
    let mut batches = Vec::with_capacity(buckets.len());
    for (binding, bucket) in buckets {
        let start = (bytes.len() / INSTANCE_BYTES) as u32;
        bytes.extend_from_slice(&bucket);
        let end = (bytes.len() / INSTANCE_BYTES) as u32;
        batches.push((binding, start..end));
    }
    (bytes, batches)
}

/// The pipeline, atlas bindings and GPU instance buffer for axis-aligned quads.
pub struct Text {
    pipeline: wgpu::RenderPipeline,
    bindings: HashMap<Binding, wgpu::BindGroup>,
    batches: Vec<Batch>,
    buffer: Option<wgpu::Buffer>,
}

impl Text {
    /// Builds the pipeline for this cache's device and the render target's format.
    pub fn new(device: &wgpu::Device, cache: &GlyphCache, format: wgpu::TextureFormat) -> Self {
        Self::with_shader(
            device,
            cache,
            format,
            concat!(
                include_str!("text.wgsl"),
                "@fragment fn fs(v: Vertex) -> @location(0) vec4f ",
                include_str!("text_colour.wgsl"),
            ),
        )
    }

    fn with_shader(
        device: &wgpu::Device,
        cache: &GlyphCache,
        format: wgpu::TextureFormat,
        source: &'static str,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("text.wgsl"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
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
        let bindings = HashMap::from([(
            (Kind::Mask, 0),
            Self::bind(device, cache, &pipeline, Kind::Mask, 0),
        )]);
        Self {
            pipeline,
            bindings,
            batches: Vec::new(),
            buffer: None,
        }
    }

    fn bind(
        device: &wgpu::Device,
        cache: &GlyphCache,
        pipeline: &wgpu::RenderPipeline,
        selected: Kind,
        page: usize,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Xiu glyph atlases"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[Kind::Mask, Kind::Colour].map(|kind| wgpu::BindGroupEntry {
                binding: u32::from(kind == Kind::Colour),
                resource: wgpu::BindingResource::TextureView(
                    cache
                        .page_view(device, kind, if selected == kind { page } else { 0 })
                        .expect("same renderer device"),
                ),
            }),
        })
    }

    /// Groups non-overlapping terminal glyphs by atlas page. Submit solid boxes first.
    /// Use the same atlas cache as in [`Self::new`]. Placements must stay pinned in it
    /// until this frame is submitted.
    pub fn upload_terminal(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &GlyphCache,
        size: (u32, u32),
        quads: impl IntoIterator<Item = Quad>,
    ) {
        let (bytes, batches) = terminal_batches(size, quads);
        self.batches = batches;
        for &((kind, page), _) in &self.batches {
            self.bindings
                .entry((kind, page))
                .or_insert_with(|| Self::bind(device, cache, &self.pipeline, kind, page));
        }
        if bytes.is_empty() {
            return;
        }
        if let Some(buffer) = &self.buffer
            && buffer.size() >= bytes.len() as u64
        {
            queue.write_buffer(buffer, 0, &bytes);
        } else {
            self.buffer = Some(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Xiu text instances"),
                    contents: &bytes,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                }),
            );
        }
    }

    /// Draws the most recently uploaded quads, one offset-rebound draw per atlas binding.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.batches.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        let buffer = self.buffer.as_ref().unwrap();
        self.draw_batches(pass, buffer, &self.batches);
    }

    fn draw_batches(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        buffer: &wgpu::Buffer,
        batches: &[Batch],
    ) {
        for (binding, range) in batches {
            pass.set_bind_group(0, &self.bindings[binding], &[]);
            let offset = u64::from(range.start) * INSTANCE_BYTES as u64;
            pass.set_vertex_buffer(0, buffer.slice(offset..));
            pass.draw(0..4, 0..range.end - range.start);
        }
    }
}

#[cfg(feature = "display-list")]
mod page {
    use super::*;

    /// One immutable allocation. Recording another upload or draw in the same submit
    /// cannot replace the instance bytes or mask origin referenced by an earlier pass.
    pub(crate) struct PageUpload {
        buffer: wgpu::Buffer,
        clip: wgpu::BindGroup,
        batches: Vec<Batch>,
    }

    impl PageUpload {
        pub(crate) fn batches(&self) -> usize {
            self.batches.len()
        }
    }

    impl Text {
        pub(crate) fn new_page(
            device: &wgpu::Device,
            cache: &GlyphCache,
            format: wgpu::TextureFormat,
        ) -> Self {
            Self::with_shader(
                device,
                cache,
                format,
                concat!(
                    include_str!("text.wgsl"),
                    "fn glyph_colour(v: Vertex) -> vec4f ",
                    include_str!("text_colour.wgsl"),
                    include_str!("page_clip.wgsl"),
                ),
            )
        }

        /// Bytes in this allocation, including its immutable clip uniform.
        pub(crate) fn page_bytes(count: usize) -> usize {
            count.saturating_mul(INSTANCE_BYTES).saturating_add(16)
        }

        pub(crate) fn upload_page(
            &mut self,
            device: &wgpu::Device,
            cache: &GlyphCache,
            size: (u32, u32),
            quads: &[Quad],
            target_origin: [u32; 2],
            mask: Option<(&wgpu::TextureView, [u32; 2])>,
        ) -> PageUpload {
            let mut bytes = Vec::with_capacity(quads.len() * INSTANCE_BYTES);
            let mut batches: Vec<Batch> = Vec::new();
            for (i, quad) in quads.iter().enumerate() {
                let binding = quad.placement.map_or((Kind::Mask, 0), |p| (p.kind, p.page));
                if let Some((last, range)) = batches.last_mut()
                    && *last == binding
                {
                    range.end += 1;
                } else {
                    self.bindings.entry(binding).or_insert_with(|| {
                        Self::bind(device, cache, &self.pipeline, binding.0, binding.1)
                    });
                    batches.push((binding, i as u32..i as u32 + 1));
                }
                quad.write_instance(&mut bytes, size);
            }
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Xiu page text instances"),
                contents: &bytes,
                usage: wgpu::BufferUsages::VERTEX,
            });
            let (view, offset) = if let Some((view, origin)) = mask {
                (
                    view,
                    [
                        target_origin[0] as i32 - origin[0] as i32,
                        target_origin[1] as i32 - origin[1] as i32,
                        1,
                        0,
                    ],
                )
            } else {
                (
                    cache
                        .view(device, Kind::Mask)
                        .expect("same renderer device"),
                    [0; 4],
                )
            };
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Xiu glyph mask origin"),
                contents: &offset.map(i32::to_le_bytes).concat(),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let clip = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Xiu glyph coverage clip"),
                layout: &self.pipeline.get_bind_group_layout(1),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            });
            PageUpload {
                buffer,
                clip,
                batches,
            }
        }

        pub(crate) fn draw_page(&self, pass: &mut wgpu::RenderPass<'_>, upload: &PageUpload) {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(1, &upload.clip, &[]);
            self.draw_batches(pass, &upload.buffer, &upload.batches);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaved_terminal_pages_draw_once_per_binding() {
        use Kind::{Colour, Mask};

        let glyph = |kind, page, x| Placement {
            kind,
            page,
            origin: [x, 0],
            size: [1, 1],
            left: 0,
            top: 0,
        };
        let placements = [
            None, // solid box underneath the glyphs
            Some(glyph(Mask, 2, 1)),
            Some(glyph(Mask, 1, 2)),
            Some(glyph(Colour, 0, 3)),
            Some(glyph(Mask, 0, 4)),
            Some(glyph(Mask, 2, 5)),
            Some(glyph(Mask, 0, 6)),
            Some(glyph(Mask, 1, 7)),
        ];
        let quad = |placement| Quad {
            placement,
            rect: [0., 0., 1., 1.],
            tint: [1.; 4],
        };
        let (bytes, batches) = terminal_batches((8, 1), placements.map(quad));
        assert_eq!(
            batches,
            [
                ((Mask, 0), 0..3),
                ((Mask, 1), 3..5),
                ((Mask, 2), 5..7),
                ((Colour, 0), 7..8),
            ]
        );
        // Each atlas x identifies the original quad; the solid box has x zero.
        let atlas_x: Vec<_> = bytes
            .as_chunks::<INSTANCE_BYTES>()
            .0
            .iter()
            .map(|instance| f32::from_le_bytes(instance[16..20].try_into().unwrap()) as u32)
            .collect();
        assert_eq!(atlas_x, [0, 4, 6, 2, 7, 1, 5, 3]);

        // Without a cursor or underline, input starts on page two. Page zero still draws first.
        let masks = placements
            .into_iter()
            .filter(|p| p.is_some_and(|p| p.kind == Mask));
        let (_, batches) = terminal_batches((8, 1), masks.map(quad));
        assert_eq!(
            batches,
            [((Mask, 0), 0..2), ((Mask, 1), 2..4), ((Mask, 2), 4..6)]
        );
    }
}
