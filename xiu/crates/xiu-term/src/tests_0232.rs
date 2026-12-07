//! 0.23.2's tests of the screen-wide sequences (the 0.23.1 verify's question 1 (a)): ED 2, ED 0, DECALN, SU, SD, IL
//! and DL cost the cells written since a row was last erased, never the screen's width, and the moves of a region
//! cost the region once, whatever the count. Each pins a cost with the grid's own counters (test builds only), so
//! the fix undone fails here rather than only in the bench. None starts anything.

use crate::testing::{Rng, random_bytes, structured};
use crate::{Config, TabKind, Term};

fn term(cols: usize, rows: usize) -> Term {
    Term::new(Config {
        cols,
        rows,
        kind: TabKind::Program,
        ..Default::default()
    })
}

fn feed(t: &mut Term, s: &str) {
    t.advance(s.as_bytes());
}

/// The cells the primary screen's erasing and scanning calls went over since the last call.
fn work(t: &Term) -> u64 {
    t.core.primary.work.replace(0) + t.core.alt.work.replace(0)
}

fn moves(t: &Term) -> u64 {
    t.core.primary.moves.replace(0) + t.core.alt.moves.replace(0)
}

/// ED 2 and ED 0 over a screen already erased cost nothing per row; the first ED 2 after text costs the cells the
/// text wrote, not the screen's width.
#[test]
fn erasing_rows_already_erased_costs_nothing() {
    let mut t = term(240, 67);
    work(&t);
    for _ in 0..100 {
        feed(&mut t, "\x1b[2J\x1b[H\x1b[J\x1b[1J");
    }
    assert_eq!(work(&t), 0, "ED over erased rows went over cells");
    // three short lines, then ED 2: the keep and the erase go over the cells written (and a few at the margins)
    feed(&mut t, "\x1b[Hab\r\ncd\r\nef");
    work(&t);
    feed(&mut t, "\x1b[2J");
    let w = work(&t);
    assert!(
        w <= 3 * 2 * 4,
        "ED 2 after 6 characters went over {w} cells"
    );
    assert!(
        t.scrollback_lines()
            .ends_with(&["ab".into(), "cd".into(), "ef".into()])
    );
}

/// A row erased with the pen's background and not written since is erased again at no cost, and holds no output:
/// ED 2 lets it go rather than keeping it in the scrollback.
#[test]
fn rows_erased_with_a_background_cost_nothing_the_second_time_and_are_not_kept() {
    let mut t = term(240, 67);
    feed(&mut t, "\x1b[41m\x1b[2J");
    let first = work(&t);
    assert!(
        first >= 240 * 67,
        "the first erase writes the background: {first}"
    );
    for _ in 0..50 {
        feed(&mut t, "\x1b[2J");
    }
    assert_eq!(
        work(&t),
        0,
        "erasing rows already erased with the same background"
    );
    assert_eq!(t.scrollback().len(), 0, "background-only rows were kept");
    // written text is kept, its row's background cells around it are not counted as output
    feed(&mut t, "\x1b[5;10Hkept\x1b[2J");
    assert_eq!(t.scrollback_lines().last().map(|l| l.trim()), Some("kept"));
    // cells a program wrote, then erased with a background, are erased blanks: the row holds no output any more
    feed(&mut t, "\x1b[0m\x1b[2J");
    let kept = t.scrollback().len();
    feed(&mut t, "\x1b[3;1Habc\x1b[44m\x1b[1K\x1b[0m\x1b[2J");
    assert_eq!(
        t.scrollback().len(),
        kept,
        "a row of erased blanks with a background was kept"
    );
    feed(&mut t, "\x1b[41m\x1b[2J");
    // and the screen holds the background everywhere
    assert!((0..67).all(|r| {
        t.row_cells(r)
            .iter()
            .all(|c| c.bg == crate::cell::Color::indexed(1))
    }));
}

/// SU, SD, IL and DL over erased rows: the rows that leave and come in cost nothing, and a region's rows move once
/// per sequence, not once per row of its count.
#[test]
fn scrolling_erased_rows_costs_their_cells_and_a_region_moves_once() {
    let mut t = term(240, 67);
    work(&t);
    feed(&mut t, "\x1b[67S\x1b[67T\x1b[H\x1b[67L\x1b[67M");
    assert_eq!(work(&t), 0);
    // a region of 60 rows: SD of 59 moves its rows once (three reversals: at most twice its rows' count)
    feed(&mut t, "\x1b[3;62r");
    moves(&t);
    feed(&mut t, "\x1b[59T");
    let m = moves(&t);
    assert!(m <= 2 * 60, "SD 59 in a region of 60 moved {m} rows");
    feed(&mut t, "\x1b[59S\x1b[5;1H\x1b[50L\x1b[50M");
    let m = moves(&t);
    assert!(m <= 3 * 2 * 60, "SU, IL and DL moved {m} rows");
    assert_eq!(work(&t), 0);
}

/// The region's moves keep the rows' order and content, the same as one row at a time.
#[test]
fn a_regions_rotation_is_the_same_as_rows_moved_one_at_a_time() {
    for (seq, n) in [("S", 3), ("T", 3), ("L", 2), ("M", 2), ("S", 9), ("T", 1)] {
        let mut t = term(6, 10);
        for r in 0..10 {
            feed(&mut t, &format!("\x1b[{};1Hrow{r}", r + 1));
        }
        feed(&mut t, &format!("\x1b[3;8r\x1b[4;1H\x1b[{n}{seq}"));
        let mut one = term(6, 10);
        for r in 0..10 {
            feed(&mut one, &format!("\x1b[{};1Hrow{r}", r + 1));
        }
        feed(&mut one, "\x1b[3;8r\x1b[4;1H");
        for _ in 0..n {
            feed(&mut one, &format!("\x1b[{seq}"));
        }
        assert_eq!(t.screen_lines(), one.screen_lines(), "{n} {seq}");
        crate::tests::invariants(&t);
    }
}

