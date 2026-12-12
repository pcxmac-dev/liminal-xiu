use super::*;
use xiu_term::Config;

const SIZE: (u32, u32) = (160, 89);
const LOOK: CellLook = CellLook {
    identity: 1,
    cursor_visible: true,
    blink_on: true,
};

fn term() -> Term {
    Term::new(Config {
        rows: 3,
        cols: 12,
        cursor_shape: CursorShape::Block,
        cursor_blink: true,
        ..Config::default()
    })
}

fn capture(term: &Term) -> Painted {
    Painted::capture(term, LOOK, SIZE, 1.)
}

fn changed(last: &Painted, term: &Term) -> Repaint {
    damage_plan(Some(last), term, LOOK, SIZE, 1.)
}

#[test]
fn unchanged_rows_skip_and_wrapping_damage_uses_inequality() {
    let mut t = term();
    let last = capture(&t);
    assert_eq!(changed(&last, &t), Repaint::None);
    // Return the cursor to its starting position so only the edited row counts.
    t.advance(b"\x1b[2;4Hq\x1b[H");
    assert_eq!(changed(&last, &t), Repaint::Rows(vec![1]));
    let mut last = capture(&t);
    last.rows[2] = u32::MAX;
    assert_eq!(changed(&last, &t), Repaint::Rows(vec![2]));
    let last = capture(&t);
    t.advance(b"\x1b[31m"); // Parser activity alone changes no pixels.
    assert_eq!(changed(&last, &t), Repaint::None);
}

#[test]
fn selection_damage_follows_only_changed_spans_across_history_and_live_rows() {
    use crate::TermExtras;
    use xiu_term::select::{Point, SelKind};

    let mut t = term();
    t.advance(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
    let view = Viewport::new(
        &t,
        TermExtras {
            scroll_top: Some(1),
            ..Default::default()
        },
    );
    assert_eq!(view.history_rows, 1);
    let snapshot = |t: &Term| Painted::capture_view(t, LOOK, SIZE, 1., view);
    let changed = |last: &Painted, t: &Term| {
        view_damage(
            Some(last),
            t,
            LOOK,
            SIZE,
            1.,
            view,
            &mut RowCache::default(),
        )
    };
    let before = snapshot(&t);
    t.select_start(Point { line: 1, col: 1 }, SelKind::Chars);
    t.select_extend(Point { line: 2, col: 1 });
    assert_eq!(changed(&before, &t), Repaint::Rows(vec![0, 1]));
    let selected = snapshot(&t);
    assert_eq!(changed(&selected, &t), Repaint::None);
    t.select_extend(Point { line: 2, col: 3 });
    assert_eq!(changed(&selected, &t), Repaint::Rows(vec![1]));
    t.select_start(Point { line: 3, col: 1 }, SelKind::Chars);
    assert_eq!(changed(&selected, &t), Repaint::Rows(vec![0, 1, 2]));
    t.clear_selection();
    assert_eq!(changed(&selected, &t), Repaint::Rows(vec![0, 1]));
}

#[test]
fn cursor_damages_old_and_new_rows_for_each_visible_change() {
    let mut t = term();
    t.advance(b"\x1b[3;5H");
    let last = capture(&t);
    t.advance(b"\x1b[1;8H");
    assert_eq!(changed(&last, &t), Repaint::Rows(vec![0, 2]));
    for sequence in [
        b"\x1b[1;2H".as_slice(),
        b"\x1b[4 q",
        b"\x1b[?25l",
        b"\x1b[?25h",
    ] {
        let last = capture(&t);
        t.advance(sequence);
        assert_eq!(changed(&last, &t), Repaint::Rows(vec![0]), "{sequence:?}");
    }
    let last = capture(&t);
    for look in [
        CellLook {
            cursor_visible: false,
            ..LOOK
        },
        CellLook {
            blink_on: false,
            ..LOOK
        },
    ] {
        assert_eq!(
            damage_plan(Some(&last), &t, look, SIZE, 1.),
            Repaint::Rows(vec![0])
        );
    }
}

#[test]
fn scroll_bottom_lf_alt_palette_defaults_and_reverse_repaint_all() {
    for sequence in [
        b"\x1b[S".as_slice(), // full-screen scroll region
        b"\n",                // bottom-row LF (also exercises the single-LF fast path)
        b"\x1b[?1049h",
        b"\x1b]4;251;#417530\x07",
        b"\x1b]10;#ccbb44\x07",
        b"\x1b]11;#112233\x07",
        b"\x1b]12;#334455\x07",
        b"\x1b[?5h",
    ] {
        let mut t = term();
        t.advance(b"1\r\n2\r\n3");
        let last = capture(&t);
        t.advance(sequence);
        assert_eq!(changed(&last, &t), Repaint::All, "{sequence:?}");
    }
    let mut t = term();
    t.advance(b"\x1b[?5h");
    let mut before = capture(&t);
    // Compare DECSCNM itself even if the parser also marked the screen.
    before.surface.reverse = false;
    assert_eq!(changed(&before, &t), Repaint::All);
}

#[test]
fn new_console_tab_grid_viewport_and_scale_repaint_all() {
    let mut t = term();
    let last = capture(&t);
    assert_eq!(damage_plan(None, &t, LOOK, SIZE, 1.), Repaint::All);
    for (look, size, scale) in [
        (
            CellLook {
                identity: 2,
                ..LOOK
            },
            SIZE,
            1.,
        ),
        (LOOK, (SIZE.0 + 1, SIZE.1), 1.),
        (LOOK, SIZE, 1.5),
    ] {
        assert_eq!(
            damage_plan(Some(&last), &t, look, size, scale),
            Repaint::All
        );
    }
    t.resize(7, 3);
    assert_eq!(changed(&last, &t), Repaint::All);
}

#[test]
fn row_bands_meet_without_repainting_padding_or_scissoring_past_target() {
    assert_eq!(row_band(0, 3, 7, 29), 3..10);
    assert_eq!(row_band(1, 3, 7, 29), 10..17);
    assert_eq!(row_band(2, 3, 7, 29), 17..24);
    assert_eq!(row_band(3, 3, 7, 29), 24..29);
    assert_eq!(row_band(4, 3, 7, 29), 29..29);
}

#[test]
fn panel_identity_maps_every_clip_corner_to_the_target_corner() {
    let camera = Camera::new(SIZE, Pose::FLAT).unwrap();
    let bytes = PanelUniform::new(&camera).bytes();
    let words: Vec<_> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| f32::from_le_bytes(*word))
        .collect();
    let apply = |offset: usize, v: [f32; 4]| -> [f32; 4] {
        std::array::from_fn(|r| (0..4).map(|c| words[offset + c * 4 + r] * v[c]).sum())
    };
    for x in [-1., 1.] {
        for y in [-1., 1.] {
            let [cx, cy, z, w] = apply(0, apply(16, [x, y, 0., 1.]));
            assert_eq!([cx, cy, w], [x, y, 1.]);
            assert!((0.0..1.0).contains(&z));
        }
    }
}
