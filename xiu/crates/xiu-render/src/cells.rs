//! Screen cells to physical-pixel rectangles. Atlas lookup happens after these three
//! layers are built, so grouping glyphs by atlas page cannot reorder the layers.

use std::ops::Range;
use xiu_core::grid::{CellSize, Margins, cell_origin};
use xiu_scheme::Theme;
use xiu_term::cell::{Cell, Color, Underline, flags};
use xiu_term::{CursorShape, Term};

use crate::glyphs::Face;
use crate::viewport::{Row, Viewport};

/// Presentation state owned by the tab or line shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellLook {
    /// A stable, distinct, nonzero ID for each tab. Zero belongs to the painter's line shell.
    pub identity: u64,
    pub cursor_visible: bool,
    /// The current cursor blink phase. Steady cursors ignore it.
    pub blink_on: bool,
}

impl CellLook {
    pub(crate) const LINE_SHELL: Self = Self {
        identity: 0,
        cursor_visible: true,
        blink_on: true,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GlyphRef {
    pub row: usize,
    pub col: usize,
    pub width: usize,
    pub face: Face,
    preedit: Option<(usize, usize)>,
}

impl GlyphRef {
    #[cfg(test)]
    pub fn text<'a>(self, term: &Term, scratch: &'a mut String) -> &'a str {
        self.visible_text(term, None, "", scratch)
    }

    pub fn visible_text<'a>(
        self,
        term: &Term,
        source: Option<Row>,
        preedit: &'a str,
        scratch: &'a mut String,
    ) -> &'a str {
        if let Some((start, end)) = self.preedit {
            return &preedit[start..end];
        }
        let row = source.unwrap_or_else(|| Row::screen(term, self.row));
        scratch.clear();
        row.cell_text(term, &row.cells[self.col], scratch);
        scratch
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellInstance {
    pub rect: [f32; 4],
    pub tint: [f32; 4],
    pub glyph: Option<GlyphRef>,
}

#[derive(Debug, Default)]
pub(crate) struct CellLayers {
    pub back: Vec<CellInstance>,
    pub text: Vec<CellInstance>,
    pub front: Vec<CellInstance>,
}

type Rgb = [u8; 3];

#[derive(Clone, Copy)]
struct Ink {
    fg: Rgb,
    bg: Rgb,
    solid_bg: bool,
}

impl Ink {
    fn of(term: &Term, cell: &Cell) -> Self {
        let reverse = term.modes().reverse;
        // DECSCNM swaps just the two defaults. SGR inverse then swaps the resolved pair.
        let mut fg = term.color_of(cell.fg, !reverse);
        let mut bg = term.color_of(cell.bg, reverse);
        let inverse = cell.flags & flags::INVERSE != 0;
        if inverse {
            std::mem::swap(&mut fg, &mut bg);
        }
        if cell.flags & flags::FAINT != 0 {
            fg = std::array::from_fn(|i| fg[i].midpoint(bg[i]));
        }
        Self {
            fg,
            bg,
            solid_bg: cell.bg != Color::DEFAULT || inverse || reverse,
        }
    }
}

fn underline(flags: u16) -> Underline {
    match (flags & flags::UL_MASK) >> flags::UL_SHIFT {
        1 => Underline::Single,
        2 => Underline::Double,
        3 => Underline::Curly,
        4 => Underline::Dotted,
        5 => Underline::Dashed,
        _ => Underline::None,
    }
}

fn face(flags: u16) -> Face {
    match (flags & flags::BOLD != 0, flags & flags::ITALIC != 0) {
        (false, false) => Face::Regular,
        (true, false) => Face::Bold,
        (false, true) => Face::Italic,
        (true, true) => Face::BoldItalic,
    }
}

fn has_ink(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !xiu_term::default_ignorable(c)
}

fn glyph(
    term: &Term,
    source: Row,
    row: usize,
    col: usize,
    cell: &Cell,
    cluster: &mut String,
) -> Option<GlyphRef> {
    if cell.flags & (flags::SPACER | flags::LEADING | flags::INVISIBLE) != 0 {
        return None;
    }
    let visible = if let Some(c) = cell.char() {
        has_ink(c)
    } else {
        cluster.clear();
        source.cell_text(term, cell, cluster);
        cluster.chars().any(has_ink)
    };
    visible.then(|| GlyphRef {
        row,
        col,
        width: (1 + usize::from(cell.is_wide())).min(term.cols() - col),
        face: face(cell.flags),
        preedit: None,
    })
}

