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
#[derive(Clone, Debug)]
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
    /// The [`Grid`]'s written-cells mark while the row is in one (its cells from here on are the grid's fill for
    /// it); kept in the row's padding so printing touches one cache line. Meaningless outside a grid, and not part
    /// of a row's equality.
    pub(crate) occ: u32,
}

impl PartialEq for Row {
    fn eq(&self, other: &Row) -> bool {
        self.cells == other.cells
            && self.flags == other.flags
            && self.damage == other.damage
            && self.time == other.time
            && self.extras == other.extras
    }
}

impl Row {
    pub fn new(cols: usize) -> Row {
        Row {
            cells: vec![Cell::BLANK; cols],
            flags: 0,
            damage: 0,
            time: 0,
            extras: 0,
            occ: 0,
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
        self.exact_len_upto(self.cells.len())
    }

    /// [`Row::exact_len`] when the cells from `n` on are known to be exactly [`Cell::BLANK`].
    pub fn exact_len_upto(&self, n: usize) -> usize {
        let c = &self.cells[..n.min(self.cells.len())];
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
///
/// With each row the grid keeps how far it may have been written since it was last erased whole (0.23.2, the
/// 0.23.1 verify's question 1 (a)): every cell of a row from its mark (`occ`) on is exactly the row's fill, the
/// erased cell it was last erased with ([`Cell::BLANK`], or a blank with the pen's background). Erasing, scrolling
/// and scanning a row then cost the cells written in it, not the screen's width, so ED, SU, SD, IL and DL over rows
/// already erased cost almost nothing. The mark only ever falls through the grid's own erasing calls, which know
/// the cells they blank; anything that takes a row through [`Grid::row_mut`] marks it written to its end, so a path
/// that forgets the mark is slower, never wrong.
#[derive(Clone, Debug)]
pub struct Grid {
    rows: Vec<Row>,
    /// Per physical row: the erased cell it was last erased with whole.
    fill: Vec<Cell>,
    start: usize,
    cols: usize,
    /// The cells the grid's erasing and scanning calls went over, for the tests that pin their cost.
    #[cfg(test)]
    pub(crate) work: std::cell::Cell<u64>,
    /// The rows a region's rotation moved, for the tests that pin its cost.
    #[cfg(test)]
    pub(crate) moves: std::cell::Cell<u64>,
}

impl Grid {
    pub fn new(cols: usize, rows: usize) -> Grid {
        Grid {
            rows: (0..rows).map(|_| Row::new(cols)).collect(),
            fill: vec![Cell::BLANK; rows],
            start: 0,
            cols,
            #[cfg(test)]
            work: std::cell::Cell::new(0),
            #[cfg(test)]
            moves: std::cell::Cell::new(0),
        }
    }

    #[inline]
    fn spend(&self, _cells: usize) {
        #[cfg(test)]
        self.work.set(self.work.get() + _cells as u64);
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

    /// A row to change anywhere: it is marked written to its end.
    #[inline]
    pub fn row_mut(&mut self, i: usize) -> &mut Row {
        let p = self.phys(i);
        let r = &mut self.rows[p];
        r.occ = r.cells.len() as u32;
        r
    }

    /// A row whose cells the caller changes only before `end` (printing): its mark rises to `end` at most.
    #[inline]
    pub fn row_mut_upto(&mut self, i: usize, end: usize) -> &mut Row {
        let p = self.phys(i);
        let r = &mut self.rows[p];
        let end = end.min(r.cells.len()) as u32;
        if r.occ < end {
            r.occ = end;
        }
        r
    }

    /// Printing's row: the caller writes cell `col` alone, so its mark rises to `col + 1` at most (`col` is inside
    /// the row: the caller indexes it).
    #[inline]
    pub fn row_mut_at(&mut self, i: usize, col: usize) -> &mut Row {
        let p = self.phys(i);
        let r = &mut self.rows[p];
        r.occ = r.occ.max(col as u32 + 1);
        r
    }

    /// Sets a row's damage alone: its cells and its mark are left as they are.
    #[inline]
    pub fn set_damage(&mut self, i: usize, damage: u32) {
        let p = self.phys(i);
        self.rows[p].damage = damage;
    }

    /// Sets or clears one of a row's flags alone.
    #[inline]
    pub fn set_row_flag(&mut self, i: usize, flag: u8, on: bool) {
        let p = self.phys(i);
        self.rows[p].set_flag(flag, on);
    }

    /// How far row `i` may have been written: its cells from here on are exactly its fill.
    #[inline]
    pub fn occ(&self, i: usize) -> usize {
        self.rows[self.phys(i)].occ as usize
    }

    /// The erased cell row `i` was last erased with whole: its cells from its mark on are this.
    #[inline]
    pub fn fill(&self, i: usize) -> Cell {
        self.fill[self.phys(i)]
    }

    /// Cells `from..to` of row `i` are now `blank`: the caller wrote `wrote` of them through [`Grid::row_mut_keep`]
    /// (the rest were its fill already).
    pub fn erased(&mut self, i: usize, from: usize, to: usize, wrote: usize, blank: Cell) {
        let p = self.phys(i);
        let r = &mut self.rows[p];
        let len = r.cells.len();
        let mut occ = r.occ as usize;
        if blank != self.fill[p] {
            occ = occ.max(to.min(len));
        } else if to >= len {
            occ = occ.min(from);
        }
        r.occ = occ.min(len) as u32;
        self.spend(wrote);
    }

    /// A row for an erase whose cells the caller reports through [`Grid::erased`]: its mark is left as it is.
    #[inline]
    pub fn row_mut_keep(&mut self, i: usize) -> &mut Row {
        let p = self.phys(i);
        &mut self.rows[p]
    }

    /// [`Row::exact_len`] of row `i`, scanning only the cells it may have written.
    pub fn exact_len(&self, i: usize) -> usize {
        let p = self.phys(i);
        let r = &self.rows[p];
        let n = (r.occ as usize).min(r.cells.len());
        if self.fill[p] != Cell::BLANK && n < r.cells.len() {
            return r.cells.len(); // its last cell is its fill, which is not exactly blank
        }
        self.spend(n);
        r.exact_len_upto(n)
    }

    /// Whether row `i` holds anything a program wrote (ED 2's test of what to keep, design §5.6): its extras, or a
    /// cell that is not an erased blank (a space with no style, whatever its background). Only the cells it may have
    /// written are read; the rest are its fill, an erased blank.
    pub fn holds_output(&self, i: usize) -> bool {
        let p = self.phys(i);
        let r = &self.rows[p];
        let n = (r.occ as usize).min(r.cells.len());
        self.spend(n);
        r.extras != 0 || r.cells[..n].iter().any(|c| !c.is_erased_blank())
    }

    /// Row `i` erased to `blank` at `cols` columns ([`Row::reset`]), writing only the cells it may have written when
    /// its fill is `blank` already. The caller has let its extras go.
    pub fn reset_row(&mut self, i: usize, cols: usize, blank: Cell, damage: u32) {
        let p = self.phys(i);
        self.reset_phys(p, cols, blank, damage);
    }

    fn reset_phys(&mut self, p: usize, cols: usize, blank: Cell, damage: u32) {
        let r = &mut self.rows[p];
        let n = (r.occ as usize).min(r.cells.len());
        if blank == self.fill[p] && r.cells.len() == cols {
            r.cells[..n].fill(blank);
            r.flags = 0;
            r.damage = damage;
            r.time = 0;
            r.extras = 0;
            self.spend(n);
        } else {
            r.reset(cols, blank, damage);
            self.fill[p] = blank;
            self.spend(cols);
        }
        self.rows[p].occ = 0;
    }

    pub fn iter(&self) -> impl Iterator<Item = &Row> {
        (0..self.rows.len()).map(move |i| self.row(i))
    }

    /// The whole screen scrolls up one row: the top row becomes the bottom one, erased to `blank`.
    pub fn rotate_up_reset(&mut self, cols: usize, blank: Cell, damage: u32) {
        let p = self.start;
        self.start = self.phys(1);
        self.reset_phys(p, cols, blank, damage);
    }

    /// The whole screen scrolls down one row: the bottom row becomes the top one, erased to `blank`.
    pub fn rotate_down_reset(&mut self, cols: usize, blank: Cell, damage: u32) {
        let n = self.rows.len();
        self.start = if self.start == 0 {
            n - 1
        } else {
            self.start - 1
        };
        let p = self.start;
        self.reset_phys(p, cols, blank, damage);
    }

    /// Rows `top..=bottom` move up `n` (`up`) or down `n`, in one pass whatever `n` is (three reversals, no
    /// allocation); the `n` rows that come in at the other end are the ones that left, not yet erased (the caller
    /// erases them).
    pub fn rotate_region(&mut self, top: usize, bottom: usize, n: usize, up: bool) {
        let len = bottom + 1 - top;
        let n = n.min(len);
        if n == 0 || n == len {
            return;
        }
        let k = if up { n } else { len - n };
        self.reverse(top, top + k);
        self.reverse(top + k, bottom + 1);
        self.reverse(top, bottom + 1);
    }

    /// Reverses the order of rows `from..to`, their marks and fills with them.
    fn reverse(&mut self, from: usize, to: usize) {
        let (mut a, mut b) = (from, to);
        while a + 1 < b {
            b -= 1;
            let (pa, pb) = (self.phys(a), self.phys(b));
            self.rows.swap(pa, pb);
            self.fill.swap(pa, pb);
            #[cfg(test)]
            self.moves.set(self.moves.get() + 2);
            a += 1;
        }
    }

    /// The rows in order, taken out (for a resize or a reflow).
    pub fn take_rows(&mut self) -> Vec<Row> {
        self.rows.rotate_left(self.start);
        self.start = 0;
        self.fill.clear();
        std::mem::take(&mut self.rows)
    }

    /// Puts rows back, in order, at `cols` columns. They are marked written to their ends: they come from outside.
    pub fn set_rows(&mut self, mut rows: Vec<Row>, cols: usize) {
        for r in &mut rows {
            r.occ = r.cells.len() as u32;
        }
        self.fill = vec![Cell::BLANK; rows.len()];
        self.rows = rows;
        self.start = 0;
        self.cols = cols;
    }

    /// Every row's mark holds: its cells from the mark on are exactly its fill, an erased blank (the tests' check,
    /// after any stream).
    #[cfg(test)]
    pub(crate) fn check_marks(&self) -> Result<(), String> {
        for (p, r) in self.rows.iter().enumerate() {
            let (o, fill) = (r.occ as usize, self.fill[p]);
            if !fill.is_erased_blank() {
                return Err(format!("physical row {p}: its fill is not an erased blank"));
            }
            if let Some(at) = r.cells.iter().skip(o).position(|c| *c != fill) {
                return Err(format!(
                    "physical row {p}: cell {} is written past its mark {o}",
                    o + at
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::Color;

    /// The written-cells mark lives in the row's padding (0.23.2): a row stays 48 bytes on 64-bit systems.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn a_row_is_48_bytes_with_its_mark() {
        assert_eq!(std::mem::size_of::<Row>(), 48);
    }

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
