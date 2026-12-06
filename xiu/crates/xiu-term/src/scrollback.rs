//! The scrollback (design §8.1): rows that left the primary screen, kept compactly as UTF-8 text and style runs, with
//! their `wrapped` and never-rewrap flags, their arrival time and their extras index. Capped by rows and bytes per tab
//! (question 5: 10,000 rows, 32 MiB), and by a total over all tabs (256 MiB) through a shared [`Budget`]: when that is
//! reached, the oldest rows of the largest scrollback go first.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use crate::cell::{Cell, Color, flags};
use crate::grid::{NEVER_REWRAP, Row, WRAPPED};
use crate::tables::{CLUSTER_MAX, Clusters, Extra, Extras, Link, Links, RowExtras};
use crate::width::Widths;

pub const ROWS_MAX: usize = 10_000;
pub const BYTES_MAX: usize = 32 << 20;
pub const TOTAL_MAX: usize = 256 << 20;

/// A run of cells with one style. Scrollback rows keep a link's address itself, never a table id (design §5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleRun {
    /// Cells, wide characters' spacers included.
    pub cells: u16,
    pub fg: Color,
    pub bg: Color,
    /// Style bits, and LEADING for the blank a wrapped wide character left.
    pub flags: u16,
    pub ul: Color,
    pub link: Option<Link>,
}

/// A row's style runs: most rows have one, kept without an allocation of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Runs {
    One(StyleRun),
    Many(Box<[StyleRun]>),
}

impl std::ops::Deref for Runs {
    type Target = [StyleRun];

    fn deref(&self) -> &[StyleRun] {
        match self {
            Runs::One(r) => std::slice::from_ref(r),
            Runs::Many(b) => b,
        }
    }
}

impl From<Vec<StyleRun>> for Runs {
    fn from(mut v: Vec<StyleRun>) -> Runs {
        if v.len() == 1 {
            Runs::One(v.pop().unwrap())
        } else {
            Runs::Many(v.into_boxed_slice())
        }
    }
}

/// One row in the scrollback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SbRow {
    /// One character per cell (a cluster's in full), none for a wide character's spacer.
    pub text: Box<str>,
    pub runs: Runs,
    pub flags: u8,
    pub time: u64,
    pub extras: u32,
}

impl SbRow {
    pub fn wrapped(&self) -> bool {
        self.flags & WRAPPED != 0
    }

    pub fn never_rewrap(&self) -> bool {
        self.flags & NEVER_REWRAP != 0
    }

    /// What it costs, for the caps: its links' addresses and ids too, counted per run, so a string runs share is
    /// counted more than once and never less (review M4).
    pub fn bytes(&self) -> usize {
        let runs = match &self.runs {
            Runs::One(_) => 0,
            Runs::Many(b) => b.len() * std::mem::size_of::<StyleRun>(),
        };
        let links: usize = self
            .runs
            .iter()
            .filter_map(|r| r.link.as_ref())
            .map(Link::bytes)
            .sum();
        std::mem::size_of::<SbRow>() + self.text.len() + runs + links
    }

    pub fn cells(&self) -> usize {
        self.runs.iter().map(|r| r.cells as usize).sum()
    }
}

/// The tables a row's cells point into.
pub struct Tables<'a> {
    pub clusters: &'a mut Clusters,
    pub extras: &'a mut Extras,
    pub links: &'a mut Links,
}

/// The cells of a row a reader or a reflow keeps: all of a wrapped row but a final leading blank, else up to the last
/// cell that is not a plain blank. A never-rewrap row keeps its clipped tail too.
pub fn kept_len(row: &Row) -> usize {
    kept_len_within(row, row.cells.len())
}

/// [`kept_len`] when the cells from `n` on are exactly [`Cell::BLANK`].
fn kept_len_within(row: &Row, n: usize) -> usize {
    if row.wrapped() && !row.never_rewrap() {
        let n = row.cells.len();
        if n > 0 && row.cells[n - 1].flags & flags::LEADING != 0 {
            n - 1
        } else {
            n
        }
    } else {
        row.used_len_within(n)
    }
}

/// A screen row made compact.
pub fn compact(row: &Row, t: &Tables) -> SbRow {
    compact_within(row, row.cells.len(), t)
}

