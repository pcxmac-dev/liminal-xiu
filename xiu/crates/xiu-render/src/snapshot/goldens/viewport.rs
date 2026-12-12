use super::{Picture, TestConsole, compare::pending_reference, headless_device, term};
use crate::TermExtras;

#[test]
fn absolute_history_preserves_its_colours_as_output_arrives() {
    let Some(gpu) = headless_device() else { return };
    let mut t = term(8, 3);
    t.advance(b"\x1b[?25l\x1b[48;2;11;99;133m     \x1b[0m\r\n2\r\n3\r\n4\r\n5\r\n6");
    let mut scene = TestConsole::new(&gpu, &t, 1., 5 * 512 * 512);
    let mut extras = TermExtras {
        scroll_top: Some(t.scrollback().first_abs()),
        ..Default::default()
    };
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    let pixels = scene.pixels(&gpu, false);
    let picture = Picture {
        scene: &scene,
        pixels,
    };
    picture.probe(0, 0, 5, 5, [11, 99, 133, 255]);
    let baseline = picture.pixels;
    let grid_before = scene.pixels(&gpu, true);
    let top = scene.painter.margins().top;
    let x = scene.size.0 - 1;
    let at = |pixels: &[u8], width, y| super::pixel(pixels, width, x, y);
    assert_eq!(at(&baseline, scene.size.0, top + 10), [164, 169, 177, 255]);
    for _ in 0..50 {
        t.advance(b"more\r\n");
    }
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    assert_eq!(scene.painter.recorded.draws, 0);
    assert_eq!(scene.pixels(&gpu, true), grid_before);
    let resized_thumb = scene.pixels(&gpu, false);
    assert_eq!(
        at(&resized_thumb, scene.size.0, top + 1),
        [164, 169, 177, 255]
    );
    assert_eq!(at(&resized_thumb, scene.size.0, top + 10), [0, 0, 0, 255]);
    extras.new_output = true;
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    let with_mark = scene.pixels(&gpu, false);
    assert_ne!(with_mark, resized_thumb);
    pending_reference(&gpu, "scrollback-view", scene.size, &with_mark);
    extras.scroll_top = Some(t.scrollback().first_abs() + t.scrollback().len() as u64 - 1);
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    let near_bottom = scene.pixels(&gpu, false);
    let height = (t.rows() as u32) * scene.painter.cell().height;
    assert_eq!(at(&near_bottom, scene.size.0, top + 1), [0, 0, 0, 255]);
    assert_eq!(
        at(&near_bottom, scene.size.0, top + height - 3),
        [164, 169, 177, 255]
    );
}

#[test]
fn the_hollow_cursor_and_clipped_preedit_are_drawn_without_changing_cells() {
    let Some(gpu) = headless_device() else { return };
    let mut t = term(6, 2);
    t.advance(b"\x1b]12;#445566\x07\x1b[48;2;17;28;39;38;2;201;209;219m      \x1b[1;2H");
    t.advance(b"\x1b[1;3H\x1b[48;2;71;82;93m \x1b[1;2H");
    let original = t.row_cells(0).to_vec();
    let mut scene = TestConsole::new(&gpu, &t, 1., 5 * 512 * 512);
    let mut extras = TermExtras::default();
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    Picture {
        scene: &scene,
        pixels: scene.pixels(&gpu, false),
    }
    .probe(1, 0, 5, 7, [68, 85, 102, 255]);
    extras.focused = false;
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    let picture = Picture {
        scene: &scene,
        pixels: scene.pixels(&gpu, false),
    };
    picture.probe(1, 0, 5, 7, [17, 28, 39, 255]);
    picture.probe(1, 0, 0, 7, [68, 85, 102, 255]);
    extras.focused = true;
    extras.preedit = "界a界X";
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    let picture = Picture {
        scene: &scene,
        pixels: scene.pixels(&gpu, false),
    };
    for col in 1..6 {
        picture.probe(col, 0, 5, 13, [201, 209, 219, 255]);
    }
    picture.probe(1, 0, 0, 0, [17, 28, 39, 255]);
    picture.probe(2, 0, 0, 0, [71, 82, 93, 255]);
    picture.probe(0, 1, 5, 13, [0, 0, 0, 255]);
    assert_eq!(t.row_cells(0), original);
    pending_reference(&gpu, "ime-preedit", scene.size, &picture.pixels);
}
