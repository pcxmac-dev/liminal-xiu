//! Selection, copy and find (design §8.2, §8.3, §8.5), all reading rows through one function, [`Term::row_text`]
//! (objects' design §15, 1.2): it takes a substitution for runs of cells, none in 0.23, so that objects later give a
//! defined run its fallback line through this one door, and everything else stays text.
//!
//! Places are absolute: a selection keeps the scrollback's line numbers, so it survives scrolling and new output, and
//! is cleared when output changes the cells it covers.

use std::ops::Range;

use crate::cell::{CLUSTER_BIT, Cell, flags};
use crate::scrollback::SbRow;
use crate::tables::Clusters;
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

const SEPARATORS: &str = " \t()[]{}<>'\"`|;:,";

pub(crate) fn push_cell(clusters: &Clusters, cell: &Cell, out: &mut String) {
    if cell.is_cluster() {
        out.extend(clusters.get(cell.ch & !CLUSTER_BIT));
    } else {
        out.push(char::from_u32(cell.ch).unwrap_or(' '));
    }
}

/// One cell of a row as text: its column, its text's byte range in a buffer, and whether it is a blank.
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
    let text = &sb.text;
    let mut col = 0;
    let mut it = text.char_indices().peekable();
    // the leading blanks the runs mark
    let leading: Vec<bool> = sb
        .runs
        .iter()
        .flat_map(|r| std::iter::repeat_n(r.flags & flags::LEADING != 0, r.cells as usize))
        .collect();
    while let Some((i, c)) = it.next() {
        let mut end = i + c.len_utf8();
        if widths.joins_zero_width() {
            while let Some(&(j, m)) = it.peek() {
                if widths.width(m) != 0 {
                    break;
                }
                it.next();
                end = j + m.len_utf8();
            }
        }
        let w = if leading.get(col).copied().unwrap_or(false) {
            1
        } else {
            widths.width(c).max(1)
        };
        if !leading.get(col).copied().unwrap_or(false) {
            out.push(TextCell { col, text: i..end });
        }
        col += w;
    }
    RowText {
        buf: text.to_string(),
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

    fn row_text_at(&self, line: u64) -> Option<RowText> {
        let c = &self.core;
        if c.alt_on {
            let r = c
                .alt
                .row(usize::try_from(line).ok().filter(|&l| l < c.rows)?);
            return Some(screen_row_text(
                &c.clusters,
                &r.cells[..c.cols],
                r.wrapped(),
                r.extras,
            ));
        }
        let first = c.sb.first_abs();
        if line < first {
            return None;
        }
        let i = (line - first) as usize;
        if i < c.sb.len() {
            return Some(sb_row_text(c.sb.get(i)?, c.widths));
        }
        let r = i - c.sb.len();
        if r >= c.rows {
            return None;
        }
        let row = c.primary.row(r);
        let n = if row.never_rewrap() {
            row.cells.len()
        } else {
            c.cols
        };
        Some(screen_row_text(
            &c.clusters,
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

    pub fn selection(&self) -> Option<&Selection> {
        self.core.selection.as_ref()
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

    /// The edge of the word at `p`, across wrapped rows.
    fn word_edge(&self, p: Point, right: bool) -> Point {
        let is_sep = |s: &str| s.chars().all(|c| SEPARATORS.contains(c));
        let Some(rt) = self.row_door(p.line, &NoSubst) else {
            return p;
        };
        let Some(k) = rt
            .cells
            .iter()
            .position(|c| c.col >= p.col)
            .or(rt.cells.len().checked_sub(1))
        else {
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
                    let Some(next) = self.row_door(line + 1, &NoSubst) else {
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
                let Some(prev) = self.row_door(line - 1, &NoSubst) else {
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
        let s = self.core.selection?;
        let (a, b) = s.ordered();
        let mut out = String::new();
        for line in a.line..=b.line {
            let (from, to) = match s.kind {
                SelKind::Block => (a.col.min(b.col), a.col.max(b.col).saturating_add(1)),
                _ => (
                    if line == a.line { a.col } else { 0 },
                    if line == b.line {
                        b.col.saturating_add(1)
                    } else {
                        usize::MAX
                    },
                ),
            };
            let wraps = self.row_text(line, from..to, subst, &mut out);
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