#[derive(Clone, Copy)]
pub(crate) struct Grid {
    pub(crate) cell: CellSize,
    pub(crate) margins: Margins,
    pub(crate) scale: f64,
    pub(crate) srgb: bool,
}

impl Grid {
    fn rect(self, row: usize, cols: Range<usize>) -> [u32; 4] {
        let (x, y) = cell_origin(row, cols.start, self.cell, self.margins);
        [x, y, cols.len() as u32 * self.cell.width, self.cell.height]
    }

    fn instance(self, rect: [u32; 4], rgb: Rgb, glyph: Option<GlyphRef>) -> CellInstance {
        let [r, g, b] = Theme::colour(rgb, self.srgb);
        CellInstance {
            rect: rect.map(|n| n as f32),
            tint: [r, g, b, 1.0],
            glyph,
        }
    }

    fn thickness(self) -> u32 {
        (self.scale.max(1.0).round() as u32).min(self.cell.height)
    }

    fn draw_underline(
        self,
        rect: [u32; 4],
        style: Underline,
        rgb: Rgb,
        front: &mut Vec<CellInstance>,
    ) {
        let [x, y, width, height] = rect;
        let t = self.thickness();
        let bottom = y + height - t;
        let mut line = |x, y, width| front.push(self.instance([x, y, width, t], rgb, None));
        match style {
            Underline::None => {}
            Underline::Single => line(x, bottom, width),
            Underline::Double => {
                let upper = y + height.saturating_sub(3 * t);
                if upper < bottom {
                    line(x, upper, width);
                }
                line(x, bottom, width);
            }
            Underline::Curly => {
                // Alternate two-thickness steps between the bottom two bands.
                let upper = y + height.saturating_sub(2 * t);
                for (i, dx) in (0..width).step_by((2 * t) as usize).enumerate() {
                    line(
                        x + dx,
                        if i % 2 == 0 { upper } else { bottom },
                        (2 * t).min(width - dx),
                    );
                }
            }
            Underline::Dotted | Underline::Dashed => {
                let (ink, gap) = if style == Underline::Dotted {
                    (t, t)
                } else {
                    (3 * t, 2 * t)
                };
                for dx in (0..width).step_by((ink + gap) as usize) {
                    line(x + dx, bottom, ink.min(width - dx));
                }
            }
        }
    }
}

/// An independent run for each kind of rectangle. A colour or style change in one
/// does not break a run of another kind (e.g. an underline beneath two backgrounds).
struct Run<T> {
    start: usize,
    value: Option<T>,
}

impl<T: Copy + PartialEq> Run<T> {
    fn new() -> Self {
        Self {
            start: 0,
            value: None,
        }
    }

    fn change(&mut self, col: usize, next: Option<T>, draw: impl FnOnce(Range<usize>, T)) {
        if self.value != next {
            if let Some(value) = self.value {
                draw(self.start..col, value);
            }
            self.start = col;
            self.value = next;
        }
    }
}

