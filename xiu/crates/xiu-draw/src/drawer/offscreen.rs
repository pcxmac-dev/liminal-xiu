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
        // Repeated multiplication and R8 quantization attenuate the partial edge.
        assert!(row[0] >= 250, "deeply clipped row {row:?}");
        assert_eq!(&row[4..8], &[0, 0, 0, 255]);
        assert_eq!(&row[12..16], &[255; 4]);
    }
}
