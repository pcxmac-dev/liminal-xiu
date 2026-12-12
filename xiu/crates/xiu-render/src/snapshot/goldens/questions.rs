use super::{TestConsole, advance_at, golden, headless_device, pixel, term};
use crate::Widgets;
use crate::paint::chrome::menu_layout;
use std::path::Path;
use xiu_core::{menu::Action, question};

#[test]
fn a_surface_frame_draws_widgets_after_its_content_and_before_presenting() {
    let code = include_str!("../../lib.rs");
    let draw = code.split_once("    fn draw(").unwrap().1;
    let frame = draw.split_once("self.queue.present(frame);").unwrap().0;
    let content = frame.split_once("self.painter.paint_widgets(").unwrap().0;
    assert!(content.contains("self.painter.paint_prepared("));
    assert!(content.contains("page.draw("));
}

#[test]
fn close_question_covers_the_grid_and_marks_the_panel_in_red_italic() {
    let Some(gpu) = headless_device() else { return };
    let mut grid = term(38, 14);
    grid.advance(b"\x1b[?25l\x1b[48;2;17;94;66m");
    let line = " ".repeat(grid.cols());
    for row in 0..grid.rows() {
        advance_at(&mut grid, row, &line);
    }
    let mut scene = TestConsole::new(&gpu, &grid, 1., 5 * 512 * 512);
    let menu = question::close(
        "this tab runs vim",
        &[Action::InterruptAndClose, Action::CloseNow, Action::Cancel],
        Action::InterruptAndClose,
    );
    let cell = scene.painter.cell();
    let layout = menu_layout(&menu, scene.size, cell, 1.);
    scene.full_frame(
        &gpu,
        &grid,
        Widgets {
            menu: Some((&menu, &layout)),
            ..Default::default()
        },
    );
    let pixels = scene.pixels(&gpu, false);
    let probe = |x, y| pixel(&pixels, scene.size.0, x, y);
    let panel = layout.panel;
    assert_eq!(probe(panel.x - 1, panel.y), [17, 94, 66, 255]);
    assert_eq!(probe(panel.x, panel.y), [28, 33, 42, 255]);
    assert_eq!(probe(layout.focus.x, layout.focus.y), [48, 77, 109, 255]);
    let mark_x = panel.x + cell.width;
    let mark_y = layout.title[0].y;
    assert_eq!(
        probe(mark_x + cell.width / 2, mark_y + cell.height / 2),
        [255, 95, 87, 255]
    );
    // StandIn encodes the italic face (2) in the second bit of row two.
    assert_eq!(probe(mark_x + 1, mark_y + 2), [28, 33, 42, 255]);
    assert_eq!(probe(mark_x + 2, mark_y + 2), [255, 95, 87, 255]);
    let name = "question-close";
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/question-close.png");
    if reference.exists() || std::env::var("XIU_DRAW_BLESS").as_deref() == Ok("1") {
        golden(&gpu, name, scene.size, &pixels);
    } else {
        eprintln!("Pixel probes passed; awaiting the first lavapipe reference for {name}.png");
    }
}