/// Append one row's background, glyph and decoration instances. The final column
/// boundary closes any remaining runs. The cursor is appended after *all* rows.
fn prepare_row(
    term: &Term,
    source: Row,
    row: usize,
    grid: Grid,
    cluster: &mut String,
    out: &mut CellLayers,
) {
    let mut background = Run::new();
    let mut under = Run::new();
    let mut strike = Run::new();
    let mut over = Run::new();
    let cells = source.cells;
    for col in 0..=cells.len() {
        let mut bg = None;
        let mut ul = None;
        let mut strike_colour = None;
        let mut over_colour = None;
        if let Some(cell) = cells.get(col) {
            if cell.is_spacer() {
                // The first half owns the pen and spans both columns, including its decorations.
                continue;
            }
            let ink = Ink::of(term, cell);
            bg = ink.solid_bg.then_some(ink.bg);
            if cell.flags & flags::INVISIBLE == 0 {
                let style = underline(cell.flags);
                if style != Underline::None {
                    let (colour, _) = source.decoration(term, cell);
                    ul = Some((
                        style,
                        if colour == Color::DEFAULT {
                            ink.fg
                        } else {
                            term.color_of(colour, true)
                        },
                    ));
                }
                strike_colour = (cell.flags & flags::STRIKE != 0).then_some(ink.fg);
                over_colour = (cell.flags & flags::OVERLINE != 0).then_some(ink.fg);
                if let Some(g) = glyph(term, source, row, col, cell, cluster) {
                    out.text.push(grid.instance(
                        grid.rect(row, col..col + g.width),
                        ink.fg,
                        Some(g),
                    ));
                }
            }
        }
        background.change(col, bg, |cols, rgb| {
            out.back
                .push(grid.instance(grid.rect(row, cols), rgb, None))
        });
        under.change(col, ul, |cols, (style, rgb)| {
            grid.draw_underline(grid.rect(row, cols), style, rgb, &mut out.front)
        });
        strike.change(col, strike_colour, |cols, rgb| {
            let [x, y, w, h] = grid.rect(row, cols);
            let t = grid.thickness();
            out.front
                .push(grid.instance([x, y + (h / 2).min(h - t), w, t], rgb, None));
        });
        over.change(col, over_colour, |cols, rgb| {
            let [x, y, w, _] = grid.rect(row, cols);
            out.front
                .push(grid.instance([x, y, w, grid.thickness()], rgb, None));
        });
    }
}

fn prepare_cursor(
    term: &Term,
    look: CellLook,
    view: Viewport,
    grid: Grid,
    cluster: &mut String,
    front: &mut Vec<CellInstance>,
) {
    let Some(row) = view.cursor_row(term) else {
        return;
    };
    let (shape, blinks) = term.cursor_style();
    if !look.cursor_visible || !term.modes().cursor_visible || (blinks && !look.blink_on) {
        return;
    }
    let cursor = term.cursor();
    let cells = term.row_cells(cursor.row);
    let col = if cells[cursor.col].is_spacer() {
        cursor.col.saturating_sub(1)
    } else {
        cursor.col
    };
    let cell = &cells[col];
    let width = (1 + usize::from(cell.is_wide())).min(cells.len() - col);
    let [x, y, w, h] = grid.rect(row, col..col + width);
    if !view.extras.focused {
        let t = grid.thickness().min(w).max(1);
        for edge in [
            [x, y, w, t],
            [x, y + h - t, w, t],
            [x, y, t, h],
            [x + w - t, y, t, h],
        ] {
            front.push(grid.instance(edge, term.default_colors().2, None));
        }
        return;
    }
    let rect = match shape {
        CursorShape::Block => [x, y, w, h],
        CursorShape::Underline => {
            let t = ((2.0 * grid.scale).round() as u32).max(2).min(h);
            [x, y + h - t, w, t]
        }
        CursorShape::Bar => [x, y, (grid.scale.round() as u32).max(1).min(w), h],
    };
    front.push(grid.instance(rect, term.default_colors().2, None));
    if shape == CursorShape::Block
        && let Some(g) = glyph(term, Row::screen(term, cursor.row), row, col, cell, cluster)
    {
        front.push(grid.instance(rect, Ink::of(term, cell).bg, Some(g)));
    }
}

impl Grid {
    /// One translucent accent per selected row, above ink and below the cursor.
    fn highlight(self, term: &Term, view: Viewport, row: usize, front: &mut Vec<CellInstance>) {
        if let Some(mut cols) = term.selected_columns(view.first_line + row as u64) {
            cols.end = cols.end.min(term.cols());
            if !cols.is_empty() {
                let mut quad =
                    self.instance(self.rect(row, cols), crate::paint::theme().accent, None);
                quad.tint[3] = 0.4;
                front.push(quad);
            }
        }
    }

