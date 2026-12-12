//! A selection is measured on the same cells for highlighting, copy and hit testing.

use xiu_term::scrollback::{Budget, SbRow};
use xiu_term::select::{Point, SelKind};
use xiu_term::{Config, Term};

fn term(cols: usize, rows: usize, text: &str) -> Term {
    let mut t = Term::new(Config {
        cols,
        rows,
        ..Config::default()
    });
    t.advance(b"\x1b[?2027h");
    t.advance(text.as_bytes());
    t
}

fn p(line: u64, col: usize) -> Point {
    Point { line, col }
}

#[test]
fn both_halves_follow_the_saved_grapheme_and_link_into_history() {
    let mut t = term(
        12,
        1,
        "a\x1b]8;;https://example.org/a\x07👩‍💻\x1b]8;;\x07\x1b[?2027l👩‍💻!",
    );
    for step in 0..2 {
        assert_eq!(t.scrollback().len(), step);
        // The second instance was printed in scalar mode, using four columns.
        for (col, lead) in [(1, 1), (2, 1), (3, 3), (4, 3), (5, 5), (6, 5), (7, 7)] {
            assert_eq!(t.selection_point(0, col), Some(p(0, lead)));
        }
        for col in 1..=2 {
            assert_eq!(t.link_at_point(p(0, col)), Some("https://example.org/a"));
        }
        assert_eq!(t.link_at_point(p(0, 3)), None);
        assert_eq!(t.link_at_point(p(0, 11)), None);
        t.select_start(t.selection_point(0, 2).unwrap(), SelKind::Chars);
        assert_eq!(t.selected_columns(0), Some(1..3));
        assert_eq!(t.selection_text().as_deref(), Some("👩‍💻"));
        if step == 0 {
            t.advance(b"\r\n\x1b]8;;https://example.org/b\x07abc\x1b]8;;\x07");
            assert_eq!(t.link_at_point(p(1, 2)), Some("https://example.org/b"));
        }
    }
    assert_eq!(t.selection_point(0, 12), None);
    assert_eq!(t.selection_point(2, 0), None);
    assert_eq!(t.selection_point(u64::MAX, 0), None);
}

#[test]
fn a_reverse_block_includes_whole_clusters_at_both_edges_of_each_row() {
    let mut t = term(8, 2, "abcdef\r\nA👩‍💻x❤️B\r\n1界z👍🏽2\r\nuvwxyz");
    assert_eq!(t.scrollback().len(), 2);
    for (a, b) in [(p(3, 2), p(0, 4)), (p(0, 4), p(3, 2))] {
        t.select_start(a, SelKind::Block);
        t.select_extend(b);
        let sel = t.selection().unwrap();
        assert_eq!(sel.columns(1), Some(2..5));
        assert_eq!(sel.columns(4), None);
        assert_eq!(t.selected_columns(0), Some(2..5));
        assert_eq!(t.selected_columns(1), Some(1..6));
        assert_eq!(t.selected_columns(2), Some(1..6));
        assert_eq!(t.selected_columns(3), Some(2..5));
        assert_eq!(
            t.selection_text().as_deref(),
            Some("cde\n👩‍💻x❤️\n界z👍🏽\nwxy")
        );
    }
    t.clear_selection();
    assert_eq!(t.selected_columns(2), None);
}

#[test]
fn dragging_back_through_a_wrapped_word_or_line_keeps_the_original_unit() {
    let mut t = term(6, 2, "first\r\nab c👩‍💻d\u{3000}z\r\nlast");
    assert_eq!(t.scrollback().len(), 2);
    t.select_start(p(2, 0), SelKind::Words);
    assert_eq!(t.selection_text().as_deref(), Some("c👩‍💻d"));
    t.select_extend(p(1, 0));
    assert_eq!(t.selection_text().as_deref(), Some("ab c👩‍💻d"));
    t.select_extend(p(3, 2));
    assert_eq!(t.selection_text().as_deref(), Some("c👩‍💻d\u{3000}z\nlast"));
    t.select_start(p(2, 2), SelKind::Lines);
    assert_eq!(t.selection_text().as_deref(), Some("ab c👩‍💻d\u{3000}z"));
    t.select_extend(p(0, 4));
    assert_eq!(
        t.selection_text().as_deref(),
        Some("first\nab c👩‍💻d\u{3000}z")
    );
    t.select_extend(p(3, 1));
    assert_eq!(t.selected_columns(0), None);
    assert_eq!(t.selected_columns(1), Some(0..usize::MAX));
    assert_eq!(t.selected_columns(3), Some(0..usize::MAX));
    assert_eq!(
        t.selection_text().as_deref(),
        Some("ab c👩‍💻d\u{3000}z\nlast")
    );
}

#[test]
fn padding_stays_blank_after_compaction_and_history_never_shadows_alt() {
    let mut t = term(8, 1, "a界\r\n");
    assert_eq!(t.selection_point(0, 7), Some(p(0, 7)));
    t.select_start(p(0, 6), SelKind::Words);
    assert_eq!(t.selected_columns(0), Some(3..8));
    assert_eq!(t.selection_text().as_deref(), Some(""));
    t.select_start(p(0, 2), SelKind::Words);
    assert_eq!(t.selection_text().as_deref(), Some("a界"));
    t.advance(b"\x1b[?1049halt");
    assert_eq!(t.selected_columns(0), None);
    assert_eq!(t.selection_point(0, 2), Some(p(0, 2)));
    t.select_start(p(0, 2), SelKind::Chars);
    assert_eq!(t.selection_text().as_deref(), Some("t"));
}

#[test]
fn reflowed_history_pieces_keep_their_absolute_rows_and_ignore_wrap_gaps() {
    let mut t = term(8, 1, "abc👩‍💻def");
    t.resize(4, 1);
    assert_eq!(t.scrollback().len(), 2);
    assert_eq!(t.selection_point(1, 1), Some(p(1, 0)));
    t.select_start(p(2, 0), SelKind::Chars);
    t.select_extend(p(0, 2));
    assert_eq!(t.selected_columns(0), Some(2..usize::MAX));
    assert_eq!(t.selected_columns(1), Some(0..usize::MAX));
    assert_eq!(t.selected_columns(2), Some(0..1));
    assert_eq!(t.selection_text().as_deref(), Some("c👩‍💻def"));
    t.select_start(p(1, 0), SelKind::Words);
    assert_eq!(t.selection_text().as_deref(), Some("abc👩‍💻def"));
}

#[test]
fn eviction_retires_selection_on_local_and_shared_history_limits() {
    for shared in [false, true] {
        let cfg = Config {
            cols: 8,
            rows: 1,
            scrollback_rows: 2,
            budget: shared.then(|| Budget::new(2 * std::mem::size_of::<SbRow>() + 8)),
            ..Config::default()
        };
        let mut t = Term::new(cfg.clone());
        t.advance(b"one\r\ntwo\r\n");
        t.select_start(p(1, 2), SelKind::Chars);
        t.select_extend(p(0, 0));
        assert_eq!(t.selection_text().as_deref(), Some("one\ntwo"));
        if shared {
            let mut other = Term::new(cfg);
            other.advance(b"other\r\n");
            t.apply_budget();
        } else {
            t.advance(b"more\r\n");
        }
        assert_eq!(t.first_line(), 1);
        assert_eq!(t.selection_point(0, 0), None);
        assert!(t.selection().is_none());
        assert_eq!(t.selected_columns(1), None);
        assert_eq!(t.selection_text(), None);
    }
}
