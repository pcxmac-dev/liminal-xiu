//! The scrollback (design §8.1): rows that left the primary screen, kept compactly as UTF-8 text and style runs, with
//! their `wrapped` and never-rewrap flags, their arrival time and their extras index. Capped by rows and bytes per tab
//! (question 5: 10,000 rows, 32 MiB), and by a total over all tabs (256 MiB) through a shared [`Budget`]: when that is
//! reached, the oldest rows of the largest scrollback go first.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use crate::cell::{Cell, Color, flags};
use crate::grid::{NEVER_REWRAP, Row, WRAPPED};
use crate::tables::{Clusters, Extra, Extras, Link, Links, RowExtras};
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

/// A cell whose boundaries or width differ from the tab's scalar-width rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClusterSpan {
    start: u32,
    bytes: u8,
    width: u8,
}

/// A row's style runs: most rows have one, kept without an allocation of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Runs {
    One(StyleRun),
    Many(Vec<StyleRun>),
    /// Only rows with geometry that scalar widths cannot reproduce need this allocation.
    WithLayout {
        runs: Vec<StyleRun>,
        spans: Vec<ClusterSpan>,
    },
}

impl std::ops::Deref for Runs {
    type Target = [StyleRun];

    fn deref(&self) -> &[StyleRun] {
        match self {
            Runs::One(r) => std::slice::from_ref(r),
            Runs::Many(b) | Runs::WithLayout { runs: b, .. } => b,
        }
    }
}

impl From<Vec<StyleRun>> for Runs {
    fn from(mut v: Vec<StyleRun>) -> Runs {
        if v.len() == 1 {
            Runs::One(v.pop().unwrap())
        } else {
            Runs::Many(v)
        }
    }
}

/// One row in the scrollback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SbRow {
    /// One character per cell (a cluster's in full), none for a wide character's spacer.
    pub text: String,
    pub runs: Runs,
    pub flags: u8,
    pub time: u64,
    pub extras: u32,
}