/// [`compact`] when the cells from `n` on are exactly [`Cell::BLANK`] (the scroll's own scan found `n`).
pub fn compact_within(row: &Row, n: usize, t: &Tables) -> SbRow {
    let len = kept_len_within(row, n);
    let cells = &row.cells[..len];
    // a run's key: the extras' index stands for (underline colour, link), interned
    let key = |c: &Cell| {
        (
            c.fg,
            c.bg,
            c.flags & (flags::STYLE | flags::LEADING),
            c.extra,
        )
    };
    let row_flags = row.flags & (WRAPPED | NEVER_REWRAP | crate::grid::XIU_WROTE);
    // the common row: ASCII in one style, its text the cells' bytes
    if let Some(first) = cells.first()
        && cells.iter().all(|c| c.ch < 0x80 && key(c) == key(first))
    {
        let bytes: Vec<u8> = cells.iter().map(|c| c.ch as u8).collect();
        let extra = t.extras.get(first.extra);
        return SbRow {
            text: String::from_utf8(bytes)
                .unwrap_or_default()
                .into_boxed_str(),
            runs: Runs::One(StyleRun {
                cells: cells.len().min(u16::MAX as usize) as u16,
                fg: first.fg,
                bg: first.bg,
                flags: first.flags & (flags::STYLE | flags::LEADING),
                ul: extra.ul,
                link: t.links.get(extra.link).cloned(),
            }),
            flags: row_flags,
            time: row.time,
            extras: row.extras,
        };
    }
    let mut count = 0;
    let mut text_len = 0;
    for (i, c) in cells.iter().enumerate() {
        if i == 0 || key(c) != key(&cells[i - 1]) {
            count += 1;
        }
        text_len += if c.ch < 0x80 { 1 } else { 4 };
    }
    let mut text = String::with_capacity(text_len);
    let mut runs: Vec<StyleRun> = Vec::with_capacity(count);
    for (i, cell) in cells.iter().enumerate() {
        let style = cell.flags & (flags::STYLE | flags::LEADING);
        let same = i > 0
            && key(cell) == key(&cells[i - 1])
            && runs.last().is_some_and(|r| r.cells < u16::MAX);
        if same {
            runs.last_mut().unwrap().cells += 1;
        } else {
            let extra = t.extras.get(cell.extra);
            runs.push(StyleRun {
                cells: 1,
                fg: cell.fg,
                bg: cell.bg,
                flags: style,
                ul: extra.ul,
                link: t.links.get(extra.link).cloned(),
            });
        }
        if cell.is_spacer() {
            continue;
        }
        if cell.is_cluster() {
            text.extend(t.clusters.get(cell.ch & !crate::cell::CLUSTER_BIT));
        } else {
            text.push(char::from_u32(cell.ch).unwrap_or(' '));
        }
    }
    SbRow {
        text: text.into_boxed_str(),
        runs: runs.into(),
        flags: row_flags,
        time: row.time,
        extras: row.extras,
    }
}

/// The cells of a compact row again, as many as it holds (a logical line's piece; the caller pads or splits).
pub fn expand(sb: &SbRow, widths: Widths, t: &mut Tables, out: &mut Vec<Cell>) {
    let mut runs = sb.runs.iter();
    let mut run = runs.next();
    let mut left = run.map_or(0, |r| r.cells);
    let mut extra = 0u16;
    let mut have_extra = false;
    let mut chars = sb.text.chars().peekable();
    while let Some(c) = chars.next() {
        let Some(r) = run else { break };
        if !have_extra {
            let link = r.link.clone().and_then(|l| t.links.intern(l)).unwrap_or(0);
            extra = t.extras.intern(Extra { ul: r.ul, link }).unwrap_or(0);
            have_extra = true;
        }
        let mut ch = c as u32;
        if widths.joins_zero_width() {
            let mut marks: Vec<char> = Vec::new();
            while let Some(&m) = chars.peek() {
                if widths.width(m) != 0 {
                    break;
                }
                chars.next();
                if marks.len() + 1 < CLUSTER_MAX {
                    marks.push(m);
                }
            }
            if !marks.is_empty() {
                let mut all = Vec::with_capacity(marks.len() + 1);
                all.push(c);
                all.extend(marks);
                if let Some(i) = t.clusters.add(all.into_boxed_slice()) {
                    ch = crate::cell::CLUSTER_BIT | i;
                }
            }
        }
        let w = if r.flags & flags::LEADING != 0 {
            1
        } else {
            widths.width(c).max(1)
        };
        let wide = if w == 2 { flags::WIDE } else { 0 };
        out.push(Cell {
            ch,
            fg: r.fg,
            bg: r.bg,
            flags: r.flags | wide,
            extra,
        });
        let mut used = 1;
        if w == 2 {
            out.push(Cell {
                ch: ' ' as u32,
                fg: r.fg,
                bg: r.bg,
                flags: r.flags | flags::SPACER,
                extra,
            });
            used = 2;
        }
        for _ in 0..used {
            left = left.saturating_sub(1);
            if left == 0 {
                run = runs.next();
                left = run.map_or(0, |r| r.cells);
                have_extra = false;
            }
        }
    }
    // a run of blanks with a colour holds no text past the last character: its cells are blanks
    while let Some(r) = run {
        if !have_extra {
            let link = r.link.clone().and_then(|l| t.links.intern(l)).unwrap_or(0);
            extra = t.extras.intern(Extra { ul: r.ul, link }).unwrap_or(0);
        }
        for _ in 0..left {
            out.push(Cell {
                ch: ' ' as u32,
                fg: r.fg,
                bg: r.bg,
                flags: r.flags,
                extra,
            });
        }
        run = runs.next();
        left = run.map_or(0, |r| r.cells);
        have_extra = false;
    }
}

