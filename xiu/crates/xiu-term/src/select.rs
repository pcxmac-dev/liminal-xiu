//! Selection, copy and find (design §8.2, §8.3, §8.5), all reading rows through one function, [`Term::row_text`]
//! (objects' design §15, 1.2): it takes a substitution for runs of cells, none in 0.23, so that objects later give a
//! defined run its fallback line through this one door, and everything else stays text.
//!
//! Places are absolute: a selection keeps the scrollback's line numbers, so it survives scrolling and new output, and
//! is cleared when output changes the cells it covers.

use std::ops::Range;

use crate::cell::{CLUSTER_BIT, Cell, flags};
use crate::grid::Row;
use crate::scrollback::SbRow;
use crate::tables::{Clusters, Link};
use crate::term::Term;
use crate::width::Widths;

/// A cell's place: an absolute line (the scrollback's numbering on the primary screen, the row on the alternate one)
/// and a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub line: u64,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelKind {
    /// By drag.
    Chars,
    /// Double click: words, the separators white space and ``()[]{}<>'"`|;:,``.
    Words,
    /// Triple click: the logical line, across its wraps.
    Lines,
    /// Alt+drag: a block.
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub kind: SelKind,
    pub alt: bool,
    pub anchor: Point,
    pub head: Point,
}

impl Selection {
    pub fn ordered(&self) -> (Point, Point) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub(crate) fn covers_row(&self, line: u64, alt: bool) -> bool {
        let (a, b) = self.ordered();
        alt == self.alt && a.line <= line && line <= b.line
    }

    /// Half-open columns before widening to whole cells, for comparing damage
    /// without unpacking history. An open right edge extends to the end of the row.
    pub fn columns(&self, line: u64) -> Option<Range<usize>> {
        let (a, b) = self.ordered();
        if !(a.line..=b.line).contains(&line) {
            return None;
        }
        if self.kind == SelKind::Block {
            return Some(a.col.min(b.col)..a.col.max(b.col).saturating_add(1));
        }
        let start = if line == a.line { a.col } else { 0 };
        let end = if line == b.line {
            b.col.saturating_add(1)
        } else {
            usize::MAX
        };
        Some(start..end)
    }
}

/// A run of cells a substitution replaces with its own text (objects' fallback line, later).
pub trait RunSubst {
    /// At `col` of a row whose extras index is `extras`: the cells the run covers and its text, or None.
    fn run(&self, extras: u32, col: usize) -> Option<(usize, String)>;
}

/// No substitution: every cell is its text (0.23).
pub struct NoSubst;

impl RunSubst for NoSubst {
    fn run(&self, _extras: u32, _col: usize) -> Option<(usize, String)> {
        None
    }
}

/// A match of find: from `start` to `end`, both cells included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub start: Point,
    pub end: Point,
}

const SEPARATORS: &str = "()[]{}<>'\"`|;:,";

pub(crate) fn push_cell(clusters: &Clusters, cell: &Cell, out: &mut String) {
    if cell.is_cluster() {
        out.extend(clusters.get(cell.ch & !CLUSTER_BIT));
    } else {
        out.push(char::from_u32(cell.ch).unwrap_or(' '));
    }
}