impl SbRow {
    fn empty() -> SbRow {
        SbRow {
            text: String::new(),
            runs: Runs::Many(Vec::new()),
            flags: 0,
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

    /// What it costs, for the caps: its links' addresses and ids too, counted per run, so a string runs share is
    /// counted more than once and never less (review M4).
    pub fn bytes(&self) -> usize {
        let runs = match &self.runs {
            Runs::One(_) => 0,
            Runs::Many(b) => b.len() * std::mem::size_of::<StyleRun>(),
            Runs::WithLayout { runs, spans } => {
                std::mem::size_of_val(&runs[..]) + std::mem::size_of_val(&spans[..])
            }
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

/// Walk saved text and cell boundaries together for copy, search and reflow.
pub(crate) struct RowReader<'a> {
    text: &'a str,
    offset: usize,
    spans: &'a [ClusterSpan],
    widths: Widths,
}

impl SbRow {
    pub(crate) fn reader(&self, widths: Widths) -> RowReader<'_> {
        let spans = match &self.runs {
            Runs::WithLayout { spans, .. } => spans.as_slice(),
            _ => &[],
        };
        RowReader {
            text: &self.text,
            offset: 0,
            spans,
            widths,
        }
    }
}

impl<'a> RowReader<'a> {
    fn next_cell(&mut self) -> (&'a str, usize) {
        let Some(c) = self.text.chars().next() else {
            return ("", 1);
        };
        let mut bytes = c.len_utf8();
        let mut width = self.widths.width(c).max(1);
        if let Some((span, rest)) = self.spans.split_first()
            && span.start as usize == self.offset
        {
            bytes = usize::from(span.bytes);
            width = usize::from(span.width);
            self.spans = rest;
        } else if self.widths.joins_zero_width() {
            // A saved cell may start with a combining mark printed after a cursor movement.
            let limit = self.spans.first().map_or(self.text.len(), |s| {
                (s.start as usize).saturating_sub(self.offset)
            });
            for mark in self.text[bytes..].chars() {
                if bytes >= limit || self.widths.width(mark) != 0 {
                    break;
                }
                bytes += mark.len_utf8();
            }
        }
        // SbRow::text is public. Replacing it can invalidate a saved byte boundary.
        let (cell, rest) = self
            .text
            .split_at_checked(bytes)
            .unwrap_or_else(|| self.text.split_at(c.len_utf8()));
        self.text = rest;
        self.offset += cell.len();
        (cell, width)
    }

    pub(crate) fn run(&mut self, run: &StyleRun) -> impl Iterator<Item = (&'a str, usize)> {
        let mut left = usize::from(run.cells);
        std::iter::from_fn(move || {
            if left == 0 {
                return None;
            }
            let (s, w) = self.next_cell();
            let width = if run.flags & flags::LEADING != 0 {
                1
            } else {
                w
            };
            left = left.saturating_sub(width);
            Some((s, width))
        })
    }
}

impl Runs {
    /// Release the sparse layout before recycling a compact row's text and style buffers.
    fn discard_layout(&mut self) {
        if let Runs::WithLayout { runs, .. } = self {
            *self = Runs::Many(std::mem::take(runs));
        }
    }
}

/// The tables a row's cells point into.
pub struct Tables<'a> {
    pub widths: Widths,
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

/// Maximum recycled `SbRow::text` capacity kept across evictions: covers any normal line
/// (`MAX_COLS = 1000`) while releasing rare multi-byte cluster outliers.
const RECYCLE_TEXT_CAP_MAX: usize = 2048;
/// Maximum recycled `Runs::Many` `Vec<StyleRun>` capacity kept across evictions.
const RECYCLE_RUNS_CAP_MAX: usize = 64;

#[inline]
fn stash_runs(mut v: Vec<StyleRun>, spare_runs: &mut Vec<StyleRun>) {
    v.clear();
    if v.capacity() <= RECYCLE_RUNS_CAP_MAX && v.capacity() > spare_runs.capacity() {
        *spare_runs = v;
    }
}

/// Compacts `row` (whose cells from `n` on are [`Cell::BLANK`]) into `out`, reusing `out.text`
/// and any `Vec<StyleRun>` buffer from `out.runs` or `spare_runs`.
fn compact_within_into(
    row: &Row,
    n: usize,
    t: &Tables,
    out: &mut SbRow,
    spare_runs: &mut Vec<StyleRun>,
) {
    out.runs.discard_layout();
    let len = kept_len_within(row, n);
    let cells = &row.cells[..len];
    let row_flags = row.flags & (WRAPPED | NEVER_REWRAP | crate::grid::XIU_WROTE);
    out.flags = row_flags;
    out.time = row.time;
    out.extras = row.extras;

    if out.text.capacity() > RECYCLE_TEXT_CAP_MAX {
        out.text = String::new();
    }

    let Some(&first) = cells.first() else {
        out.text.clear();
        match &mut out.runs {
            Runs::Many(v) => {
                v.clear();
                if v.capacity() > RECYCLE_RUNS_CAP_MAX {
                    *v = Vec::new();
                }
            }
            Runs::One(_) | Runs::WithLayout { .. } => out.runs = Runs::Many(Vec::new()),
        }
        return;
    };

    let first_fg = first.fg;
    let first_bg = first.bg;
    let first_style = first.flags & (flags::STYLE | flags::LEADING);
    let first_extra = first.extra;

    // The common row: ASCII bytes in one style (and no wide spacer), checked 8 cells at a time.
    let mut plain_ascii = true;
    let (chunks, rem) = cells.as_chunks::<8>();
    for chunk in chunks {
        let mut d = 0u32;
        for c in chunk {
            d |= (c.ch & !0x7F)
                | (c.fg.0 ^ first_fg.0)
                | (c.bg.0 ^ first_bg.0)
                | (((c.flags ^ first_style) & (flags::STYLE | flags::LEADING | flags::SPACER))
                    as u32)
                | ((c.extra ^ first_extra) as u32);
        }
        if d != 0 {
            plain_ascii = false;
            break;
        }
    }
    if plain_ascii {
        let mut d = 0u32;
        for c in rem {
            d |= (c.ch & !0x7F)
                | (c.fg.0 ^ first_fg.0)
                | (c.bg.0 ^ first_bg.0)
                | (((c.flags ^ first_style) & (flags::STYLE | flags::LEADING | flags::SPACER))
                    as u32)
                | ((c.extra ^ first_extra) as u32);
        }
        if d != 0 {
            plain_ascii = false;
        }
    }

    if plain_ascii {
        let mut bytes = std::mem::take(&mut out.text).into_bytes();
        bytes.clear();
        bytes.extend(cells.iter().map(|c| c.ch as u8));
        out.text = String::from_utf8(bytes).unwrap_or_default();
        let (ul, link) = if first_extra == 0 {
            (Color::DEFAULT, None)
        } else {
            let extra = t.extras.get(first_extra);
            (extra.ul, t.links.get(extra.link).cloned())
        };
        let run = StyleRun {
            cells: cells.len().min(u16::MAX as usize) as u16,
            fg: first_fg,
            bg: first_bg,
            flags: first_style,
            ul,
            link,
        };
        match &mut out.runs {
            Runs::One(existing) => *existing = run,
            Runs::Many(v) | Runs::WithLayout { runs: v, .. } => {
                let old = std::mem::take(v);
                stash_runs(old, spare_runs);
                out.runs = Runs::One(run);
            }
        }
        return;
    }

    // General row: multiple style runs, non-ASCII, wide characters, or combining clusters.
    out.text.clear();
    out.text.reserve(cells.len());
    let mut runs = match std::mem::replace(&mut out.runs, Runs::Many(Vec::new())) {
        Runs::Many(mut v) if v.capacity() > 0 && v.capacity() <= RECYCLE_RUNS_CAP_MAX => {
            v.clear();
            v
        }
        _ => {
            let mut v = std::mem::take(spare_runs);
            v.clear();
            v
        }
    };

    let mut prev_fg = Color::DEFAULT;
    let mut prev_bg = Color::DEFAULT;
    let mut prev_style = 0u16;
    let mut prev_extra = 0u16;
    let mut spans = Vec::new();
    for (i, cell) in cells.iter().enumerate() {
        let style = cell.flags & (flags::STYLE | flags::LEADING);
        let start = out.text.len();
        let width = 1 + usize::from(cell.is_wide());
        let save = if cell.is_spacer() {
            false
        } else if cell.is_cluster() {
            let chars = t.clusters.get(cell.ch & !crate::cell::CLUSTER_BIT);
            out.text.extend(chars);
            chars.split_first().is_some_and(|(base, tail)| {
                !t.widths.joins_zero_width()
                    || t.widths.width(*base) != width
                    || tail.iter().any(|&c| t.widths.width(c) != 0)
            })
        } else {
            let c = cell.char().unwrap_or(' ');
            out.text.push(c);
            // A zero-width scalar can start its own cell after a control in 2027.
            !c.is_ascii() && t.widths.width(c) != width
        };
        if save {
            spans.push(ClusterSpan {
                start: start as u32,
                bytes: (out.text.len() - start) as u8, // at most CLUSTER_MAX UTF-8 scalars
                width: width as u8,
            });
        }
        let same = i > 0
            && cell.fg == prev_fg
            && cell.bg == prev_bg
            && style == prev_style
            && cell.extra == prev_extra
            && runs.last().is_some_and(|r| r.cells < u16::MAX);
        if same {
            runs.last_mut().unwrap().cells += 1;
        } else {
            let (ul, link) = if cell.extra == 0 {
                (Color::DEFAULT, None)
            } else {
                let extra = t.extras.get(cell.extra);
                (extra.ul, t.links.get(extra.link).cloned())
            };
            runs.push(StyleRun {
                cells: 1,
                fg: cell.fg,
                bg: cell.bg,
                flags: style,
                ul,
                link,
            });
            prev_fg = cell.fg;
            prev_bg = cell.bg;
            prev_style = style;
            prev_extra = cell.extra;
        }
    }
    if !spans.is_empty() {
        out.runs = Runs::WithLayout { runs, spans };
    } else if runs.len() == 1 {
        let only = runs.pop().unwrap();
        stash_runs(runs, spare_runs);
        out.runs = Runs::One(only);
    } else {
        out.runs = Runs::Many(runs);
    }
}

/// [`compact`] when the cells from `n` on are exactly [`Cell::BLANK`] (the scroll's own scan found `n`).
pub fn compact_within(row: &Row, n: usize, t: &Tables) -> SbRow {
    let mut out = SbRow::empty();
    let mut spare = Vec::new();
    compact_within_into(row, n, t, &mut out, &mut spare);
    out
}

/// The cells of a compact row again, as many as it holds (a logical line's piece; the caller pads or splits).
pub fn expand(sb: &SbRow, widths: Widths, t: &mut Tables, out: &mut Vec<Cell>) {
    let mut reader = sb.reader(widths);
    for r in sb.runs.iter() {
        let link = r.link.clone().and_then(|l| t.links.intern(l)).unwrap_or(0);
        let extra = t.extras.intern(Extra { ul: r.ul, link }).unwrap_or(0);
        let style = r.flags;
        for (s, w) in reader.run(r) {
            let first = s.chars().next().unwrap_or(' ');
            let mut ch = first as u32;
            if s.len() > first.len_utf8()
                && let Some(i) = t
                    .clusters
                    .add(s.chars().take(crate::tables::CLUSTER_MAX).collect())
            {
                ch = crate::cell::CLUSTER_BIT | i;
            }
            let cell = Cell {
                ch,
                fg: r.fg,
                bg: r.bg,
                flags: style | if w == 2 { flags::WIDE } else { 0 },
                extra,
            };
            out.push(cell);
            if w == 2 {
                out.push(Cell {
                    ch: ' ' as u32,
                    flags: style | flags::SPACER,
                    ..cell
                });
            }
        }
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

/// Local cap evictions caused by a wide prefix wrapping at the bottom margin. A later
/// presentation selector can narrow it back onto the original row. Only displaced rows
/// are held, and dropping this record commits the scroll.
#[derive(Debug)]
pub(crate) struct ScrollUndo {
    displaced: Vec<(SbRow, Option<crate::tables::RowExtra>)>,
    first_remaining: u64,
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
    /// One evicted row kept for buffer reuse (e.g. under `max_bytes` or `Budget` eviction), links cleared.
    spare: Option<SbRow>,
    /// A recycled `StyleRun` buffer saved when a multi-run row is overwritten by a single-run row.
    spare_runs: Vec<StyleRun>,
    /// Allocations on [`Scrollback::push_compact`] (new row shells, text/runs growth, ring growth),
    /// for tests that pin zero-allocation ring reuse at capacity.
    #[cfg(test)]
    pub(crate) push_allocs: u64,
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
            spare: None,
            spare_runs: Vec::new(),
            #[cfg(test)]
            push_allocs: 0,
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

    fn save_spare(&mut self, mut r: SbRow) {
        r.runs.discard_layout();
        // Release any Link Arcs before parking the row shell in `spare`.
        match &mut r.runs {
            Runs::One(run) => run.link = None,
            Runs::Many(v) | Runs::WithLayout { runs: v, .. } => {
                if v.capacity() > RECYCLE_RUNS_CAP_MAX {
                    *v = Vec::new();
                } else {
                    v.clear();
                }
            }
        }
        r.text.clear();
        if r.text.capacity() > RECYCLE_TEXT_CAP_MAX {
            r.text = String::new();
        }
        r.extras = 0;
        let replace = self
            .spare
            .as_ref()
            .is_none_or(|s| r.text.capacity() > s.text.capacity());
        if replace {
            if let Some(old) = self.spare.replace(r)
                && let Runs::Many(v) = old.runs
            {
                stash_runs(v, &mut self.spare_runs);
            }
        } else if let Runs::Many(v) = r.runs {
            stash_runs(v, &mut self.spare_runs);
        }
    }

    fn pop_front_row(&mut self, extras: &mut RowExtras) -> Option<SbRow> {
        let r = self.rows.pop_front()?;
        self.bytes -= r.bytes();
        extras.release(r.extras);
        self.evicted += 1;
        Some(r)
    }

    fn pop_front(&mut self, extras: &mut RowExtras) -> bool {
        match self.pop_front_row(extras) {
            Some(r) => {
                self.save_spare(r);
                true
            }
            None => false,
        }
    }

    /// Adds a row at the bottom; the oldest go past the caps. Answers how many rows went.
    pub fn push(&mut self, row: SbRow, extras: &mut RowExtras) -> usize {
        if self.max_rows == 0 {
            extras.release(row.extras);
            self.evicted += 1;
            return 1 + self.report(extras);
        }
        let mut gone = 0;
        while self.rows.len() >= self.max_rows && self.pop_front(extras) {
            gone += 1;
        }
        self.bytes += row.bytes();
        self.rows.push_back(row);
        while (self.rows.len() > self.max_rows || self.bytes > self.max_bytes)
            && self.pop_front(extras)
        {
            gone += 1;
        }
        gone + self.report(extras)
    }

    pub(crate) fn push_reversible(
        &mut self,
        row: SbRow,
        extras: &mut RowExtras,
    ) -> (usize, ScrollUndo) {
        let mut displaced = Vec::new();
        let incoming = row.bytes();
        while !self.rows.is_empty()
            && (self.len() >= self.max_rows || self.bytes.saturating_add(incoming) > self.max_bytes)
        {
            let old = self.rows.pop_front().unwrap();
            self.bytes -= old.bytes();
            self.evicted += 1;
            let extra = extras.take(old.extras);
            displaced.push((old, extra));
        }
        let first_remaining = self.evicted;
        let gone = displaced.len() + self.push(row, extras);
        (
            gone,
            ScrollUndo {
                displaced,
                first_remaining,
            },
        )
    }

    /// Take the provisional row back. Its extras, if it survived, move back to the screen.
    /// Shared-budget evictions may have taken additional history between input chunks.
    pub(crate) fn rollback(&mut self, undo: ScrollUndo, extras: &mut RowExtras) -> i64 {
        let before = self.evicted;
        if self.pop_back().is_none() {
            // The cap also removed the provisional row. It now belongs to the screen again.
            self.evicted -= 1;
        }
        if self.evicted == undo.first_remaining {
            for (mut row, extra) in undo.displaced.into_iter().rev() {
                row.extras = extra.map_or(0, |value| {
                    extras.released -= 1;
                    extras.add(value)
                });
                self.bytes += row.bytes();
                self.rows.push_front(row);
                self.evicted -= 1;
            }
        }
        self.report(extras);
        self.evicted as i64 - before as i64
    }

    /// Compacts a screen row directly into the scrollback, reusing an evicted row's storage when
    /// at capacity so steady-state scrolling allocates nothing per line. Answers how many rows went.
    pub fn push_compact(
        &mut self,
        row: &Row,
        n: usize,
        t: &Tables,
        extras: &mut RowExtras,
    ) -> usize {
        if self.max_rows == 0 {
            extras.release(row.extras);
            self.evicted += 1;
            return 1 + self.report(extras);
        }
        let mut gone = 0;
        let mut recycled: Option<SbRow> = None;
        while self.rows.len() >= self.max_rows {
            let Some(r) = self.pop_front_row(extras) else {
                break;
            };
            gone += 1;
            if let Some(prev) = recycled.replace(r) {
                self.save_spare(prev);
            }
        }
        let recycled = recycled.or_else(|| self.spare.take());
        let mut slot = match recycled {
            Some(s) => s,
            None => {
                #[cfg(test)]
                {
                    self.push_allocs += 1;
                }
                SbRow::empty()
            }
        };
        #[cfg(test)]
        let text_before = (slot.text.as_ptr(), slot.text.capacity());
        #[cfg(test)]
        let runs_before = match &slot.runs {
            Runs::Many(v) if v.capacity() > 0 && v.capacity() <= RECYCLE_RUNS_CAP_MAX => {
                (v.as_ptr(), v.capacity())
            }
            _ => (self.spare_runs.as_ptr(), self.spare_runs.capacity()),
        };
        compact_within_into(row, n, t, &mut slot, &mut self.spare_runs);
        #[cfg(test)]
        {
            if slot.text.capacity() != text_before.1
                || (text_before.1 > 0 && slot.text.as_ptr() != text_before.0)
            {
                self.push_allocs += 1;
            }
            if let Runs::Many(v) = &slot.runs
                && v.capacity() > 0
                && (v.capacity() != runs_before.1 || v.as_ptr() != runs_before.0)
            {
                self.push_allocs += 1;
            }
        }
        self.bytes += slot.bytes();
        #[cfg(test)]
        let deque_cap_before = self.rows.capacity();
        self.rows.push_back(slot);
        #[cfg(test)]
        if self.rows.capacity() != deque_cap_before {
            self.push_allocs += 1;
        }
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
    fn narrowing_a_wrap_restores_history_extras_and_budget() {
        use crate::tables::RowExtra;

        for max_bytes in [row("a").bytes(), usize::MAX] {
            let budget = Budget::new(1 << 20);
            let mut sb = Scrollback::new(1, max_bytes, Some(budget.clone()));
            let mut extras = RowExtras::default();
            let mut old = row("a");
            old.extras = extras.add(RowExtra { data: vec![17] });
            let initial_bytes = old.bytes();
            sb.push(old, &mut extras);

            let (gone, undo) = sb.push_reversible(row("longer"), &mut extras);
            assert_eq!(sb.rollback(undo, &mut extras), -(gone as i64));
            let restored = sb.get(0).unwrap();
            assert_eq!(restored.text, "a");
            assert_eq!(extras.get(restored.extras).unwrap().data, [17]);
            assert_eq!(extras.released, 0);
            assert_eq!(sb.first_abs(), 0);
            assert_eq!(sb.bytes(), initial_bytes);
            assert_eq!(budget.total(), initial_bytes);
        }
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

    #[test]
    fn push_compact_at_capacity_reuses_storage_without_allocations() {
        let mut clusters = Clusters::default();
        let mut extras = Extras::default();
        let mut links = Links::default();
        let mut row_extras = RowExtras::default();
        let t = Tables {
            widths: Widths::default(),
            clusters: &mut clusters,
            extras: &mut extras,
            links: &mut links,
        };
        let cap = 16;
        let mut sb = Scrollback::new(cap, usize::MAX, None);
        let make_row = |s: &str| {
            let mut r = Row::new(80);
            for (i, b) in s.bytes().enumerate() {
                r.cells[i].ch = b as u32;
            }
            r
        };
        // Fill the ring to capacity with 60-byte ASCII rows.
        for i in 0..cap {
            let text = format!("init-{i:04}-{}", "a".repeat(50));
            let r = make_row(&text);
            assert_eq!(sb.push_compact(&r, text.len(), &t, &mut row_extras), 0);
        }
        assert_eq!(sb.len(), cap);
        let ptrs: std::collections::HashSet<usize> =
            sb.iter().map(|r| r.text.as_ptr() as usize).collect();
        let allocs_before = sb.push_allocs;
        // Push N more lines of <= 60 bytes: every slot reuses its evicted buffer (zero allocations).
        let n = 200;
        for i in 0..n {
            let pad = 20 + (i % 30);
            let text = format!("line-{i:04}-{}", "b".repeat(pad));
            let r = make_row(&text);
            assert_eq!(sb.push_compact(&r, text.len(), &t, &mut row_extras), 1);
        }
        assert_eq!(
            sb.push_allocs,
            allocs_before,
            "scrollback at capacity allocated {} times across {n} pushes",
            sb.push_allocs - allocs_before
        );
        assert_eq!(sb.len(), cap);
        assert_eq!(sb.first_abs(), n as u64);
        for (idx, row) in sb.iter().enumerate() {
            assert!(
                ptrs.contains(&(row.text.as_ptr() as usize)),
                "row {idx} did not reuse one of the ring's existing text buffers"
            );
            let line_no = n - cap + idx;
            let pad = 20 + (line_no % 30);
            let expected = format!("line-{line_no:04}-{}", "b".repeat(pad));
            assert_eq!(row.text, expected);
        }
    }
}