/// DECALN's fill takes a screen of cells from the work budget REP shares: a flood fills the screen about as often
/// as its bytes pay for, and each fill left out is counted. The region and the cursor still reset every time.
#[test]
fn a_flood_of_decaln_fills_as_often_as_its_bytes_pay_for() {
    let mut t = term(80, 24);
    feed(&mut t, &"\x1b#8".repeat(1000));
    // one screen banked plus 16 cells a byte: 1 + 3,000 * 16 / 1,920 = 26 fills at most
    let clamped = t.counts().work_clamped;
    assert!(
        clamped >= 1000 - 26,
        "only {clamped} of 1,000 fills left out"
    );
    assert!(t.screen_lines().iter().all(|l| l == &"E".repeat(80)));
    // the region and the cursor reset even when the fill is left out
    feed(&mut t, "\x1b[5;10r\x1b[7;7H\x1b#8");
    assert_eq!((t.cursor().row, t.cursor().col), (0, 0));
    feed(&mut t, "\x1b[24;1H\n");
    assert_eq!(
        t.scrollback().len(),
        1,
        "the region is the whole screen again"
    );
    // a read of its own earns the next fill: a single DECALN after plain text always fills
    let mut t = term(80, 24);
    feed(&mut t, "x\x1b[2J\x1b#8");
    assert!(t.screen_lines().iter().all(|l| l == &"E".repeat(80)));
    assert_eq!(t.counts().work_clamped, 0);
}

/// SU and SD of 65,535 rows in a flood move at most what their bytes pay for, past the screen banked; LF and RI
/// are never cut, and a program's ordinary scroll is never clamped.
#[test]
fn a_flood_of_su_and_sd_moves_what_its_bytes_pay_for_and_lf_is_never_cut() {
    let mut t = term(80, 24);
    let flood = "\x1b[65535S".repeat(1000);
    feed(&mut t, &flood);
    let pushed = t.scrollback().len() as u64 + t.counts().scrollback_evicted;
    // the first SU of each is always allowed; the rest at 16 cells a row: one screen plus 16 a byte
    let paid = (80 * 24 + flood.len() * 16) as u64 / 16 + 1000;
    assert!(pushed <= paid, "{pushed} rows pushed, {paid} paid for");
    assert!(t.counts().work_clamped > 0);
    // SD's flood is cut the same way (its rows leave at the bottom and go nowhere, so only the count shows it)
    let mut t = term(80, 24);
    feed(&mut t, &"\x1b[65535T".repeat(1000));
    assert!(t.counts().work_clamped > 0, "SD's flood was never cut");
    let mut t = term(80, 24);
    let lfs = "\n".repeat(10_000);
    feed(&mut t, &lfs);
    assert_eq!(t.counts().work_clamped, 0);
    assert_eq!(
        t.scrollback().len() as u64 + t.counts().scrollback_evicted,
        10_000 - 23
    );
    // a program's scroll of a screen, with its text, is never cut
    let mut t = term(80, 24);
    for _ in 0..100 {
        feed(&mut t, &format!("{}\x1b[24S\x1b[24T", "y".repeat(80 * 24)));
    }
    assert_eq!(t.counts().work_clamped, 0);
}

/// Every row's mark holds after any stream, in any chunking, with resizes between: the cells past a row's mark are
/// exactly its fill (the invariants check it after each read).
#[test]
fn the_written_cells_mark_holds_after_generated_streams() {
    let mut rng = Rng(0x0232_0232);
    for round in 0..30 {
        let mut t = term(2 + rng.below(90) as usize, 1 + rng.below(30) as usize);
        let s = if round % 2 == 0 {
            structured(&mut rng, 32 << 10)
        } else {
            random_bytes(&mut rng, 32 << 10)
        };
        // a stream that leans on the screen-wide sequences and the pen's background
        let extra = [
            "\x1b[2J",
            "\x1b[J",
            "\x1b[1J",
            "\x1b[K",
            "\x1b[1K",
            "\x1b[2K",
            "\x1b[3X",
            "\x1b[4S",
            "\x1b[3T",
            "\x1b[2L",
            "\x1b[2M",
            "\x1b#8",
            "\x1b[44m",
            "\x1b[0m",
            "\x1b[2;5r",
            "\x1b[r",
            "\x1b[4@",
            "\x1b[3P",
            "\x1b[?1049h",
            "\x1b[?1049l",
            "\x1bc",
            "wide 修 text",
            "\r\n",
        ];
        let mut i = 0;
        while i < s.len() {
            let n = 1 + rng.below(3000) as usize;
            let end = (i + n).min(s.len());
            t.advance(&s[i..end]);
            for _ in 0..rng.below(6) {
                feed(&mut t, rng.pick(&extra));
            }
            crate::tests::invariants(&t);
            if rng.below(15) == 0 {
                t.resize(2 + rng.below(90) as usize, 1 + rng.below(30) as usize);
                crate::tests::invariants(&t);
            }
            i = end;
        }
    }
}
