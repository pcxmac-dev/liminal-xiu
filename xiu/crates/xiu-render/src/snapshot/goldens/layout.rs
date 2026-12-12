//! §9.1. Keep the terminal's layout and history independent of panel resolution.
use super::{
    BLACK, HeadlessDevice, TestConsole, compare::pending_reference, headless_device, pixel, term,
};
use crate::TermExtras;
use crate::glyphs::{FontSource, GlyphSource};
use crate::paint::Painter;
use crate::snapshot::{FORMAT, console_fixture::StandIn};
use std::{cell::Cell, rc::Rc};
use xiu_core::grid::CellSize;
use xiu_core::scene::{Chord, Input, Scene};
use xiu_glyphs::{GlyphCache, Kind};
use xiu_term::{Term, cell::Cell as TermCell, grid::Row};

// A unique colour at each end of the history, plus a fully occupied, labelled row.
fn colour(row: usize) -> [u8; 4] {
    [
        32 + (row * 13 % 160) as u8,
        48 + (row % 128) as u8,
        75 + (row % 121) as u8,
        255,
    ]
}

fn write_lines(t: &mut Term, count: usize) {
    t.advance(b"\x1b[?25l");
    let cols = t.cols();
    for row in 0..count {
        let [r, g, b, _] = colour(row);
        let newline = if row == 0 { "" } else { "\r\n" };
        t.advance(format!("{newline}\x1b[48;2;{r};{g};{b}m{row:0>cols$}").as_bytes());
    }
}

// Probe the first and last physical pixels, including both sides of every join.
// The deterministic bitmap leaves the edges of each cell uncovered.
fn check_bands(
    scene: &TestConsole,
    pixels: &[u8],
    first: usize,
    rows: usize,
    cols: usize,
    height: u32,
) {
    let (camera, grid) = scene.painter.recorded.presented.unwrap();
    assert_eq!(
        (grid.cols, grid.rows, grid.cell.height),
        (cols, rows, height)
    );
    for (col, x) in [(0, 6), (cols - 1, 6 + cols as u32 * 10 - 1)] {
        for row in 0..rows {
            let y0 = 35 + row as u32 * height;
            for y in [y0, y0 + height - 1] {
                assert_eq!(
                    pixel(pixels, scene.size.0, x, y),
                    colour(first + row),
                    "({x}, {y})"
                );
                let point = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                assert_eq!(camera.cell_at(point, grid), Some((row, col)), "{point:?}");
            }
        }
        let bottom = 35 + rows as u32 * height;
        assert_eq!(pixel(pixels, scene.size.0, x, bottom), BLACK);
        assert_eq!(camera.cell_at((x.into(), bottom.into()), grid), None);
    }
}

// Change only the fixture's line height, without a profile control or DPI change.
struct Lines(Rc<Cell<u32>>);

impl GlyphSource for Lines {
    fn cell(&self) -> CellSize {
        CellSize {
            width: 10,
            height: self.0.get(),
        }
    }
    fn set_scale(&mut self, _: f64) {}
    fn rasterize(&mut self, label: &str, w: u16, h: u16) -> Vec<u8> {
        StandIn(1.).draw(label, w, h).unwrap()
    }
    fn describe(&self) -> String {
        "adjustable line height".into()
    }
}

#[test]
fn scene_line_height_moves_rows_into_history_and_paints_each_new_boundary() {
    let Some(gpu) = headless_device() else { return };
    let mut t = term(16, 6);
    write_lines(&mut t, 6);
    let mut scene = TestConsole::new(&gpu, &t, 1., 5 * 512 * 512);
    let height = Rc::new(Cell::new(14));
    scene.painter = Painter::new(
        &gpu.device,
        &gpu.queue,
        &scene.cache,
        FORMAT,
        Box::new(Lines(height.clone())),
        1.,
    );
    scene.painter.set_anisotropy(gpu.anisotropy);
    assert_eq!(scene.size, (172, 125));
    scene.full_frame(&gpu, &t, Default::default());
    check_bands(&scene, &scene.pixels(&gpu, false), 0, 6, 16, 14);

    // The app's matching tab::io test checks the actual debounced pty write.
    height.set(21);
    let (cols, rows) = scene.painter.grid(scene.size);
    assert_eq!((cols, rows), (16, 4));
    t.resize(cols, rows);
    assert_eq!(t.scrollback().len(), 2);
    assert_eq!(t.scrollback().get(1).unwrap().text, "0000000000000001");
    assert_eq!(t.cursor().row, 3);
    scene.full_frame(&gpu, &t, Default::default());
    let pixels = scene.pixels(&gpu, false);
    check_bands(&scene, &pixels, 2, 4, 16, 21);
    pending_reference(&gpu, "scene-line-height", scene.size, &pixels);

    let mut pose = Scene::default();
    assert!(pose.input(Input::Wheel(2.), Chord::Ctrl, false));
    scene.painter.set_scene(pose.pose(), true);
    scene.full_frame(&gpu, &t, Default::default());
    assert!(scene.painter.console_texture().height() > scene.size.1);
    assert_eq!(scene.painter.grid(scene.size), (16, 4));
    let (_, grid) = scene.painter.recorded.presented.unwrap();
    assert_eq!((grid.cols, grid.rows, grid.cell.height), (16, 4, 21));
}