enum SourceRow<'a> {
    Screen(&'a Row),
    History(&'a SbRow),
}

/// One cell of a row as text: its column and its text's byte range in a buffer.
#[derive(Clone, Debug)]
struct TextCell {
    col: usize,
    text: Range<usize>,
}

/// A row as cells of text.
struct RowText {
    buf: String,
    cells: Vec<TextCell>,
    wrapped: bool,
    extras: u32,
    /// The row's width in cells.
    width: usize,
}

fn screen_row_text(clusters: &Clusters, cells: &[Cell], wrapped: bool, extras: u32) -> RowText {
    let mut buf = String::new();
    let mut out = Vec::with_capacity(cells.len());
    for (col, c) in cells.iter().enumerate() {
        if c.is_spacer() || c.flags & flags::LEADING != 0 {
            continue;
        }
        let s = buf.len();
        push_cell(clusters, c, &mut buf);
        out.push(TextCell {
            col,
            text: s..buf.len(),
        });
    }
    RowText {
        buf,
        cells: out,
        wrapped,
        extras,
        width: cells.len(),
    }
}

fn sb_row_text(sb: &SbRow, widths: Widths) -> RowText {
    let mut out = Vec::new();
    let mut reader = sb.reader(widths);
    let mut offset = 0;
    let mut col = 0;
    for run in sb.runs.iter() {
        for (s, width) in reader.run(run) {
            let end = offset + s.len();
            if run.flags & flags::LEADING == 0 {
                out.push(TextCell {
                    col,
                    text: offset..end,
                });
            }
            offset = end;
            col += width;
        }
    }
    RowText {
        buf: sb.text.clone(),
        cells: out,
        wrapped: sb.wrapped(),
        extras: sb.extras,
        width: sb.cells(),
    }
}

impl Term {
    /// The rows a selection or find can reach: the scrollback's and the screen's on the primary screen.
    pub fn first_line(&self) -> u64 {
        if self.core.alt_on {
            0
        } else {
            self.core.sb.first_abs()
        }
    }

    pub fn last_line(&self) -> u64 {
        if self.core.alt_on {
            self.core.rows as u64 - 1
        } else {
            self.core.abs_row(self.core.rows - 1)
        }
    }

    /// The absolute line of a screen row seen `scrolled` rows back.
    pub fn line_of(&self, screen_row: usize, scrolled: usize) -> u64 {
        if self.core.alt_on {
            screen_row as u64
        } else {
            self.core
                .abs_row(screen_row)
                .saturating_sub(scrolled as u64)
        }
    }

    fn source_row(&self, line: u64) -> Option<SourceRow<'_>> {
        let top = self.line_of(0, 0);
        if line < top {
            let i = usize::try_from(line.checked_sub(self.first_line())?).ok()?;
            return self.scrollback().get(i).map(SourceRow::History);
        }
        let r = usize::try_from(line - top).ok()?;
        (r < self.rows()).then(|| SourceRow::Screen(self.row(r)))
    }

    fn row_text_at(&self, line: u64) -> Option<RowText> {
        let row = match self.source_row(line)? {
            SourceRow::History(sb) => return Some(sb_row_text(sb, self.widths())),
            SourceRow::Screen(row) => row,
        };
        let n = if row.never_rewrap() && !self.alt_screen() {
            row.cells.len()
        } else {
            self.cols()
        };
        Some(screen_row_text(
            &self.core.clusters,
            &row.cells[..n],
            row.wrapped(),
            row.extras,
        ))
    }

    /// The one door rows are read through (objects' design §15, 1.2; review M6): a row's text and its column map,
    /// through `subst`. A substituted run is one piece of text at its first column standing for all its cells.
    /// Copy ([`Term::row_text`]), find and word edges all read here, so they see the same text.
    fn row_door(&self, line: u64, subst: &dyn RunSubst) -> Option<RowText> {
        let rt = self.row_text_at(line)?;
        let mut runs: Vec<(usize, usize, String)> = Vec::new();
        let mut skip_to = 0;
        for (k, cell) in rt.cells.iter().enumerate() {
            if cell.col < skip_to {
                continue;
            }
            if let Some((n, s)) = subst.run(rt.extras, cell.col) {
                skip_to = cell.col + n.max(1);
                runs.push((k, skip_to, s));
            }
        }
        if runs.is_empty() {
            return Some(rt);
        }
        let mut buf = String::with_capacity(rt.buf.len());
        let mut cells = Vec::with_capacity(rt.cells.len());
        let mut runs = runs.into_iter().peekable();
        let mut skip_to = 0;
        for (k, cell) in rt.cells.iter().enumerate() {
            if cell.col < skip_to {
                continue;
            }
            let s = buf.len();
            match runs.next_if(|r| r.0 == k) {
                Some((_, end, text)) => {
                    buf.push_str(&text);
                    skip_to = end;
                }
                None => buf.push_str(&rt.buf[cell.text.clone()]),
            }
            cells.push(TextCell {
                col: cell.col,
                text: s..buf.len(),
            });
        }
        Some(RowText { buf, cells, ..rt })
    }

    /// The text of one row's cells in `cols`, through `subst` (objects' design §15, 1.2). Trailing blanks are
    /// trimmed when the range reaches the end of a row that does not wrap. Answers whether the row wraps.
    pub fn row_text(
        &self,
        line: u64,
        cols: Range<usize>,
        subst: &dyn RunSubst,
        out: &mut String,
    ) -> bool {
        let Some(rt) = self.row_door(line, subst) else {
            return false;
        };
        let start = out.len();
        for cell in &rt.cells {
            if cell.col < cols.start {
                continue;
            }
            if cell.col >= cols.end {
                break;
            }
            out.push_str(&rt.buf[cell.text.clone()]);
        }
        if !rt.wrapped || cols.end < rt.width {
            let trimmed = out[start..].trim_end_matches(' ').len();
            out.truncate(start + trimmed);
        }
        rt.wrapped
    }

    // ---- selection ----

    /// Look up one cell using the same boundaries as copy. History owns its link
    /// addresses and saved cluster spans, independently of the live intern tables.
    fn cell_span(&self, line: u64, col: usize) -> Option<(Range<usize>, Option<&Link>)> {
        if col >= self.cols() {
            return None;
        }
        match self.source_row(line)? {
            SourceRow::Screen(row) => {
                let start = col.checked_sub(usize::from(row.cells[col].is_spacer()))?;
                let cell = &row.cells[start];
                let link = self.core.links.get(self.cell_extra(cell).link);
                Some((start..start + 1 + usize::from(cell.is_wide()), link))
            }
            SourceRow::History(row) => {
                let mut reader = row.reader(self.widths());
                let mut start = 0;
                for run in row.runs.iter() {
                    for (_, width) in reader.run(run) {
                        if col < start + width {
                            return Some((start..start + width, run.link.as_ref()));
                        }
                        start += width;
                    }
                }
                // Compact history omits plain trailing blanks. The panel pads them.
                Some((col..col + 1, None))
            }
        }
    }

    /// A visible column on an absolute row, snapped to the lead of a wide cell.
    pub fn selection_point(&self, line: u64, col: usize) -> Option<Point> {
        let (span, _) = self.cell_span(line, col)?;
        Some(Point {
            line,
            col: span.start,
        })
    }

    /// The untrusted OSC 8 address at a point, without acting on it.
    pub fn link_at_point(&self, p: Point) -> Option<&str> {
        let (_, link) = self.cell_span(p.line, p.col)?;
        Some(&link?.uri)
    }

    pub fn selection(&self) -> Option<&Selection> {
        self.core.selection.as_ref()
    }

    /// Columns to highlight and copy. A rectangular edge may cut a different
    /// wide cell in each row. Include both halves wherever that happens.
    pub fn selected_columns(&self, line: u64) -> Option<Range<usize>> {
        let mut cols = self.selection()?.columns(line)?;
        if cols.start > 0 {
            cols.start = self.cell_span(line, cols.start)?.0.start;
        }
        if cols.end < self.cols() {
            cols.end = self.cell_span(line, cols.end - 1)?.0.end;
        }
        Some(cols)
    }

    pub fn clear_selection(&mut self) {
        self.core.selection = None;
    }

    /// Starts a selection at `p`.
    pub fn select_start(&mut self, p: Point, kind: SelKind) {
        let alt = self.core.alt_on;
        let mut s = Selection {
            kind,
            alt,
            anchor: p,
            head: p,
        };
        self.expand_selection(&mut s);
        self.core.selection = Some(s);
    }

    /// Moves the selection's free end (a drag, or Shift+click).
    pub fn select_extend(&mut self, p: Point) {
        if let Some(mut s) = self.core.selection {
            s.head = p;
            self.expand_selection(&mut s);
            self.core.selection = Some(s);
        }
    }

    fn expand_selection(&self, s: &mut Selection) {
        let forward = s.anchor <= s.head;
        let (mut a, mut b) = s.ordered();
        match s.kind {
            SelKind::Chars | SelKind::Block => {}
            SelKind::Words => {
                a = self.word_edge(a, false);
                b = self.word_edge(b, true);
            }
            SelKind::Lines => {
                while a.line > self.first_line() && self.wraps(a.line - 1) {
                    a.line -= 1;
                }
                while self.wraps(b.line) && b.line < self.last_line() {
                    b.line += 1;
                }
                a.col = 0;
                b.col = usize::MAX;
            }
        }
        if forward {
            s.anchor = a;
            s.head = b;
        } else {
            s.anchor = b;
            s.head = a;
        }
    }

    fn wraps(&self, line: u64) -> bool {
        self.row_door(line, &NoSubst).is_some_and(|r| r.wrapped)
    }

    fn word_row(&self, line: u64) -> Option<RowText> {
        let mut row = self.row_door(line, &NoSubst)?;
        // Restore plain blanks discarded by compaction for double clicks in
        // padding. A wrapped row's final gap before a wide cell is not text.
        if !row.wrapped && row.width < self.cols() {
            let space = row.buf.len();
            row.buf.push(' ');
            row.cells
                .extend((row.width..self.cols()).map(|col| TextCell {
                    col,
                    text: space..space + 1,
                }));
        }
        Some(row)
    }

    /// The edge of the word at `p`, across wrapped rows.
    fn word_edge(&self, p: Point, right: bool) -> Point {
        let is_sep = |s: &str| {
            s.chars()
                .all(|c| c.is_whitespace() || SEPARATORS.contains(c))
        };
        let Some(rt) = self.word_row(p.line) else {
            return p;
        };
        let Some(k) = rt.cells.iter().rposition(|c| c.col <= p.col) else {
            return p;
        };
        let sep = is_sep(&rt.buf[rt.cells[k].text.clone()]);
        let mut line = p.line;
        let mut rt = rt;
        let mut k = k;
        loop {
            if right {
                if k + 1 < rt.cells.len() {
                    if is_sep(&rt.buf[rt.cells[k + 1].text.clone()]) != sep {
                        break;
                    }
                    k += 1;
                } else if rt.wrapped && line < self.last_line() {
                    let Some(next) = self.word_row(line + 1) else {
                        break;
                    };
                    if next
                        .cells
                        .first()
                        .is_none_or(|c| is_sep(&next.buf[c.text.clone()]) != sep)
                    {
                        break;
                    }
                    line += 1;
                    rt = next;
                    k = 0;
                } else {
                    break;
                }
            } else if k > 0 {
                if is_sep(&rt.buf[rt.cells[k - 1].text.clone()]) != sep {
                    break;
                }
                k -= 1;
            } else if line > self.first_line() && self.wraps(line - 1) {
                let Some(prev) = self.word_row(line - 1) else {
                    break;
                };
                if prev
                    .cells
                    .last()
                    .is_none_or(|c| is_sep(&prev.buf[c.text.clone()]) != sep)
                {
                    break;
                }
                line -= 1;
                k = prev.cells.len() - 1;
                rt = prev;
            } else {
                break;
            }
        }
        // a wide character's spacer belongs to its cell: copy reads the cell whole
        Point {
            line,
            col: rt.cells[k].col,
        }
    }

    /// The selection as text (design §8.3): wrapped rows join without a newline, trailing blanks trimmed, spacers
    /// skipped, clusters whole, a block line by line.
    pub fn selection_text(&self) -> Option<String> {
        self.selection_text_with(&NoSubst)
    }

    /// [`Term::selection_text`] through a substitution (objects' design §15, 1.2).
    pub fn selection_text_with(&self, subst: &dyn RunSubst) -> Option<String> {
        let s = self.selection()?;
        let (a, b) = s.ordered();
        let mut out = String::new();
        for line in a.line..=b.line {
            let wraps = self.row_text(line, self.selected_columns(line)?, subst, &mut out);
            if line != b.line && (!wraps || s.kind == SelKind::Block) {
                out.push('\n');
            }
        }
        Some(out)
    }

    // ---- find (design §8.5) ----

    /// Every match of `query` (plain text, case ignored) over the scrollback and the screen, by logical lines.
    pub fn find_all(&self, query: &str) -> Vec<Match> {
        self.find_all_with(query, &NoSubst)
    }

    /// [`Term::find_all`] through a substitution: find sees what copy gives (objects' design §15, 1.2; review M6).
    pub fn find_all_with(&self, query: &str, subst: &dyn RunSubst) -> Vec<Match> {
        let q: Vec<char> = query.chars().map(fold).collect();
        if q.is_empty() {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut line = self.first_line();
        let last = self.last_line();
        while line <= last {
            // a logical line: its characters with their places
            let mut chars: Vec<(char, Point)> = Vec::new();
            let start = line;
            while let Some(rt) = self.row_door(line, subst) {
                for c in &rt.cells {
                    for ch in rt.buf[c.text.clone()].chars() {
                        chars.push((fold(ch), Point { line, col: c.col }));
                    }
                }
                let wraps = rt.wrapped;
                line += 1;
                if !wraps || line > last {
                    break;
                }
            }
            if line == start {
                // a line that cannot be read (never on the screens): step past it
                line += 1;
            }
            if chars.len() >= q.len() {
                for i in 0..=chars.len() - q.len() {
                    if chars[i..i + q.len()]
                        .iter()
                        .map(|c| c.0)
                        .eq(q.iter().copied())
                    {
                        found.push(Match {
                            start: chars[i].1,
                            end: chars[i + q.len() - 1].1,
                        });
                    }
                }
            }
        }
        found
    }

    /// The next match after `from` (Enter), or the one before it (Shift+Enter), wrapping around.
    pub fn find_next(&self, query: &str, from: Point, backward: bool) -> Option<Match> {
        let all = self.find_all(query);
        if backward {
            all.iter()
                .rev()
                .find(|m| m.start < from)
                .or(all.last())
                .copied()
        } else {
            all.iter().find(|m| m.start > from).or(all.first()).copied()
        }
    }
}

/// Case folded, one character for one (plain find, design §8.5).
fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}
