use super::*;

impl Drawer {
    /// Draw the whole document over white and return straight RGBA8. This convenience
    /// entry owns a complete frame. Submit any prior uses of the cache before calling.
    pub fn render_offscreen(
        &mut self,
        list: &DisplayList,
        scale: f32,
        cache: &mut GlyphCache,
        rasterizer: &mut dyn PageRasterizer,
        images: &mut dyn ImageSource,
    ) -> Result<(Rgba8Image, DrawReport), DrawError> {
        list.validate().map_err(DrawError::InvalidList)?;
        let size = [list.size.width, list.size.height].map(|v| (v * scale).ceil().max(1.) as u32);
        self.check_size(scale, size)?;
        cache.view(&self.device, Kind::Mask)?;
        let tex = texture(
            &self.device,
            "page readback target",
            size,
            PAGE_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let view = tex.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        cache.begin_frame();
        let report = self.draw_validated(
            list,
            scale,
            cache,
            rasterizer,
            images,
            Target {
                encoder: &mut encoder,
                view: &view,
                origin: [0.; 2],
                rect: None,
                size,
                format: PAGE_FORMAT,
                underlay: Some(Color::WHITE),
            },
        )?;
        // With the white underlay all pixels are opaque, so associated and straight
        // channels coincide even on partially covered edges.
        let pixels = self.read_pixels(encoder, &tex)?;
        Ok((
            Rgba8Image {
                width: size[0],
                height: size[1],
                pixels,
            },
            report,
        ))
    }

    fn read_pixels(
        &self,
        mut encoder: wgpu::CommandEncoder,
        tex: &wgpu::Texture,
    ) -> Result<Vec<u8>, DrawError> {
        let (width, height) = (tex.width(), tex.height());
        let row = width * 4;
        let stride = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("page readback rows"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(height),
                },
            },
            tex.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (send, recv) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = send.send(r);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| DrawError::Readback(e.to_string()))?;
        recv.recv()
            .map_err(|e| DrawError::Readback(e.to_string()))?
            .map_err(|e| DrawError::Readback(e.to_string()))?;
        let mut pixels = Vec::with_capacity(row as usize * height as usize);
        {
            let data = buffer
                .get_mapped_range(..)
                .map_err(|e| DrawError::Readback(format!("{e:?}")))?;
            for line in data.chunks_exact(stride as usize) {
                pixels.extend_from_slice(&line[..row as usize]);
            }
        }
        buffer.unmap();
        Ok(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lhtml_display_list::{DisplayItem, Rect, Size};

    /// Draw a page over an existing opaque blue scene and read the attachment.
    fn draw_viewport(
        drawer: &mut Drawer,
        cache: &mut GlyphCache,
        list: &DisplayList,
        size: [u32; 2],
        rect: Option<[u32; 4]>,
        scale: f32,
        scroll_y: f32,
    ) -> Vec<[u8; 4]> {
        let tex = texture(
            &drawer.device,
            "page viewport probe",
            size,
            PAGE_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let view = tex.create_view(&Default::default());
        let mut encoder = drawer.device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
        cache.begin_frame();
        drawer
            .draw(
                list,
                scale,
                cache,
                &mut (),
                &mut (),
                Target {
                    encoder: &mut encoder,
                    view: &view,
                    format: PAGE_FORMAT,
                    size,
                    rect,
                    origin: [0., scroll_y],
                    underlay: Some(Color::rgba(255, 0, 0, 128)),
                },
            )
            .unwrap();
        drawer
            .read_pixels(encoder, &tex)
            .unwrap()
            .as_chunks::<4>()
            .0
            .to_vec()
    }

    #[test]
    fn rectangle_matches_full_target_and_preserves_surroundings() {
        let Some(gpu) = crate::headless_device() else {
            return;
        };
        let mut drawer = Drawer::new(&gpu.device, &gpu.queue);
        let mut cache = GlyphCache::for_renderer(&gpu.device, &gpu.queue);
        let mut list = DisplayList::new(Size {
            width: 40.,
            height: 40.,
        });
        list.items = vec![
            DisplayItem::PushStackingContext {
                z_index: 0,
                opacity: 0.5,
            },
            DisplayItem::PushClip {
                rect: Rect::new(-1., 4.25, 44., 10.),
                radii: None,
            },
            DisplayItem::Rect {
                rect: Rect::new(-5., -5., 50., 50.),
                color: Color::BLACK,
                radii: None,
            },
            DisplayItem::PopClip,
            DisplayItem::PopStackingContext,
            DisplayItem::Rect {
                rect: Rect::new(30., 30., 20., 20.),
                color: Color::WHITE,
                radii: None,
            },
        ];
        let reference = draw_viewport(&mut drawer, &mut cache, &list, [40; 2], None, 1., 0.);
        assert_eq!(reference[0], [128, 0, 0, 128]);
        assert_eq!(reference[39 * 40 + 39], [255; 4]);
        assert_ne!(reference[8 * 40], reference[0]);
        let actual = draw_viewport(
            &mut drawer,
            &mut cache,
            &list,
            [64; 2],
            Some([10, 20, 40, 40]),
            1.,
            0.,
        );
        for y in 0..64 {
            for x in 0..64 {
                let expected = if (10..50).contains(&x) && (20..60).contains(&y) {
                    reference[(y - 20) * 40 + (x - 10)]
                } else {
                    [0, 0, 255, 255]
                };
                assert_eq!(actual[y * 64 + x], expected, "pixel ({x}, {y})");
            }
        }
    }

    #[test]
    fn rectangle_scroll_moves_by_css_origin_times_scale() {
        let Some(gpu) = crate::headless_device() else {
            return;
        };
        let mut drawer = Drawer::new(&gpu.device, &gpu.queue);
        let mut cache = GlyphCache::for_renderer(&gpu.device, &gpu.queue);
        let mut list = DisplayList::new(Size {
            width: 40.,
            height: 250.,
        });
        list.items.push(DisplayItem::Rect {
            rect: Rect::new(0., 102., 6., 4.),
            color: Color::WHITE,
            radii: None,
        });
        for scale in [1, 2] {
            for scroll in [0, 100] {
                let actual = draw_viewport(
                    &mut drawer,
                    &mut cache,
                    &list,
                    [40, 260],
                    Some([5, 7, 20, 235]),
                    scale as f32,
                    scroll as f32,
                );
                let rows: Vec<_> = (0..260)
                    .filter(|&y| actual[y * 40 + 6] == [255; 4])
                    .collect();
                let top = 7 + (102 - scroll) * scale;
                assert_eq!(
                    rows,
                    (top..top + 4 * scale).collect::<Vec<_>>(),
                    "scroll {scroll}, scale {scale}"
                );
            }
        }
    }

    #[test]
    fn scrolled_draws_in_one_submit_keep_underlay_and_own_uniforms() {
        let Some(gpu) = crate::headless_device() else {
            return;
        };
        let size = [4, 2];
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let tex = texture(
            &gpu.device,
            "scroll probe",
            size,
            format,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let view = tex.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let mut drawer = Drawer::new(&gpu.device, &gpu.queue);
        let mut cache = GlyphCache::for_renderer(&gpu.device, &gpu.queue);
        cache.begin_frame();
        for (x, color, underlay) in [
            (14., Color::rgba(255, 0, 0, 255), Some(Color::WHITE)),
            (15., Color::rgba(0, 0, 255, 255), None),
        ] {
            let mut list = DisplayList::new(Size {
                width: 200.,
                height: 100.,
            });
            list.items.push(DisplayItem::Rect {
                rect: Rect::new(x, 23., 1., 2.),
                color,
                radii: None,
            });
            drawer
                .draw(
                    &list,
                    1.,
                    &mut cache,
                    &mut (),
                    &mut (),
                    Target {
                        encoder: &mut encoder,
                        view: &view,
                        format,
                        size,
                        origin: [13., 23.],
                        rect: None,
                        underlay,
                    },
                )
                .unwrap();
        }
        let raw = drawer.read_pixels(encoder, &tex).unwrap();
        let row = [
            [255, 255, 255, 255],
            [0, 0, 255, 255],
            [255, 0, 0, 255],
            [255, 255, 255, 255],
        ]
        .concat();
        assert_eq!(raw, row.repeat(2));
    }

    #[test]
    fn fractional_clips_intersect_before_modulating_paint() {
        let Some(gpu) = crate::headless_device() else {
            return;
        };
        let mut drawer = Drawer::new(&gpu.device, &gpu.queue);
        let mut cache = GlyphCache::for_renderer(&gpu.device, &gpu.queue);
        let mut list = DisplayList::new(Size {
            width: 4.,
            height: 1.,
        });
        for x in [0.25, 0.5] {
            list.items.push(DisplayItem::PushClip {
                rect: Rect::new(x, 0., 2., 1.),
                radii: None,
            });
        }
        list.items.extend([
            DisplayItem::Rect {
                rect: Rect::new(0., 0., 4., 1.),
                color: Color::rgba(0, 0, 0, 128),
                radii: None,
            },
            DisplayItem::PopClip,
            DisplayItem::PopClip,
        ]);
        let (image, _) = drawer
            .render_offscreen(&list, 1., &mut cache, &mut (), &mut ())
            .unwrap();
        // The child limits the left edge, the parent the right. Apply alpha
        // 128 to the resulting coverages (1/2, 1, 1/4, 0) just once.
        for (pixel, grey) in image
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip([191, 127, 223, 255])
        {
            assert!(pixel[0].abs_diff(grey) <= 1, "{pixel:?}, expected {grey}");
        }
    }

    #[test]
    fn deep_clip_intersections_and_invalid_images_are_bounded() {
        use lhtml_display_list::{ImageDescriptor, ImageIndex, MAX_DEPTH};
        let Some(gpu) = crate::headless_device() else {
            return;
        };
        let mut drawer = Drawer::new(&gpu.device, &gpu.queue);
        let mut cache = GlyphCache::for_renderer(&gpu.device, &gpu.queue);
        let mut list = DisplayList::new(Size {
            width: 4.,
            height: 4.,
        });
        let clip = DisplayItem::PushClip {
            rect: Rect::new(0.25, 0., 2., 4.),
            radii: None,
        };
        list.items = vec![clip; MAX_DEPTH];
        list.items.push(DisplayItem::Rect {
            rect: Rect::new(0., 0., 4., 4.),
            color: Color::BLACK,
            radii: None,
        });
        list.items.extend(vec![DisplayItem::PopClip; MAX_DEPTH]);
        list.images.push(ImageDescriptor {
            url: "image".into(),
            media_type: None,
            width: 1,
            height: 1,
            fingerprint: None,
        });
        let image = DisplayItem::Image {
            image: ImageIndex(0),
            rect: Rect::new(0., 0., 4., 4.),
            rendering: Default::default(),
        };
        list.items.extend([image.clone(), image]);
        let mut calls = 0;
        let (result, report) = drawer
            .render_offscreen(&list, 1., &mut cache, &mut (), &mut |_| {
                calls += 1;
                Some(Rgba8Image {
                    width: u32::MAX,
                    height: u32::MAX,
                    pixels: vec![],
                })
            })
            .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(report.skipped.image_limit, 2);
        let row = &result.pixels[16..32];
        // Intersecting a clip with itself must preserve both fractional edges.
        // Black over white at 3/4 and 1/4 coverage gives the single-clip greys.
        assert!(row[0].abs_diff(64) <= 2, "deeply clipped row {row:?}");
        assert_eq!(&row[4..8], &[0, 0, 0, 255]);
        assert!(row[8].abs_diff(191) <= 2, "deeply clipped row {row:?}");
        assert_eq!(&row[12..16], &[255; 4]);
    }
}
