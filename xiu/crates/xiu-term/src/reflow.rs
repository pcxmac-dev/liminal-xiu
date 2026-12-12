//! Resizing (design §5.8 and §7, with C1's rules for inbox ConPTY tabs, design-4.5 answer 3 and the addendum's
//! answer 3).
//!
//! - **A change of width** rewraps the primary screen and the scrollback together by logical lines (rows joined
//!   through `wrapped`), and the cursor keeps its place in its logical line. A never-rewrap row is a line of its own:
//!   narrower it is clipped (its tail kept), wider again it is whole (objects' design §15, 1.4).
//! - **Shorter:** blank rows below the cursor go first, then the top rows move into the scrollback. On inbox ConPTY
//!   tabs that is what conhost does with its own viewport (it keeps the rows that fit, counted back from the
//!   cursor's), so its repaint then lands on a screen that already matches.
//! - **Taller:** on Linux and WSL tabs rows come back from the scrollback, as Windows Terminal and Alacritty do; on
//!   inbox ConPTY tabs never (conhost repaints the same rows at the top with blanks below).
//! - **The alternate screen** is cut or padded; the program redraws.

use crate::cell::{Cell, flags};
use crate::grid::{NEVER_REWRAP, Row, WRAPPED};
use crate::scrollback::{Tables, compact, expand, kept_len};
use crate::term::{Core, MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS, TabKind};

/// A logical line taken apart for rewrapping.
struct Line {
    cells: Vec<Cell>,
    never: bool,
    time: u64,
    extras: u32,
    xiu: bool,
}

/// A place in a logical line: the line, and the cells before it.
#[derive(Clone, Copy, Debug)]
struct Mark {
    line: usize,
    offset: usize,
    pending: bool,
}