// Count the two screen allocations used in xiu-term's §17 bench. Include row
// headers, fill/want cells, the Term itself, tabs and both palettes for this
// ASCII fixture. History has its own byte counter. This is not process RSS.
fn tab_bytes(t: &mut Term) -> usize {
    fn screen(t: &Term) -> usize {
        (0..t.rows())
            .map(|i| size_of::<Row>() + (t.row(i).cells.capacity() + 2) * size_of::<TermCell>())
            .sum()
    }
    let primary = screen(t);
    t.advance(b"\x1b[?47h");
    assert!(t.alt_screen());
    let alternate = screen(t);
    t.advance(b"\x1b[?47l");
    size_of::<Term>() + primary + alternate + t.cols() + 2 * size_of::<[[u8; 3]; 256]>()
}

fn texture_bytes(texture: &wgpu::Texture) -> usize {
    let bpp = texture.format().block_copy_size(None).unwrap();
    (0..texture.mip_level_count())
        .map(|level| {
            let w = (texture.width() >> level).max(1);
            let h = (texture.height() >> level).max(1);
            (w * h * bpp) as usize
        })
        .sum()
}

fn atlas_bytes(gpu: &HeadlessDevice, cache: &GlyphCache) -> usize {
    let mut bytes = 0;
    for kind in [Kind::Mask, Kind::Colour] {
        let mut page = 0;
        while let Ok(view) = cache.page_view(&gpu.device, kind, page) {
            bytes += texture_bytes(view.texture());
            page += 1;
        }
        assert!(page > 0);
    }
    bytes
}

#[test]
fn scene_history_top_keeps_ten_thousand_rows_in_budget_and_reuses_one_console() {
    let mut t = term(120, 24);
    let gpu = headless_device();
    let fixture = gpu.as_ref().map(|gpu| {
        let cache = GlyphCache::for_renderer(&gpu.device, &gpu.queue);
        let mut scene = TestConsole::with_cache(gpu, &t, 1., cache);
        scene.full_frame(gpu, &t, Default::default());
        let texture = scene.painter.console_texture().clone();
        (scene, texture)
    });

    // The final 24 rows fill the live viewport, leaving exactly 10,000 above.
    write_lines(&mut t, 10_000 + 24);
    let bytes = tab_bytes(&mut t);
    let sb = t.scrollback();
    assert_eq!(xiu_term::Config::default().scrollback_bytes, 32 << 20);
    assert_eq!((sb.first_abs(), sb.len()), (0, 10_000));
    assert!(sb.iter().all(|r| r.cells() == 120 && r.text.len() == 120));
    assert_eq!(sb.bytes(), sb.iter().map(|r| r.bytes()).sum::<usize>());
    assert!((10_000 * 120..=32 << 20).contains(&sb.bytes()));
    assert!(bytes <= 4 << 20);
    eprintln!(
        "scene-history-top: {bytes} terminal bytes, {} scrollback bytes",
        sb.bytes()
    );

    let Some((mut scene, texture)) = fixture else {
        return;
    };
    let gpu = gpu.unwrap();
    // This fixture even fits with the shared window's one console and its mips.
    let console = texture_bytes(&texture);
    assert!(bytes + console <= 4 << 20);
    eprintln!("scene-history-top: {console} console bytes including mips");
    for (scroll_top, first) in [(Some(sb.first_abs()), 0), (None, 10_000)] {
        let extras = TermExtras {
            scroll_top,
            ..Default::default()
        };
        scene.viewport_frame(&gpu, &t, &extras, Default::default());
        assert_eq!(scene.painter.console_texture(), &texture);
        let pixels = scene.pixels(&gpu, false);
        check_bands(&scene, &pixels, first, 24, 120, 14);
        let atlas = atlas_bytes(&gpu, &scene.cache);
        assert!(atlas <= 16 << 20);
        eprintln!("scene-history-top: {atlas} shared GPU atlas bytes");
        if scroll_top.is_some() {
            pending_reference(&gpu, "scene-history-top", scene.size, &pixels);
        }
    }
}