/// The total over all tabs (question 5: 256 MiB). Shared by the tabs of a process; each scrollback reports its size
/// and is asked to let rows go when the total is over and it is the largest.
#[derive(Debug)]
pub struct Budget {
    cap: usize,
    inner: Mutex<BudgetInner>,
}

#[derive(Debug, Default)]
struct BudgetInner {
    next: u64,
    sizes: HashMap<u64, usize>,
    asks: HashMap<u64, usize>,
}

impl Budget {
    pub fn new(cap: usize) -> Arc<Budget> {
        Arc::new(Budget {
            cap,
            inner: Mutex::default(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BudgetInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn join(&self) -> u64 {
        let mut b = self.lock();
        b.next += 1;
        let id = b.next;
        b.sizes.insert(id, 0);
        id
    }

    fn leave(&self, id: u64) {
        let mut b = self.lock();
        b.sizes.remove(&id);
        b.asks.remove(&id);
    }

    /// Reports a tab's size; answers how many bytes this tab must let go now (when it is the largest and the total
    /// is over). A larger tab is asked instead, at its next [`Budget::asked`].
    fn report(&self, id: u64, bytes: usize) -> usize {
        let mut b = self.lock();
        b.sizes.insert(id, bytes);
        let total: usize = b.sizes.values().sum();
        if total <= self.cap {
            return b.asks.remove(&id).unwrap_or(0);
        }
        let excess = total - self.cap;
        let largest = b
            .sizes
            .iter()
            .max_by_key(|(k, v)| (**v, std::cmp::Reverse(**k)))
            .map(|(k, _)| *k)
            .unwrap();
        if largest == id {
            b.asks.remove(&id);
            excess
        } else {
            let ask = b.asks.entry(largest).or_default();
            *ask = (*ask).max(excess);
            0
        }
    }

    fn asked(&self, id: u64) -> usize {
        self.lock().asks.remove(&id).unwrap_or(0)
    }

    pub fn total(&self) -> usize {
        self.lock().sizes.values().sum()
    }
}

/// A tab's scrollback.
#[derive(Debug)]
pub struct Scrollback {
    rows: VecDeque<SbRow>,
    bytes: usize,
    pub max_rows: usize,
    pub max_bytes: usize,
    /// Rows ever let go from the front: the absolute line number of the first row kept.
    evicted: u64,
    budget: Option<(Arc<Budget>, u64)>,
    /// Rows let go for the total's sake (counted for `term.cap`).
    pub budget_evicted: u64,
}

impl Drop for Scrollback {
    fn drop(&mut self) {
        if let Some((b, id)) = &self.budget {
            b.leave(*id);
        }
    }
}

impl Scrollback {
    pub fn new(max_rows: usize, max_bytes: usize, budget: Option<Arc<Budget>>) -> Scrollback {
        let budget = budget.map(|b| {
            let id = b.join();
            (b, id)
        });
        Scrollback {
            rows: VecDeque::new(),
            bytes: 0,
            max_rows,
            max_bytes,
            evicted: 0,
            budget,
            budget_evicted: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn first_abs(&self) -> u64 {
        self.evicted
    }

    pub fn get(&self, i: usize) -> Option<&SbRow> {
        self.rows.get(i)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &SbRow> {
        self.rows.iter()
    }

    fn pop_front(&mut self, extras: &mut RowExtras) -> bool {
        match self.rows.pop_front() {
            Some(r) => {
                self.bytes -= r.bytes();
                extras.release(r.extras);
                self.evicted += 1;
                true
            }
            None => false,
        }
    }

    /// Adds a row at the bottom; the oldest go past the caps. Answers how many rows went.
    pub fn push(&mut self, row: SbRow, extras: &mut RowExtras) -> usize {
        self.bytes += row.bytes();
        self.rows.push_back(row);
        let mut gone = 0;
        while (self.rows.len() > self.max_rows || self.bytes > self.max_bytes)
            && self.pop_front(extras)
        {
            gone += 1;
        }
        gone + self.report(extras)
    }

    fn report(&mut self, extras: &mut RowExtras) -> usize {
        let Some((b, id)) = self.budget.clone() else {
            return 0;
        };
        let mut over = b.report(id, self.bytes);
        let mut gone = 0;
        while over > 0 && !self.rows.is_empty() {
            let size = self.rows.front().map_or(0, |r| r.bytes());
            self.pop_front(extras);
            over = over.saturating_sub(size);
            gone += 1;
        }
        if gone > 0 {
            self.budget_evicted += gone as u64;
            b.report(id, self.bytes);
        }
        gone
    }

    /// Lets rows go if the shared total asked this tab to (the window calls it for every tab now and then).
    pub fn apply_budget(&mut self, extras: &mut RowExtras) -> usize {
        let Some((b, id)) = self.budget.clone() else {
            return 0;
        };
        let mut over = b.asked(id);
        let mut gone = 0;
        while over > 0 && !self.rows.is_empty() {
            let size = self.rows.front().map_or(0, |r| r.bytes());
            self.pop_front(extras);
            over = over.saturating_sub(size);
            gone += 1;
        }
        if gone > 0 {
            self.budget_evicted += gone as u64;
            b.report(id, self.bytes);
        }
        gone
    }

    /// Takes the last row back (a taller Linux screen pulls rows back, design §5.8).
    pub fn pop_back(&mut self) -> Option<SbRow> {
        let r = self.rows.pop_back()?;
        self.bytes -= r.bytes();
        Some(r)
    }

    /// Takes every row out (a reflow), keeping the count of those let go before.
    pub fn take_all(&mut self) -> Vec<SbRow> {
        self.bytes = 0;
        self.rows.drain(..).collect()
    }

    /// ED 3: every row let go.
    pub fn clear(&mut self, extras: &mut RowExtras) {
        while self.pop_front(extras) {}
        if let Some((b, id)) = &self.budget {
            b.report(*id, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(text: &str) -> SbRow {
        SbRow {
            text: text.into(),
            runs: vec![StyleRun {
                cells: text.chars().count() as u16,
                fg: Color::DEFAULT,
                bg: Color::DEFAULT,
                flags: 0,
                ul: Color::DEFAULT,
                link: None,
            }]
            .into(),
            flags: 0,
            time: 0,
            extras: 0,
        }
    }

    #[test]
    fn rows_cap_lets_the_oldest_go() {
        let mut ex = RowExtras::default();
        let mut sb = Scrollback::new(3, usize::MAX, None);
        for i in 0..5 {
            sb.push(row(&format!("r{i}")), &mut ex);
        }
        assert_eq!(sb.len(), 3);
        assert_eq!(&*sb.get(0).unwrap().text, "r2");
        assert_eq!(sb.first_abs(), 2);
    }

    #[test]
    fn bytes_cap_lets_the_oldest_go() {
        let mut ex = RowExtras::default();
        let one = row("x").bytes();
        let mut sb = Scrollback::new(usize::MAX, one * 2, None);
        for _ in 0..4 {
            sb.push(row("x"), &mut ex);
        }
        assert_eq!(sb.len(), 2);
        assert!(sb.bytes() <= one * 2);
    }

    /// The total over all tabs: the largest scrollback lets its oldest rows go, the others keep theirs.
    #[test]
    fn the_total_takes_from_the_largest() {
        let mut ex = RowExtras::default();
        let one = row("x").bytes();
        let b = Budget::new(one * 10);
        let mut big = Scrollback::new(usize::MAX, usize::MAX, Some(b.clone()));
        let mut small = Scrollback::new(usize::MAX, usize::MAX, Some(b.clone()));
        for _ in 0..8 {
            big.push(row("x"), &mut ex);
        }
        for _ in 0..2 {
            small.push(row("x"), &mut ex);
        }
        assert_eq!(b.total(), one * 10);
        // the small one goes over the total: the big one is asked, the small keeps its rows
        small.push(row("x"), &mut ex);
        assert_eq!(small.len(), 3);
        assert_eq!(big.apply_budget(&mut ex), 1);
        assert_eq!(big.len(), 7);
        assert_eq!(b.total(), one * 10);
        assert_eq!(big.budget_evicted, 1);
        // the big one going over lets its own go at once
        big.push(row("x"), &mut ex);
        assert_eq!(big.len(), 7);
        drop(big);
        assert_eq!(b.total(), one * 3);
    }
}
