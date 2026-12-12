use super::*;
use crate::paint::TestPath;
use crate::snapshot::console_fixture::{TestConsole, term};
use crate::view_term::{ViewTerm, corpus, cursor_positions};
use xiu_draw::{HeadlessDevice, headless_device};

const BUDGET: usize = 5 * 256 * 256;

#[test]
fn a_prepared_frame_keeps_its_pixels_and_a_missed_frame_keeps_its_damage() {
    use xiu_core::controls::{Chrome, Host};

    let Some(gpu) = headless_device() else { return };
    let mut term = term(8, 3);
    term.advance(b"first");
    let mut reference = TestConsole::new(&gpu, &term, 1., BUDGET);
    reference.paint(&gpu, &term);
    let mut scene = TestConsole::new(&gpu, &term, 1., BUDGET);
    let prepare = |scene: &mut TestConsole, term: &Term| {
        scene.cache.begin_frame();
        scene.painter.prepare_term(
            &gpu.device,
            &gpu.queue,
            &mut scene.cache,
            scene.size,
            term,
            CellLook {
                identity: 1,
                ..CellLook::LINE_SHELL
            },
        )
    };
    let prepared = prepare(&mut scene, &term);
    // The window has already requested another pose before acquisition.
    let mut controls = xiu_core::scene::Scene::default();
    controls.input(
        xiu_core::scene::Input::Wheel(-8.),
        xiu_core::scene::Chord::Ctrl,
        false,
    );
    scene.painter.set_scene(controls.pose(), false);
    term.advance(b"\r\x1b[44mnext!");
    scene.painter.paint_prepared(
        &gpu.device,
        &gpu.queue,
        &scene.target.create_view(&Default::default()),
        scene.size,
        prepared,
        None,
        Chrome::at_start(true, Host::Native),
    );
    assert_eq!(scene.pixels(&gpu, false), reference.pixels(&gpu, false));
    drop(prepare(&mut scene, &term)); // Surface acquisition missed both attempts.
    let (camera, grid) = scene.painter.submitted.unwrap();
    assert_eq!(camera.project((0., 0.)), Some((0., 0.)));
    assert_eq!((grid.cols, grid.rows), (8, 3));
    scene.painter.set_scene(Pose::FLAT, false);
    scene.paint(&gpu, &term);
    reference.paint(&gpu, &term);
    assert_eq!(scene.pixels(&gpu, false), reference.pixels(&gpu, false));
}

#[test]
fn scissored_rows_match_fresh_paint_and_idle_records_only_background_and_panel() {
    let Some(gpu) = headless_device() else { return };
    let mut t = term(10, 4);
    t.advance(b"\x1b[?25l\x1b[41;4mABC\x1b[2;1Hprevious\x1b[3;1Hother\x1b[2;1H");
    let mut scene = TestConsole::new(&gpu, &t, 1., BUDGET);
    scene.paint(&gpu, &t);
    assert_eq!(
        scene.painter.recorded.passes,
        ["console", "background", "panel"]
    );
    let before = scene.pixels(&gpu, true);
    t.advance(b"\x1b[0m\x1b[2K\x1b[92mX\x1b[2;1H");
    scene.paint(&gpu, &t);
    assert_eq!(
        scene.painter.recorded.passes,
        ["console", "background", "panel"]
    );
    assert_eq!(
        scene.painter.recorded.draws, 2,
        "one band clear and one glyph batch"
    );
    let after = scene.pixels(&gpu, true);
    let mut fresh = TestConsole::new(&gpu, &t, 1., BUDGET);
    fresh.paint(&gpu, &t);
    assert!(
        fresh.pixels(&gpu, true) == after,
        "partial repaint differs from All"
    );
    let band = row_band(
        1,
        scene.painter.margins().top,
        scene.painter.cell().height,
        scene.size.1,
    );
    let stride = scene.size.0 as usize * 4;
    let bytes = band.start as usize * stride..band.end as usize * stride;
    assert!(
        before[..bytes.start] == after[..bytes.start] && before[bytes.end..] == after[bytes.end..]
    );
    assert!(before[bytes.clone()] != after[bytes]);
    scene.paint(&gpu, &t);
    assert_eq!(scene.painter.recorded.passes, ["background", "panel"]);
    assert_eq!(scene.painter.recorded.draws, 0);
}