impl Core {
    pub(crate) fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.clamp(MIN_COLS, MAX_COLS);
        let rows = rows.clamp(MIN_ROWS, MAX_ROWS);
        if cols == self.cols && rows == self.rows {
            return;
        }
        self.end_grapheme();
        self.selection = None;
        // the primary screen's cursor: while the alternate screen is shown, the one it had when the screens switched
        // (47 and 1047 save nothing, so not DECSC's; review m3)
        let anchor = if self.alt_on {
            self.primary_cur
        } else {
            self.cur
        };
        // 1049 saved that same cursor: it follows the rewrap too
        let saved_is_anchor = self.alt_on && self.saved[0].cursor == self.primary_cur;
        let (r, c, p) = if cols == self.cols {
            self.resize_height(rows, anchor.row, anchor.col, anchor.pending)
        } else {
            self.rewrap(cols, rows, anchor.row, anchor.col, anchor.pending)
        };
        // a guard: the primary cursor on the screen whatever the rewrap answered (review B1)
        let (r, c) = (r.min(rows - 1), c.min(cols - 1));
        if self.alt_on {
            self.primary_cur.row = r;
            self.primary_cur.col = c;
            self.primary_cur.pending = p;
            if saved_is_anchor {
                self.saved[0].cursor = self.primary_cur;
            }
        } else {
            self.cur.row = r;
            self.cur.col = c;
            self.cur.pending = p;
        }
        self.resize_alt(cols, rows);
        let old_cols = self.cols;
        self.cols = cols;
        self.rows = rows;
        let mut tabs = crate::term::default_tabs(cols);
        tabs[..old_cols.min(cols)].copy_from_slice(&self.tabs[..old_cols.min(cols)]);
        self.tabs = tabs;
        self.top = 0;
        self.bottom = rows - 1;
        if self.alt_on {
            self.cur.row = self.cur.row.min(rows - 1);
            self.cur.col = self.cur.col.min(cols - 1);
            self.cur.pending = false;
        }
        for s in &mut self.saved {
            s.cursor.row = s.cursor.row.min(rows - 1);
            s.cursor.col = s.cursor.col.min(cols - 1);
        }
        self.touch_rows(0, rows - 1);
    }

    fn resize_alt(&mut self, cols: usize, rows: usize) {
        let damage = self.damage;
        let mut all = self.alt.take_rows();
        while all.len() > rows {
            let r = all.pop().unwrap();
            self.row_extras.release(r.extras);
        }
        while all.len() < rows {
            all.push(Row::new(cols));
        }
        for r in &mut all {
            if r.cells.len() > cols && !r.never_rewrap() {
                r.cells.truncate(cols);
                if r.cells[cols - 1].is_wide() {
                    r.cells[cols - 1] = Cell::BLANK;
                }
            }
            if r.cells.len() < cols {
                r.cells.resize(cols, Cell::BLANK);
            }
            r.damage = damage;
        }
        self.alt.set_rows(all, cols);
    }

    /// Only the height changes: no rewrap.
    fn resize_height(
        &mut self,
        rows: usize,
        mut row: usize,
        col: usize,
        pending: bool,
    ) -> (usize, usize, bool) {
        let cols = self.cols;
        let mut all = self.primary.take_rows();
        if rows < all.len() {
            let mut excess = all.len() - rows;
            // blank rows below the cursor first
            while excess > 0 && all.len() - 1 > row && all.last().is_some_and(|r| r.is_blank()) {
                all.pop();
                excess -= 1;
            }
            // then the top rows into the scrollback, down to the cursor's row and never that row itself (review B1)
            let up = excess.min(row);
            for r in all.drain(..up) {
                let sb = {
                    let t = Tables {
                        widths: self.widths,
                        clusters: &mut self.clusters,
                        extras: &mut self.extras,
                        links: &mut self.links,
                    };
                    compact(&r, &t)
                };
                let gone = self.sb.push(sb, &mut self.row_extras);
                self.counts.scrollback_evicted += gone as u64;
            }
            row -= up;
            // what is still over lies below the cursor: let it go (the shell redraws it), its extras once (1.3)
            while all.len() > rows {
                let r = all.pop().unwrap();
                self.row_extras.release(r.extras);
            }
        } else {
            let mut more = rows - all.len();
            if self.cfg.kind == TabKind::Program {
                while more > 0 {
                    let Some(sb) = self.sb.pop_back() else { break };
                    let mut cells = Vec::with_capacity(cols);
                    {
                        let mut t = Tables {
                            widths: self.widths,
                            clusters: &mut self.clusters,
                            extras: &mut self.extras,
                            links: &mut self.links,
                        };
                        expand(&sb, self.widths, &mut t, &mut cells);
                    }
                    if cells.len() < cols {
                        cells.resize(cols, Cell::BLANK);
                    }
                    let r = Row {
                        cells,
                        flags: sb.flags,
                        damage: self.damage,
                        time: sb.time,
                        extras: sb.extras,
                        occ: 0,
                        stale: false,
                    };
                    all.insert(0, r);
                    row += 1;
                    more -= 1;
                }
            }
            for _ in 0..more {
                all.push(Row::new(cols));
            }
        }
        self.primary.set_rows(all, cols);
        (row, col, pending)
    }

    /// The width changes: the scrollback and the primary screen rewrapped together by logical lines.
    fn rewrap(
        &mut self,
        cols: usize,
        rows: usize,
        crow: usize,
        ccol: usize,
        cpending: bool,
    ) -> (usize, usize, bool) {
        let old_cols = self.cols;
        let widths = self.widths;
        let autowrap = self.modes.autowrap || self.alt_on;
        let mut lines: Vec<Line> = Vec::new();
        let mut open = false;
        let sb_rows = self.sb.take_all();
        let screen = self.primary.take_rows();
        // where the old screen began, and the cursor
        let mut screen_top = Mark {
            line: 0,
            offset: 0,
            pending: false,
        };
        let mut cursor = Mark {
            line: 0,
            offset: 0,
            pending: false,
        };
        let last_screen = screen
            .iter()
            .rposition(|r| !r.is_blank())
            .unwrap_or(0)
            .max(crow);
        {
            let mut t = Tables {
                widths: self.widths,
                clusters: &mut self.clusters,
                extras: &mut self.extras,
                links: &mut self.links,
            };
            for sb in &sb_rows {
                let never = sb.never_rewrap();
                if !open || never {
                    lines.push(Line {
                        cells: Vec::new(),
                        never,
                        time: sb.time,
                        extras: 0,
                        xiu: false,
                    });
                }
                let line = lines.last_mut().unwrap();
                line.extras = self.row_extras.merge(line.extras, sb.extras);
                line.xiu |= sb.flags & crate::grid::XIU_WROTE != 0;
                expand(sb, widths, &mut t, &mut line.cells);
                open = sb.wrapped() && !never;
            }
        }
        if self.cfg.kind == TabKind::ConptyInbox {
            // conhost's buffer is only the screen: its top row begins a line for conhost, whatever wrapped into it
            // from the scrollback. Joined, the line's head would come onto the screen and conhost's repaint would
            // write over it (C1's ps-resize-inbox, replayed at 0.23.1)
            open = false;
        }
        for (i, r) in screen.into_iter().enumerate() {
            if i > last_screen {
                self.row_extras.release(r.extras);
                continue;
            }
            let never = r.never_rewrap();
            if !open || never {
                lines.push(Line {
                    cells: Vec::new(),
                    never,
                    time: r.time,
                    extras: 0,
                    xiu: false,
                });
            }
            let li = lines.len() - 1;
            let line = &mut lines[li];
            let base = line.cells.len();
            if i == 0 {
                screen_top = Mark {
                    line: li,
                    offset: base,
                    pending: false,
                };
            }
            line.extras = self.row_extras.merge(line.extras, r.extras);
            line.xiu |= r.flags & crate::grid::XIU_WROTE != 0;
            let keep = if never { r.cells.len() } else { kept_len(&r) };
            if i == crow {
                let at = if cpending && ccol + 1 >= old_cols {
                    old_cols
                } else {
                    ccol
                };
                cursor = Mark {
                    line: li,
                    offset: base + at,
                    pending: cpending,
                };
                // the cursor's line holds at least the cells before it
                let keep = keep.max(at.min(r.cells.len()));
                line.cells.extend_from_slice(&r.cells[..keep]);
                if line.cells.len() < base + at {
                    line.cells.resize(base + at, Cell::BLANK);
                }
            } else {
                line.cells.extend_from_slice(&r.cells[..keep]);
            }
            open = r.wrapped() && !never;
        }
        if lines.is_empty() {
            lines.push(Line {
                cells: Vec::new(),
                never: false,
                time: 0,
                extras: 0,
                xiu: false,
            });
        }
        // rewrap
        let damage = self.damage;
        let mut out: Vec<Row> = Vec::new();
        let mut first_row = Vec::with_capacity(lines.len());
        for line in &lines {
            first_row.push(out.len());
            let xiu = if line.xiu { crate::grid::XIU_WROTE } else { 0 };
            if line.never {
                let mut cells = line.cells.clone();
                if cells.len() < cols {
                    cells.resize(cols, Cell::BLANK);
                }
                out.push(Row {
                    cells,
                    flags: NEVER_REWRAP | xiu,
                    damage,
                    time: line.time,
                    extras: line.extras,
                    occ: 0,
                    stale: false,
                });
                continue;
            }
            let mut i = 0;
            let n = line.cells.len();
            let start = out.len();
            loop {
                let mut row = Vec::with_capacity(cols);
                while i < n && row.len() < cols {
                    let c = line.cells[i];
                    if c.flags & flags::LEADING != 0 {
                        i += 1;
                        continue;
                    }
                    if c.is_wide() && row.len() + 1 == cols {
                        // a wide character that does not fit: a leading blank, and it wraps
                        if cols >= 2 {
                            row.push(Cell {
                                flags: flags::LEADING,
                                ..Cell::BLANK
                            });
                        }
                        break;
                    }
                    row.push(c);
                    if c.is_wide() {
                        i += 1;
                        if i < n && line.cells[i].is_spacer() {
                            row.push(line.cells[i]);
                        } else {
                            row.push(Cell {
                                flags: flags::SPACER,
                                ..c
                            });
                        }
                    }
                    i += 1;
                }
                let more = i < n;
                row.resize(cols, Cell::BLANK);
                let fl = if more { WRAPPED } else { 0 } | xiu;
                out.push(Row {
                    cells: row,
                    flags: fl,
                    damage,
                    time: line.time,
                    extras: 0,
                    occ: 0,
                    stale: false,
                });
                if !more {
                    break;
                }
            }
            out[start].extras = line.extras;
        }
        // the marks after rewrapping
        let place = |m: Mark, lines: &[Line], out: &[Row]| -> (usize, usize, bool) {
            let r0 = first_row[m.line];
            let line = &lines[m.line];
            if line.never {
                return (r0, m.offset.min(cols - 1), false);
            }
            // walk the line's rows as they were cut (leading blanks and wide characters make rows shorter)
            let mut left = m.offset;
            let mut r = r0;
            loop {
                let len = if out[r].wrapped() {
                    out[r]
                        .cells
                        .iter()
                        .take_while(|c| c.flags & flags::LEADING == 0)
                        .count()
                } else {
                    usize::MAX
                };
                if left < len || !out[r].wrapped() {
                    break;
                }
                if left == len && m.pending {
                    return (r, cols - 1, true);
                }
                left -= len;
                r += 1;
            }
            if left >= cols {
                // just after a full row's last cell: xterm's pending wrap (with autowrap; without it the cursor
                // stands on the last cell)
                return (r, cols - 1, autowrap);
            }
            (r, left, false)
        };
        let (cur_row, cur_col, cur_pending) = place(cursor, &lines, &out);
        let boundary = place(screen_top, &lines, &out).0;
        let end = out.len().max(cur_row + 1);
        let mut start = end.saturating_sub(rows);
        if self.cfg.kind == TabKind::ConptyInbox {
            // never pull rows back from the scrollback
            start = start.max(boundary);
        }
        // the cursor stays on the screen: rows past it then fall off the bottom
        start = start.min(cur_row);
        let mut screen_rows: Vec<Row> = out.split_off(start);
        for r in out {
            let sb = {
                let t = Tables {
                    widths: self.widths,
                    clusters: &mut self.clusters,
                    extras: &mut self.extras,
                    links: &mut self.links,
                };
                compact(&r, &t)
            };
            let gone = self.sb.push(sb, &mut self.row_extras);
            self.counts.scrollback_evicted += gone as u64;
        }
        while screen_rows.len() > rows {
            // rows below the cursor that no longer fit
            let r = screen_rows.pop().unwrap();
            self.row_extras.release(r.extras);
        }
        while screen_rows.len() < rows {
            screen_rows.push(Row::new(cols));
        }
        self.primary.set_rows(screen_rows, cols);
        (cur_row - start, cur_col, cur_pending)
    }
}
