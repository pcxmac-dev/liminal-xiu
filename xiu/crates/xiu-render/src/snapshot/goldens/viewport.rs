use super::{Picture, TestConsole, compare::pending_reference, headless_device, term};
use crate::TermExtras;

#[test]
fn selection_highlight_spans_history_and_ink_below_the_cursor_then_clears() {
    use xiu_term::select::{Point, SelKind};

    let Some(gpu) = headless_device() else { return };
    let mut t = term(20, 5);
    t.advance(
        concat!(
            "\x1b[?2027hbefore\r\n   👩‍💻 history\r\n",
            "\x1b[4;38;2;250;200;150;48;2;10;20;30mlive row\x1b[0m\r\n",
            "after\r\nfour\r\nfive\r\nsix\x1b[1;5H\x1b[2 q",
        )
        .as_bytes(),
    );
    assert_eq!(t.scrollback().len(), 2);
    let extras = TermExtras {
        scroll_top: Some(t.first_line()),
        ..Default::default()
    };
    let mut scene = TestConsole::new(&gpu, &t, 1., 5 * 512 * 512);
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    let original = scene.pixels(&gpu, false);
    let start = t.selection_point(t.first_line() + 1, 4).unwrap();
    assert_eq!(start.col, 3);
    t.select_start(start, SelKind::Chars);
    t.select_extend(Point {
        line: start.line + 2,
        col: 2,
    });
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    assert_eq!(scene.painter.recorded.row_uploads, 3 * 3);
    let pic = Picture {
        scene: &scene,
        pixels: scene.pixels(&gpu, false),
    };
    let accent = [50, 80, 102, 255];
    pic.probe(2, 1, 0, 0, super::BLACK);
    for col in [3, 4, 19] {
        pic.probe(col, 1, 0, 0, accent);
    }
    pic.probe(0, 2, 0, 0, [56, 92, 120, 255]); // coloured background
    for y in [7, 13] {
        // glyph and underline
        pic.probe(0, 2, 5, y, [200, 200, 192, 255]);
    }
    pic.probe(4, 2, 0, 0, [220, 220, 220, 255]); // block cursor
    pic.probe(2, 3, 0, 0, accent);
    pic.probe(3, 3, 0, 0, super::BLACK);
    pending_reference(&gpu, "selection-highlight", scene.size, &pic.pixels);

    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    assert_eq!(scene.painter.recorded.row_uploads, 0);
    t.clear_selection();
    scene.viewport_frame(&gpu, &t, &extras, Default::default());
    assert_eq!(scene.painter.recorded.row_uploads, 3 * 3);
    assert!(scene.pixels(&gpu, false) == original, "stale highlight");
}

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