    fn preedit(
        self,
        term: &Term,
        row: usize,
        source: Row,
        text: &str,
        front: &mut Vec<CellInstance>,
    ) {
        let widths = term.widths();
        let mut col = term.cursor().col;
        if source.cells[col].is_spacer() {
            col = col.saturating_sub(1);
        }
        let mut chars = text.char_indices().peekable();
        while let Some((start, c)) = chars.next() {
            if c.is_control() {
                continue;
            }
            let width = widths.width(c).max(1);
            if col + width > source.cells.len() {
                break;
            }
            while chars
                .peek()
                .is_some_and(|&(_, mark)| !mark.is_control() && widths.width(mark) == 0)
            {
                chars.next();
            }
            let end = chars.peek().map_or(text.len(), |&(i, _)| i);
            let rect = self.rect(row, col..col + width);
            let ink = Ink::of(term, &source.cells[col]);
            for (column, cell) in source.cells.iter().enumerate().skip(col).take(width) {
                let bg = Ink::of(term, cell).bg;
                front.push(self.instance(self.rect(row, column..column + 1), bg, None));
            }
            if has_ink(c) {
                front.push(self.instance(
                    rect,
                    ink.fg,
                    Some(GlyphRef {
                        row,
                        col,
                        width,
                        face: Face::Regular,
                        preedit: Some((start, end)),
                    }),
                ));
            }
            self.draw_underline(rect, Underline::Single, ink.fg, front);
            col += width;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        self,
        term: &Term,
        row: usize,
        look: CellLook,
        view: Viewport,
        source: Row,
        cluster: &mut String,
        out: &mut CellLayers,
    ) {
        out.back.clear();
        out.text.clear();
        out.front.clear();
        if self.cell.width == 0 || self.cell.height == 0 {
            return;
        }
        prepare_row(term, source, row, self, cluster, out);
        self.highlight(term, view, row, &mut out.front);
        if view.cursor_row(term) == Some(row) {
            prepare_cursor(term, look, view, self, cluster, &mut out.front);
            self.preedit(term, row, source, view.extras.preedit, &mut out.front);
        }
        if row + 1 == term.rows() && view.top.is_some() && view.extras.new_output {
            // A downward chevron at the lower right points to incoming output.
            let [x, y, w, h] = self.rect(row, term.cols() - 1..term.cols());
            let t = self.thickness().min(w);
            for i in 0..3 {
                let inset = i * t;
                if 2 * inset >= w || (4 - i) * t > h {
                    continue;
                }
                out.front.push(self.instance(
                    [x + inset, y + h - (4 - i) * t, w - 2 * inset, t],
                    term.default_colors().2,
                    None,
                ));
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn prepare_cells(
    term: &Term,
    look: CellLook,
    cell: CellSize,
    margins: Margins,
    scale: f64,
    srgb: bool,
    out: &mut CellLayers,
) {
    out.back.clear();
    out.text.clear();
    out.front.clear();
    if cell.width == 0 || cell.height == 0 {
        return;
    }
    let grid = Grid {
        cell,
        margins,
        scale,
        srgb,
    };
    let mut cluster = String::new();
    let view = Viewport::new(term, Default::default());
    for row in 0..term.rows() {
        // Check every row of every layout used by the R2 corpus against its scissor.
        let mut single = CellLayers::default();
        let source = Row::screen(term, row);
        grid.prepare(term, row, look, view, source, &mut cluster, &mut single);
        let top = (grid.margins.top + row as u32 * cell.height) as f32;
        for instance in single.back.iter().chain(&single.text).chain(&single.front) {
            assert!(
                instance.rect[1] >= top
                    && instance.rect[1] + instance.rect[3] <= top + cell.height as f32
            );
        }
        prepare_row(term, source, row, grid, &mut cluster, out);
        grid.highlight(term, view, row, &mut out.front);
    }
    prepare_cursor(term, look, view, grid, &mut cluster, &mut out.front);
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_term::Config;

    const CELL: CellSize = CellSize {
        width: 6,
        height: 10,
    };
    const MARGINS: Margins = Margins {
        left: 3,
        top: 3,
        right: 3,
        bottom: 3,
    };

    fn screen(cols: usize, rows: usize, bytes: &str) -> Term {
        let mut term = Term::new(Config {
            cols,
            rows,
            ..Config::default()
        });
        term.advance(bytes.as_bytes());
        term
    }

    fn frame(term: &Term) -> CellLayers {
        let mut out = CellLayers::default();
        prepare_cells(
            term,
            CellLook::LINE_SHELL,
            CELL,
            MARGINS,
            1.0,
            false,
            &mut out,
        );
        out
    }

    fn tint(rgb: Rgb) -> [f32; 4] {
        let [r, g, b] = rgb.map(|v| f32::from(v) / 255.0);
        [r, g, b, 1.]
    }

    fn rects(quads: &[CellInstance]) -> Vec<[f32; 4]> {
        quads.iter().map(|q| q.rect).collect()
    }

    #[test]
    fn block_highlight_at_live_bottom_includes_both_halves_of_intersected_cells() {
        use xiu_term::select::{Point, SelKind};

        let mut t = screen(8, 4, "\x1b[?25lold\r\nfirst\r\nab界x\r\nabcx界\r\nlast");
        assert_eq!(t.line_of(0, 0), 1);
        t.select_start(Point { line: 1, col: 3 }, SelKind::Block);
        t.select_extend(Point { line: 4, col: 4 });
        let front = frame(&t).front;
        assert_eq!(
            rects(&front),
            [
                [21., 3., 12., 10.],
                [15., 13., 18., 10.],
                [21., 23., 18., 10.],
                [21., 33., 12., 10.],
            ]
        );
        assert!(front.iter().all(|q| q.glyph.is_none() && q.tint[3] == 0.4));
    }

    #[test]
    fn background_runs_merge_equal_colours_and_leave_default_cells_clear() {
        let mut term = screen(11, 1, "\x1b[?25l\x1b[41mABCDE\x1b[0m123\x1b[42mXY");
        let bg = frame(&term).back;
        assert_eq!(rects(&bg), [[3., 3., 30., 10.], [51., 3., 12., 10.]]);
        assert_eq!(bg[0].tint, tint(term.palette(1)));
        assert_eq!(bg[1].tint, tint(term.palette(2)));
        assert!(bg.iter().all(|q| q.glyph.is_none()));

        // The indexed and truecolour pens resolve to the same red, so the run stays whole.
        term.advance(b"\x1b[1;3H\x1b[48;2;205;49;49m!");
        assert_eq!(rects(&frame(&term).back), rects(&bg));
    }

    #[test]
    fn inverse_and_reverse_resolve_defaults_before_the_cell_swap() {
        let mut term = screen(5, 1, "\x1b[?25l\x1b[7mi\x1b[0ma\x1b[31mr");
        let (fg, bg, _) = term.default_colors();
        let normal = frame(&term);
        assert_eq!(rects(&normal.back), [[3., 3., 6., 10.]]);
        assert_eq!(normal.back[0].tint, tint(fg));
        assert_eq!(normal.text[0].tint, tint(bg));

        term.advance(b"\x1b[?5h");
        let reversed = frame(&term);
        // Every default-background cell, including the two trailing blanks, covers the scheme.
        assert_eq!(
            rects(&reversed.back),
            [[3., 3., 6., 10.], [9., 3., 24., 10.]]
        );
        assert_eq!(reversed.back[0].tint, tint(bg));
        assert_eq!(reversed.back[1].tint, tint(fg));
        assert_eq!(reversed.text[0].tint, tint(fg));
        assert_eq!(reversed.text[1].tint, tint(bg));
        assert_eq!(reversed.text[2].tint, tint(term.palette(1)));
    }

    #[test]
    fn cell_colours_resolve_the_palette_truecolour_faint_and_osc4() {
        let mut term = screen(
            12,
            1,
            "\x1b[?25l\x1b[1;31ma\x1b[22;91mb\x1b[38;5;203mc\x1b[38;2;10;9;40md\x1b[48;2;101;22;1;2me\x1b[8;4;9;53mf",
        );
        let value = frame(&term);
        // Bold keeps ANSI red. The next glyph explicitly requests bright red.
        assert_eq!(
            value.text.iter().map(|q| q.tint).collect::<Vec<_>>(),
            [
                tint([205, 49, 49]),
                tint([241, 76, 76]),
                tint([255, 95, 95]),
                tint([10, 9, 40]),
                tint([55, 15, 20]),
            ]
        );
        assert_eq!(rects(&value.back), [[27., 3., 12., 10.]]);
        assert_eq!(value.back[0].tint, tint([101, 22, 1]));
        assert!(
            value.front.is_empty(),
            "invisible ink includes all three decorations"
        );

        let generation = term.generation();
        term.advance(b"\x1b]4;203;#abcdef\x07");
        assert_ne!(term.generation(), generation);
        let mut srgb = CellLayers::default();
        prepare_cells(
            &term,
            CellLook::LINE_SHELL,
            CELL,
            MARGINS,
            1.,
            true,
            &mut srgb,
        );
        let [r, g, b] = Theme::colour([171, 205, 239], true);
        assert_eq!(srgb.text[2].tint, [r, g, b, 1.]);
    }

    #[test]
    fn sgr_selects_four_faces_and_blinking_text_is_steady() {
        let term = screen(5, 1, "\x1b[?25l\x1b[5ma\x1b[1ma\x1b[22;3ma\x1b[1ma");
        let look = CellLook {
            blink_on: false,
            ..CellLook::LINE_SHELL
        };
        let mut out = CellLayers::default();
        prepare_cells(&term, look, CELL, MARGINS, 1., false, &mut out);
        assert_eq!(
            out.text
                .iter()
                .map(|q| q.glyph.unwrap().face)
                .collect::<Vec<_>>(),
            [Face::Regular, Face::Bold, Face::Italic, Face::BoldItalic]
        );
    }

    #[test]
    fn underline_styles_are_row_local_runs_with_explicit_geometry() {
        // One 18px run across three differently coloured backgrounds. The gap/phase of
        // the wave, dots and dashes continues across the internal cell boundaries.
        let expected: &[&[(u32, u32, u32)]] = &[
            &[(0, 9, 18)],
            &[(0, 7, 18), (0, 9, 18)],
            &[
                (0, 8, 2),
                (2, 9, 2),
                (4, 8, 2),
                (6, 9, 2),
                (8, 8, 2),
                (10, 9, 2),
                (12, 8, 2),
                (14, 9, 2),
                (16, 8, 2),
            ],
            &[
                (0, 9, 1),
                (2, 9, 1),
                (4, 9, 1),
                (6, 9, 1),
                (8, 9, 1),
                (10, 9, 1),
                (12, 9, 1),
                (14, 9, 1),
                (16, 9, 1),
            ],
            &[(0, 9, 3), (5, 9, 3), (10, 9, 3), (15, 9, 3)],
        ];
        for (i, pattern) in expected.iter().enumerate() {
            let term = screen(
                6,
                2,
                &format!("\x1b[?25l\x1b[2;2H\x1b[4:{};41ma\x1b[42mb\x1b[43mc", i + 1),
            );
            let out = frame(&term);
            let geometry: Vec<_> = pattern
                .iter()
                .map(|&(x, y, w)| [(9 + x) as f32, (13 + y) as f32, w as f32, 1.])
                .collect();
            assert_eq!(rects(&out.front), geometry, "underline style {}", i + 1);
            assert!(
                out.front
                    .iter()
                    .all(|q| q.glyph.is_none() && q.tint == tint(term.default_colors().0))
            );
            // With less height than the normal pattern, it must stay inside the cell.
            let mut tiny = CellLayers::default();
            prepare_cells(
                &term,
                CellLook::LINE_SHELL,
                CellSize {
                    width: 6,
                    height: 1,
                },
                MARGINS,
                3.,
                false,
                &mut tiny,
            );
            assert!(
                tiny.front
                    .iter()
                    .all(|q| q.rect[1] == 4. && q.rect[3] == 1.)
            );
        }
    }

    #[test]
    fn underline_colour_resets_and_strike_and_overline_merge_independently() {
        let term = screen(
            8,
            1,
            "\x1b[?25l\x1b[4;9;53;31;58;2;2;3;4mab\x1b[59mcd\x1b[8me",
        );
        let out = frame(&term);
        assert_eq!(
            rects(&out.front),
            [
                [3., 12., 12., 1.],
                [15., 12., 12., 1.],
                [3., 8., 24., 1.],
                [3., 3., 24., 1.],
            ]
        );
        assert_eq!(out.front[0].tint, tint([2, 3, 4]));
        assert!(
            out.front[1..]
                .iter()
                .all(|q| q.tint == tint(term.palette(1)))
        );
    }

    #[test]
    fn cursor_shapes_cover_the_wide_cell_and_only_a_block_redraws_ink() {
        let mut term = screen(6, 2, "\x1b[48;2;42;31;20m界\x1b[1;1H");
        term.advance(b"\x1b]12;#445566\x07");
        for (csi, rect, count) in [
            ("\x1b[2 q", [3., 3., 12., 10.], 2),
            ("\x1b[4 q", [3., 10., 12., 3.], 1),
            ("\x1b[6 q", [3., 3., 2., 10.], 1),
        ] {
            term.advance(csi.as_bytes());
            let mut out = CellLayers::default();
            prepare_cells(
                &term,
                CellLook::LINE_SHELL,
                CELL,
                MARGINS,
                1.5,
                false,
                &mut out,
            );
            assert_eq!(out.front.len(), count);
            assert_eq!(out.front[0].rect, rect);
            assert_eq!(out.front[0].tint, tint([68, 85, 102]));
            assert!(out.front[0].glyph.is_none());
            if count == 2 {
                assert_eq!(out.front[1].glyph, out.text[0].glyph);
                assert_eq!(out.front[1].rect, rect);
                assert_eq!(out.front[1].tint, tint([42, 31, 20]));
            }
        }
        term.advance(b"\x1b[2 q\x1b[1;2H");
        assert_eq!(
            frame(&term).front[1].rect,
            [3., 3., 12., 10.],
            "cursor on spacer"
        );
        let mut out = CellLayers::default();
        prepare_cells(
            &term,
            CellLook {
                cursor_visible: false,
                ..CellLook::LINE_SHELL
            },
            CELL,
            MARGINS,
            1.,
            false,
            &mut out,
        );
        assert!(out.front.is_empty());
        term.advance(b"\x1b[?25l");
        assert!(frame(&term).front.is_empty());
    }

    #[test]
    fn wide_ink_is_drawn_once_in_two_cells_and_a_leading_pad_has_no_glyph() {
        let term = screen(4, 2, "\x1b[?25labc\x1b[4;41m界");
        assert_ne!(term.row_cells(0)[3].flags & flags::LEADING, 0);
        assert!(term.row_cells(1)[1].is_spacer());
        let out = frame(&term);
        assert_eq!(
            rects(&out.text),
            [
                [3., 3., 6., 10.],
                [9., 3., 6., 10.],
                [15., 3., 6., 10.],
                [3., 13., 12., 10.]
            ]
        );
        assert_eq!(out.text[3].glyph.unwrap().width, 2);
        assert_eq!(out.back.last().unwrap().rect, [3., 13., 12., 10.]);
        assert_eq!(rects(&out.front), [[3., 22., 12., 1.]]);
    }

    #[test]
    fn alternating_text_and_solids_form_three_ordered_layers() {
        let term = screen(5, 2, "\x1b[41;4ma\x1b[2;1Hb\x1b[H");
        let out = frame(&term);
        assert_eq!(out.back.len(), 2);
        assert_eq!(out.text.len(), 2);
        // Two decorations (including a row below the cursor), then the cursor and its ink.
        assert_eq!(
            rects(&out.front),
            [
                [3., 12., 6., 1.],
                [3., 22., 6., 1.],
                [3., 3., 6., 10.],
                [3., 3., 6., 10.]
            ]
        );
        assert_eq!(out.front[2].tint, tint(term.default_colors().2));
        assert_eq!(out.front[3].glyph, out.text[0].glyph);
        for layer in [&out.back, &out.text, &out.front] {
            let solids = layer.iter().take_while(|q| q.glyph.is_none()).count();
            assert!(layer[solids..].iter().all(|q| q.glyph.is_some()));
        }
    }

    #[test]
    fn glyph_references_reuse_one_utf8_buffer_for_scalars_and_clusters() {
        let term = screen(9, 1, "\x1b[?25lAe\u{301}界\u{301}  \u{200b}Z");
        let out = frame(&term);
        // The maximum 16-codepoint terminal cluster fits in this one allocation.
        let mut scratch = String::with_capacity(4 * xiu_term::tables::CLUSTER_MAX);
        let original = scratch.as_ptr();
        assert_eq!(out.text.len(), 4);
        for (q, expected) in out.text.iter().zip(["A", "e\u{301}", "界\u{301}", "Z"]) {
            let s = q.glyph.unwrap().text(&term, &mut scratch);
            assert_eq!(s, expected);
            assert_eq!(s.as_ptr(), original);
        }
    }
}
