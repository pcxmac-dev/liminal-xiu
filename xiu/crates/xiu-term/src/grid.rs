//! A screen's rows (design §5.2): a ring, so scrolling the whole screen moves an index and copies nothing.

use crate::cell::Cell;

/// The row continues on the next one (autowrap): reflow and copy join them.
pub const WRAPPED: u8 = 1;
/// Reflow never joins or splits this row: narrower it is clipped, wider again it is whole (objects' design §15,
/// 1.4). Its cells past the width are kept for that.
pub const NEVER_REWRAP: u8 = 1 << 1;
/// Xiu wrote this row, not a program (the gutter's mark, design §9).
pub const XIU_WROTE: u8 = 1 << 2;

/// One row of a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// At least the screen's width; more only on a never-rewrap row clipped by a narrower screen.
    pub cells: Vec<Cell>,
    pub flags: u8,
    /// The generation of its last change (damage, design §5.2).
    pub damage: u32,
    /// When its first character arrived, in the clock the owner gives (design §8.4); 0 before any.
    pub time: u64,
    /// Its index into the tab's rows' extras (objects' design §15, 1.3); 0 for none.
    pub extras: u32,
}

impl Row {
    pub fn new(cols: usize) -> Row {
        Row {
            cells: vec![Cell::BLANK; cols],
            flags: 0,
            damage: 0,
            time: 0,
            extras: 0,
        }
    }

    pub fn wrapped(&self) -> bool {
        self.flags & WRAPPED != 0
    }

    pub fn never_rewrap(&self) -> bool {
        self.flags & NEVER_REWRAP != 0
    }

    pub fn set_flag(&mut self, flag: u8, on: bool) {
        if on {
            self.flags |= flag;
        } else {
            self.flags &= !flag;
        }
    }

    /// Erased to `blank`, its flags, time and extras gone (the caller has let the extras go).
    pub fn reset(&mut self, cols: usize, blank: Cell, damage: u32) {
        self.cells.clear();
        self.cells.resize(cols, blank);
        self.flags = 0;
        self.damage = damage;
        self.time = 0;
        self.extras = 0;
    }

    /// The cells up to the last one that is not a plain blank.
    pub fn used_len(&self) -> usize {
        self.used_len_within(self.cells.len())
    }

    /// [`Row::used_len`] when the cells from `n` on are known to be exactly [`Cell::BLANK`].
    pub fn used_len_within(&self, n: usize) -> usize {
        self.cells[..n]
            .iter()
            .rposition(|c| !c.is_plain_blank())
            .map_or(0, |i| i + 1)
    }

    /// The cells up to the last one that is not exactly [`Cell::BLANK`] (a cheaper test than a plain blank's).
    pub fn exact_len(&self) -> usize {
        let c = &self.cells;
        let mut end = c.len();
        // eight cells at a time from the end, branch-free inside: most of a scrolled row is blank
        while end >= 8
            && c[end - 8..end]
                .iter()
                .fold(0, |a, x| a | x.differs_from_blank())
                == 0
        {
            end -= 8;
        }
        c[..end]
            .iter()
            .rposition(|x| x.differs_from_blank() != 0)
            .map_or(0, |i| i + 1)
    }

    /// [`Row::reset`] for a row whose cells from `n` on are already [`Cell::BLANK`]: only the first `n` written.
    pub fn reset_within(&mut self, cols: usize, n: usize, blank: Cell, damage: u32) {
        if blank == Cell::BLANK && self.cells.len() == cols && n <= cols {
            self.cells[..n].fill(blank);
            self.flags = 0;
            self.damage = damage;
            self.time = 0;
            self.extras = 0;
        } else {
            self.reset(cols, blank, damage);
        }
    }

    pub fn is_blank(&self) -> bool {
        self.used_len() == 0 && self.extras == 0
    }
}

/// A screen of rows: a ring with its first row at `start`.
#[derive(Clone, Debug)]
pub struct Grid {
    rows: Vec<Row>,
    start: usize,
    cols: usize,
}

impl Grid {
    pub fn new(cols: usize, rows: usize) -> Grid {
        Grid {
            rows: (0..rows).map(|_| Row::new(cols)).collect(),
            start: 0,
            cols,
        }
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[inline]
    fn phys(&self, i: usize) -> usize {
        let p = self.start + i;
        if p >= self.rows.len() {
            p - self.rows.len()
        } else {
            p
        }
    }

    #[inline]
    pub fn row(&self, i: usize) -> &Row {
        &self.rows[self.phys(i)]
    }

    #[inline]
    pub fn row_mut(&mut self, i: usize) -> &mut Row {
        let p = self.phys(i);
        &mut self.rows[p]
    }

    pub fn iter(&self) -> impl Iterator<Item = &Row> {
        (0..self.rows.len()).map(move |i| self.row(i))
    }

    /// The whole screen scrolls up one row: the top row becomes the bottom one, handed back for the caller to empty.
    pub fn rotate_up(&mut self) -> &mut Row {
        let p = self.start;
        self.start = self.phys(1);
        &mut self.rows[p]
    }

    /// Swaps two rows (scrolling a region).
    pub fn swap(&mut self, a: usize, b: usize) {
        let (pa, pb) = (self.phys(a), self.phys(b));
        self.rows.swap(pa, pb);
    }

    /// The rows in order, taken out (for a resize or a reflow).
    pub fn take_rows(&mut self) -> Vec<Row> {
        self.rows.rotate_left(self.start);
        self.start = 0;
        std::mem::take(&mut self.rows)
    }

    /// Puts rows back, in order, at `cols` columns.
    pub fn set_rows(&mut self, rows: Vec<Row>, cols: usize) {
        self.rows = rows;
        self.start = 0;
        self.cols = cols;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::Color;

    /// The scroll's scan (eight cells at a time from the end) finds the last cell that is not exactly blank, whichever
    /// field differs and wherever it is, a width not a multiple of eight included.
    #[test]
    fn the_scan_finds_the_last_cell_written() {
        let odd: [fn(&mut Cell); 6] = [
            |c| c.ch = 'x' as u32,
            |c| c.fg = Color::indexed(1),
            |c| c.bg = Color::rgb(1, 2, 3),
            |c| c.flags = 1,
            |c| c.flags = 1 << 15,
            |c| c.extra = 1 << 15,
        ];
        for cols in [1, 7, 8, 9, 37, 240] {
            assert_eq!(Row::new(cols).exact_len(), 0);
            for p in 0..cols {
                for set in odd {
                    let mut row = Row::new(cols);
                    set(&mut row.cells[p]);
                    assert_eq!(row.exact_len(), p + 1, "{cols} columns, column {p}");
                    // a cell written before it changes nothing
                    row.cells[0].ch = 'a' as u32;
                    assert_eq!(row.exact_len(), p + 1);
                }
            }
        }
    }
}
