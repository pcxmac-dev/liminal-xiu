use super::*;
use wgpu::util::DeviceExt;
use xiu_glyphs::{disk::DiskStore, *};

fn draw(
    backend: RenderBackend,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cache: &GlyphCache,
    places: [Placement; 2],
) -> Vec<u8> {
    let shader = device.create_shader_module(wgpu::include_wgsl!("cached_glyphs.wgsl"));
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("glyph cache snapshot"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 8,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0=>Uint32x2],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(FORMAT.into())],
        }),
        primitive: Default::default(),
        multisample: Default::default(),
        depth_stencil: None,
        multiview_mask: None,
        cache: None,
    });
    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    cache.view(device, Kind::Mask).unwrap(),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(
                    cache.view(device, Kind::Colour).unwrap(),
                ),
            },
        ],
    });
    let coords: Vec<_> = places
        .iter()
        .flat_map(|p| p.origin)
        .flat_map(u32::to_le_bytes)
        .collect();
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &coords,
        usage: wgpu::BufferUsages::VERTEX,
    });
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 32,
            height: 8,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..6, 0..2);
    }
    queue.submit([encoder.finish()]);
    read_pixels(device, queue, &target, 32, 8, backend).unwrap()
}

#[test]
fn cached_quads_survive_eviction_and_warm_start() {
    let Some((backend, (adapter, device, queue))) = [RenderBackend::Vulkan, RenderBackend::Gl]
        .into_iter()
        .find_map(|backend| match device_for(backend) {
            Ok(tuple) => Some((backend, tuple)),
            Err(e) if e.starts_with("no adapter:") => None,
            Err(e) => panic!("{backend}: {e}"),
        })
    else {
        eprintln!("Skipping cached quad snapshot: no Vulkan or GL adapter");
        return;
    };
    let base = std::env::temp_dir().join(format!(
        "xiu-gpu-glyphs-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let device = std::sync::Arc::new(device);
    let store = DiskStore::open(&base).unwrap();
    let mut cache = GlyphCache::new(&device, &queue, 5 * 16 * 16).unwrap();
    cache
        .enable_persistence(DiskStore::open(&base).unwrap())
        .unwrap();
    let terminal = GlyphKey {
        strike: Strike {
            raster_version: RasterVersion::Terminal(crate::glyphs::TERMINAL_RASTER_VERSION),
            face_hash: face_hash(b"snapshot"),
            face_index: 0,
            pixel_size_bits: 16f32.to_bits(),
            scale_bits: 1f64.to_bits(),
        },
        glyph: Glyph::Terminal {
            grapheme: "$".into(),
            cell: [16, 8],
        },
        kind: Kind::Mask,
        subpixel_x: 0,
        subpixel_y: 0,
        synthetic_bold: false,
        oblique_degrees_bits: 0,
        variations: Box::default(),
    };
    let page = GlyphKey {
        strike: Strike {
            raster_version: RasterVersion::Page(1),
            ..terminal.strike
        },
        glyph: Glyph::Font(1),
        kind: Kind::Colour,
        ..terminal.clone()
    };
    let next = GlyphKey {
        glyph: Glyph::Font(2),
        ..page.clone()
    };
    let mut raster = |key: &GlyphKey| {
        let pixels: Vec<_> = match key.glyph {
            Glyph::Terminal { .. } => (0..128).collect(),
            Glyph::Font(id) => (0..128).flat_map(|i| [id as u8, i, 50, 180]).collect(),
        };
        Some(Bitmap {
            width: 16,
            height: 8,
            left: -2,
            top: 6,
            pixels: pixels.into(),
        })
    };
    let mut miss = |_: &GlyphKey| -> Option<Bitmap> { panic!("unexpected rasterization") };
    let mask = cache.get(&device, &terminal, &mut raster).unwrap();
    let first = cache.get(&device, &page, &mut raster).unwrap();
    assert_eq!(
        cache.get(&device, &next, &mut raster),
        Err(CacheError::Full)
    );
    let check = |image: Vec<u8>, id: u8| {
        for y in 0..8 {
            for x in 0..32 {
                let i = (y * 16 + x % 16) as u8;
                assert_eq!(
                    image[(y * 32 + x) * 4..][..4],
                    if x < 16 {
                        [255, 255, 255, i]
                    } else {
                        [id, i, 50, 180]
                    }
                );
            }
        }
    };
    check(draw(backend, &device, &queue, &cache, [mask, first]), 1);
    cache.begin_frame();
    let second = cache.get(&device, &next, &mut raster).unwrap();
    assert_eq!(second.origin, first.origin);
    let mask = cache.get(&device, &terminal, &mut miss).unwrap();
    check(draw(backend, &device, &queue, &cache, [mask, second]), 2);
    drop(cache); // normal exit flushes on the persistence thread
    let warm = store.load(&[terminal.strike, page.strike]).unwrap();
    let mut cold = GlyphCache::new(&device, &queue, 5 * 16 * 16).unwrap();
    let report = warm.upload(&device, &mut cold).unwrap();
    assert_eq!((report.loaded, report.full), (2, 0));
    cold.begin_frame();
    let mask = cold.get(&device, &terminal, &mut miss).unwrap();
    let colour = cold.get(&device, &next, &mut miss).unwrap();
    assert_eq!((colour.left, colour.top), (-2, 6));
    check(draw(backend, &device, &queue, &cold, [mask, colour]), 2);
    let (_, other, _) = device_for(backend).unwrap();
    assert_eq!(
        cold.get(&other, &terminal, &mut miss),
        Err(CacheError::WrongDevice)
    );
    eprintln!(
        "{backend} on {}: 2 glyphs read in {:?}, upload queued in {:?}",
        adapter.get_info().name,
        report.read_time,
        report.upload_time
    );
    drop(cold);
    measure_full_preload(&device, &queue, &base.join("bulk"), terminal);
    drop(store);
    std::fs::remove_dir_all(base).unwrap();
}

fn measure_full_preload(
    device: &std::sync::Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    base: &std::path::Path,
    mut key: GlyphKey,
) {
    let store = DiskStore::open(base).unwrap();
    let mut cache = GlyphCache::new(device, queue, DEFAULT_GPU_BYTES).unwrap();
    let mut raster = |k: &GlyphKey| {
        Some(Bitmap {
            width: 32,
            height: 32,
            left: 0,
            top: 24,
            pixels: vec![210; 32 * 32 * if k.kind == Kind::Mask { 1 } else { 4 }].into(),
        })
    };
    let terminal = key.strike;
    let page = Strike {
        raster_version: RasterVersion::Page(1),
        ..terminal
    };
    for id in 0..64 {
        key.strike = terminal;
        key.kind = Kind::Mask;
        key.glyph = Glyph::Terminal {
            grapheme: char::from_u32(32 + id).unwrap().to_string().into(),
            cell: [32, 32],
        };
        cache.get(device, &key, &mut raster).unwrap();
        key.kind = Kind::Colour;
        key.strike = page;
        key.glyph = Glyph::Font(id);
        cache.get(device, &key, &mut raster).unwrap();
    }
    cache
        .enable_persistence(DiskStore::open(base).unwrap())
        .unwrap();
    cache.finish_persistence().unwrap();
    drop(cache);
    let warm = store.load(&[terminal, page]).unwrap();
    let mut cache = GlyphCache::new(device, queue, DEFAULT_GPU_BYTES).unwrap();
    let start = Instant::now();
    let report = warm.upload(device, &mut cache).unwrap();
    assert_eq!((report.loaded, report.full), (128, 0));
    queue.submit([]);
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    eprintln!(
        "128 mixed 32x32 glyphs: read {:?}, upload queued {:?}, upload through GPU completion {:?}",
        report.read_time,
        report.upload_time,
        start.elapsed()
    );
}