#[test]
fn panel_transform_moves_existing_console_over_unmodified_background() {
    let Some(gpu) = headless_device() else { return };
    let mut t = term(18, 10);
    t.advance(b"\x1b[?25l\x1b[?5h");
    // Even source band boundaries avoid implementation-dependent nearest-sample ties at half size.
    let mut scene = TestConsole::new(&gpu, &t, 4., BUDGET);
    scene.paint(&gpu, &t);
    let flat = scene.pixels(&gpu, true);
    use xiu_core::scene::{Chord, Input, Scene};
    let mut controls = Scene::default();
    controls.input(Input::Wheel(-8.), Chord::Ctrl, false);
    scene.painter.set_scene(controls.pose(), false);
    scene.painter.force_nearest = true;
    scene.paint(&gpu, &t);
    assert_eq!(scene.painter.recorded.passes, ["background", "panel"]);
    assert_eq!(scene.painter.recorded.draws, 0);
    let half = scene.pixels(&gpu, false);
    scene.painter.path = TestPath::Background;
    scene.paint(&gpu, &t);
    let background = scene.pixels(&gpu, false);
    let (w, h) = scene.size;
    assert_eq!((w % 4, h % 4), (0, 0));
    for y in 0..h {
        for x in 0..w {
            let i = (4 * (y * w + x)) as usize;
            let expected = if (w / 4..3 * w / 4).contains(&x) && (h / 4..3 * h / 4).contains(&y) {
                let sx = 2 * (x - w / 4) + 1;
                let sy = 2 * (y - h / 4) + 1;
                let src = (4 * (sy * w + sx)) as usize;
                if flat[src + 3] == 255 {
                    &flat[src..src + 4]
                } else {
                    &background[i..i + 4]
                }
            } else {
                &background[i..i + 4]
            };
            assert_eq!(&half[i..i + 4], expected, "pixel ({x}, {y})");
        }
    }
}

#[derive(Default)]
struct Comparison {
    exact: usize,
    edges: usize,
    different: usize,
    maximum: u8,
}

impl Comparison {
    fn check(&mut self, gpu: &HeadlessDevice, t: &Term, scale: f64) {
        let mut scene = TestConsole::new(gpu, t, scale, BUDGET);
        scene.paint(gpu, t);
        let presented = scene.pixels(gpu, false);
        let console = scene.pixels(gpu, true);
        let mut oracle = TestConsole::new(gpu, t, scale, BUDGET);
        oracle.painter.path = TestPath::Direct;
        oracle.paint(gpu, t);
        let direct = oracle.pixels(gpu, false);
        for (i, ((panel, original), texel)) in presented
            .as_chunks::<4>()
            .0
            .iter()
            .zip(direct.as_chunks::<4>().0.iter())
            .zip(console.as_chunks::<4>().0.iter())
            .enumerate()
        {
            let delta = (0..4)
                .map(|c| panel[c].abs_diff(original[c]))
                .max()
                .unwrap();
            let partial = (1..255).contains(&texel[3]);
            self.exact += usize::from(!partial);
            self.edges += usize::from(partial);
            self.different += usize::from(delta != 0);
            self.maximum = self.maximum.max(delta);
            assert!(
                delta <= u8::from(partial),
                "pixel {i}: panel {panel:?}, direct {original:?}, console {texel:?}"
            );
        }
    }
}

#[test]
fn composed_console_matches_r2_direct_cells_and_line_shell() {
    let Some(gpu) = headless_device() else { return };
    let mut counts = Comparison::default();
    for cursor in cursor_positions() {
        let mut adapter = ViewTerm::default();
        adapter.lay(&corpus(cursor), 12, 8);
        for scale in [1., 1.5, 2.] {
            counts.check(&gpu, adapter.term(), scale);
        }
    }
    // R2 background runs, palette and defaults, face flags, invisible text, decorations,
    // wide/spacer and leading cells, and all three cursor shapes.
    for (cols, rows, bytes) in [
        (
            11,
            1,
            "\x1b[?25l\x1b[41mABCDE\x1b[0m123\x1b[42mXY\x1b[1;3H\x1b[48;2;205;49;49m!",
        ),
        (5, 1, "\x1b[?25l\x1b[7mi\x1b[0ma\x1b[31mr\x1b[?5h"),
        (
            12,
            1,
            "\x1b[?25l\x1b[1;31ma\x1b[22;91mb\x1b[38;5;203mc\x1b[38;2;10;9;40md\x1b[48;2;101;22;1;2me\x1b[8;4;9;53mf\x1b]4;203;#abcdef\x07",
        ),
        (5, 1, "\x1b[?25l\x1b[5ma\x1b[1ma\x1b[22;3ma\x1b[1ma"),
        (
            8,
            1,
            "\x1b[?25l\x1b[4;9;53;31;58;2;2;3;4mab\x1b[59mcd\x1b[8me",
        ),
        (4, 2, "\x1b[?25labc\x1b[4;41m界"),
        (5, 2, "\x1b[41;4ma\x1b[2;1Hb\x1b[H"),
        (9, 1, "\x1b[?25lAe\u{301}界\u{301}  \u{200b}Z"),
    ] {
        let mut t = term(cols, rows);
        t.advance(bytes.as_bytes());
        counts.check(&gpu, &t, 1.);
    }
    let mut t = term(6, 2);
    for style in 1..=5 {
        t.advance(format!("\x1b[?25l\x1b[2;2H\x1b[4:{style};41ma\x1b[42mb\x1b[43mc").as_bytes());
        counts.check(&gpu, &t, 1.);
    }
    t.advance("\x1b[?25h\x1b[H\x1b[48;2;42;31;20m界\x1b[1;2H\x1b]12;#445566\x07".as_bytes());
    for shape in [2, 4, 6] {
        t.advance(format!("\x1b[{shape} q").as_bytes());
        counts.check(&gpu, &t, 1.5);
    }
    assert!(counts.edges > 0);
    eprintln!(
        "Panel/direct {} on {}: {} opaque or transparent, {} partial, {} different, maximum {}",
        gpu.backend, gpu.adapter.name, counts.exact, counts.edges, counts.different, counts.maximum
    );
}
