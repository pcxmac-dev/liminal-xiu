//! Last GPU pass. Rectangles are in surface pixels and the terminal and the
//! chrome resolve masks through the same face selection, strike and D48 atlas.
use super::{Painter, colour_pass};
use crate::glyphs::{Face, GlyphSource, bitmap_for, key_for, strike};
use xiu_core::controls::menu_target;
use xiu_core::grid::CellSize;
use xiu_core::menu::{self, Anchor, Identity, Layout, Menu, Rect};
use xiu_draw::text::{Quad, Text};
use xiu_glyphs::{GlyphCache, GlyphKey, Strike};
use xiu_scheme::Theme;
use xiu_term::width::Widths;

#[derive(Clone, Copy, Default)]
pub struct Widgets<'a> {
    pub menu: Option<(&'a Menu, &'a Layout)>,
    pub status: Option<&'a str>,
    pub flash: bool,
}

const PANEL: [u8; 3] = [28, 33, 42];
const FOCUS: [u8; 3] = [48, 77, 109];
const INK: [u8; 3] = [240, 241, 244];
const DIM: [u8; 3] = [164, 169, 177];
const MARK: [u8; 3] = [255, 95, 87];

pub(crate) fn menu_layout(menu: &Menu, size: (u32, u32), cell: CellSize, scale: f64) -> Layout {
    let anchor = match menu.identity {
        Identity::Menu => {
            let (x, _, _, bottom) = menu_target(scale);
            Anchor::Below {
                x: x.floor() as u32,
                y: bottom.ceil() as u32,
            }
        }
        Identity::Reserved(_) => Anchor::Center,
    };
    menu::layout(menu, size, cell, scale, anchor, |c| {
        Widths::default().width(c)
    })
}

struct Labels<'a> {
    device: &'a wgpu::Device,
    cache: &'a mut GlyphCache,
    source: &'a mut dyn GlyphSource,
    strike: Strike,
    cell: CellSize,
    srgb: bool,
    quads: Vec<Quad>,
}

impl Labels<'_> {
    fn tint(&self, rgb: [u8; 3], alpha: f32) -> [f32; 4] {
        let [r, g, b] = Theme::colour(rgb, self.srgb);
        [r, g, b, alpha]
    }

    fn fill(&mut self, rect: Rect, rgb: [u8; 3], alpha: f32) {
        self.quads.push(Quad {
            rect: [rect.x, rect.y, rect.width, rect.height].map(|n| n as f32),
            tint: self.tint(rgb, alpha),
            placement: None,
        });
    }

    // Emit only whole cells inside the clipping rectangle. Combining scalars
    // with zero column advance belong to the preceding scalar’s mask.
    fn label(&mut self, rect: Rect, text: &str, face: Face, rgb: [u8; 3]) {
        if rect.height < self.cell.height {
            return;
        }
        let y = rect.y + (rect.height - self.cell.height) / 2;
        let mut x = rect.x;
        let widths = Widths::default();
        let mut chars = text.char_indices().peekable();
        while let Some((start, c)) = chars.next() {
            let span = widths.width(c) as u32 * self.cell.width;
            if span == 0 {
                continue;
            }
            if span > (rect.x + rect.width).saturating_sub(x) {
                break;
            }
            while chars.next_if(|(_, c)| widths.width(*c) == 0).is_some() {}
            let end = chars.peek().map_or(text.len(), |(i, _)| *i);
            if !c.is_whitespace() {
                let label = &text[start..end];
                let key = key_for(
                    self.source,
                    self.strike,
                    label,
                    [span as u16, self.cell.height as u16],
                    face,
                );
                if let Ok(p) = self.cache.get(self.device, &key, &mut |k: &GlyphKey| {
                    bitmap_for(self.source, label, k, face)
                }) {
                    self.quads.push(Quad {
                        rect: [x, y, span, self.cell.height].map(|n| n as f32),
                        placement: Some(p),
                        tint: self.tint(rgb, 1.),
                    });
                }
            }
            x += span;
        }
    }

    fn panel(&mut self, menu: &Menu, layout: &Layout) {
        self.fill(layout.panel, PANEL, 1.);
        self.fill(layout.focus, FOCUS, 1.);
        for (rect, line) in layout.title.iter().zip(&layout.title_text) {
            self.label(*rect, line, Face::Regular, INK);
        }
        let inset = self.cell.width.min(layout.panel.width / 8);
        if matches!(menu.identity, Identity::Reserved(_))
            && let Some(first) = layout.title.first()
        {
            self.label(
                Rect {
                    x: layout.panel.x + inset,
                    width: self.cell.width,
                    ..*first
                },
                "λ",
                Face::Italic,
                MARK,
            );
        }
        for ((item, row), lines) in menu.items[layout.first_item..]
            .iter()
            .zip(&layout.rows)
            .zip(&layout.row_text)
        {
            let rect = Rect {
                x: row.x + inset,
                width: row.width.saturating_sub(2 * inset),
                ..*row
            };
            let ink = if item.enabled.is_ok() { INK } else { DIM };
            let h = self.cell.height;
            let y = rect.y + rect.height.saturating_sub(h * lines.len() as u32) / 2;
            for (i, line) in lines.iter().enumerate().take((rect.height / h) as usize) {
                self.label(
                    Rect {
                        y: y + i as u32 * h,
                        height: h,
                        ..rect
                    },
                    line,
                    Face::Regular,
                    ink,
                );
            }
        }
    }
}

impl Painter {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_widgets(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &mut GlyphCache,
        target: &wgpu::TextureView,
        size: (u32, u32),
        widgets: Widgets<'_>,
    ) {
        if widgets.menu.is_none()
            && widgets.status.is_none()
            && !widgets.flash
            && self.scrollbar.is_none()
        {
            return;
        }
        let cell = self.cell();
        let top = self.margins().top.min(size.1);
        let area = Rect {
            x: 0,
            y: top,
            width: size.0,
            height: size.1 - top,
        };
        let mut labels = Labels {
            device,
            cache,
            strike: strike(self.glyphs.as_ref(), self.scale),
            cell,
            srgb: self.format.is_srgb(),
            source: self.glyphs.as_mut(),
            quads: Vec::new(),
        };
        let layers = self.widget_layers.get_or_insert_with(|| {
            std::array::from_fn(|_| Text::new(device, labels.cache, self.format))
        });
        if let Some(thumb) = self.scrollbar {
            labels.fill(thumb, DIM, 1.);
        }
        if widgets.flash {
            labels.fill(area, [255, 224, 153], 0.24);
        }
        if let Some(status) = widgets.status {
            let h = cell.height.min(area.height);
            let band = Rect {
                x: 0,
                y: size.1 - h,
                width: size.0,
                height: h,
            };
            labels.fill(band, PANEL, 1.);
            labels.label(band, status, Face::Regular, INK);
        }
        layers[0].upload_terminal(
            device,
            queue,
            labels.cache,
            size,
            std::mem::take(&mut labels.quads),
        );
        if let Some((menu, layout)) = widgets.menu {
            labels.panel(menu, layout);
            layers[1].upload_terminal(device, queue, labels.cache, size, labels.quads);
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Xiu chrome"),
        });
        {
            let mut pass = colour_pass(&mut encoder, "window chrome", target, wgpu::LoadOp::Load);
            layers[0].draw(&mut pass);
            if let Some((_, layout)) = widgets.menu {
                let r = layout.panel;
                if r.width > 0 && r.height > 0 {
                    pass.set_scissor_rect(r.x, r.y, r.width, r.height);
                    layers[1].draw(&mut pass);
                }
            }
        }
        queue.submit([encoder.finish()]);
    }
}
