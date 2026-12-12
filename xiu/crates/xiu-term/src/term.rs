//! The emulator: bytes in, a screen out (design §5). [`Term`] owns the parser, the OSC reader in front of it and the
//! state ([`Core`]); the window or the page feeds it a tab's output and reads its screen, its replies (for the pty)
//! and its events (for the chrome).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use crate::cell::{Cell, Color, Pen};
use crate::grid::Grid;
use crate::osc::OscReader;
use crate::scrollback::{BYTES_MAX, Budget, ROWS_MAX, Scrollback};
use crate::select::Selection;
use crate::tables::{Clusters, Extras, Links, RowExtras};
use crate::width::Widths;

/// The reply queue's cap (design §3.2): replies past it are dropped and counted.
pub const REPLIES_MAX: usize = 64 << 10;
/// The window's event queue's cap, in events and in bytes (review M8).
pub const EVENTS_MAX: usize = 256;
pub const EVENTS_BYTES_MAX: usize = 1 << 20;
/// REP's work budget (review M3): the cells it may write for each byte read. What a read leaves unspent is carried
/// to the next, at most one screen of it (the verify's question 3 (a)), so small reads earn no more than large ones.
pub const REP_CELLS_PER_BYTE: usize = 16;
/// The title stack's depth (CSI 22 and 23 t).
pub const TITLE_STACK_MAX: usize = 10;
/// A title's cap in bytes.
pub const TITLE_MAX: usize = 1024;
/// The unsupported sequences kept, by shape.
pub const SHAPES_MAX: usize = 256;
/// A DCS payload kept (DECRQSS, XTGETTCAP).
pub const DCS_MAX: usize = 4 << 10;
/// The smallest screen (design §7) and question 5's console limit.
pub const MIN_COLS: usize = 2;
pub const MIN_ROWS: usize = 1;
pub const MAX_COLS: usize = 1000;
pub const MAX_ROWS: usize = 500;

/// What runs the tab's pty, for the rules that differ (widths §5.3, resize §4.5 and §5.8).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TabKind {
    /// A Linux pty or a WSL tab through the pty host: the program's widths, reflow both ways.
    #[default]
    Program,
    /// Windows' inbox ConPTY: conhost's widths; on a resize the screen and the scrollback reflow together, anchored at
    /// the cursor's row, and rows never come back from the scrollback (design-4.5 and the C1 addendum's answer 3).
    ConptyInbox,
}

/// The cursor's shape (DECSCUSR).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

/// Colours from Xiu's theme (design §5.4): the 16-colour palette and the defaults. 16-255 are xterm's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub ansi: [[u8; 3]; 16],
    pub fg: [u8; 3],
    pub bg: [u8; 3],
    pub cursor: [u8; 3],
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            ansi: [
                [0, 0, 0],
                [205, 49, 49],
                [13, 188, 121],
                [229, 229, 16],
                [36, 114, 200],
                [188, 63, 188],
                [17, 168, 205],
                [229, 229, 229],
                [102, 102, 102],
                [241, 76, 76],
                [35, 209, 139],
                [245, 245, 67],
                [59, 142, 234],
                [214, 112, 214],
                [41, 184, 219],
                [255, 255, 255],
            ],
            fg: [196, 196, 196],
            bg: [0, 0, 0],
            cursor: [220, 220, 220],
        }
    }
}

/// xterm's 256-colour palette over a theme's 16.
pub fn palette(theme: &Theme) -> [[u8; 3]; 256] {
    let mut p = [[0u8; 3]; 256];
    p[..16].copy_from_slice(&theme.ansi);
    let level = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
    for i in 0..216 {
        p[16 + i] = [level(i / 36), level((i / 6) % 6), level(i % 6)];
    }
    for i in 0..24 {
        let v = (8 + i * 10) as u8;
        p[232 + i] = [v, v, v];
    }
    p
}

/// A tab's emulator, as the window or the page makes it.
#[derive(Clone, Debug)]
pub struct Config {
    pub cols: usize,
    pub rows: usize,
    pub kind: TabKind,
    /// The profile's CJK setting (D8): ambiguous characters, and plane 16, two columns. Not on inbox ConPTY tabs.
    pub ambiguous_wide: bool,
    /// Keep DEC mode 2027 permanently set for a producer that lays out grapheme clusters (Xiu's line shell).
    /// A pty starts with the mode reset and can change it with DECSET/DECRST.
    pub grapheme_always_on: bool,
    pub scrollback_rows: usize,
    pub scrollback_bytes: usize,
    /// The total over all tabs (question 5), shared.
    pub budget: Option<Arc<Budget>>,
    pub theme: Theme,
    /// The profile's cursor; programs set the shape (DECSCUSR), the blink stays the profile's (design §5.5) unless
    /// `programs_may_blink`.
    pub cursor_shape: CursorShape,
    pub cursor_blink: bool,
    pub programs_may_blink: bool,
    /// Xiu's version, for XTVERSION only (DA2 is a fixed constant).
    pub version: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            cols: 80,
            rows: 24,
            kind: TabKind::Program,
            ambiguous_wide: false,
            grapheme_always_on: false,
            scrollback_rows: ROWS_MAX,
            scrollback_bytes: BYTES_MAX,
            budget: None,
            theme: Theme::default(),
            cursor_shape: CursorShape::Block,
            cursor_blink: true,
            programs_may_blink: false,
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

/// DEC Special Graphics or ASCII in G0 and G1 (design §5.9).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Charset {
    #[default]
    Ascii,
    Graphics,
}

/// The cursor: its place, xterm's pending wrap, the pen and the character sets.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
    /// xterm's last-column state (`xenl`): the next printed character wraps first.
    pub pending: bool,
    pub pen: Pen,
    pub g: [Charset; 2],
    /// 0 when G0 is in GL (SI), 1 for G1 (SO).
    pub gl: usize,
}

/// What DECSC (and 1048) keep, one per screen: as xterm's, the pending wrap and origin mode too.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Saved {
    pub cursor: Cursor,
    pub origin: bool,
}

/// Mouse reporting (modes 9, 1000, 1002, 1003).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
pub enum MouseMode {
    #[default]
    Off,
    /// 9: presses only, no modifiers.
    X10,
    /// 1000: presses and releases.
    Press,
    /// 1002: and motion with a button held.
    Button,
    /// 1003: and all motion.
    Any,
}

/// The modes DECSET, DECRST, SM and RM change (design §5.11).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Modes {
    pub app_cursor: bool,
    pub reverse: bool,
    pub origin: bool,
    pub autowrap: bool,
    /// Mode 12 as the program set it; the blink shown is the profile's unless it lets programs choose.
    pub blink: bool,
    pub cursor_visible: bool,
    pub app_keypad: bool,
    pub backspace_bs: bool,
    /// One mouse mode, as xterm keeps it: setting 9, 1000, 1002 or 1003 replaces the others, and resetting any of
    /// them turns reporting off (review m1).
    pub mouse_mode: MouseMode,
    pub sgr_mouse: bool,
    /// DEC 1016 selects SGR text-area pixels independently of tracking.
    pub pixel_mouse: bool,
    pub focus: bool,
    pub alt_scroll: bool,
    pub bracketed_paste: bool,
    pub sync: bool,
    /// DEC mode 2027: print extended grapheme clusters as single cells.
    pub grapheme: bool,
    pub insert: bool,
    pub newline: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Modes {
            app_cursor: false,
            reverse: false,
            origin: false,
            autowrap: true,
            blink: false,
            cursor_visible: true,
            app_keypad: false,
            backspace_bs: false,
            mouse_mode: MouseMode::Off,
            sgr_mouse: false,
            pixel_mouse: false,
            focus: false,
            // on at start and after RIS (design §5.7)
            alt_scroll: true,
            bracketed_paste: false,
            sync: false,
            grapheme: false,
            insert: false,
            newline: false,
        }
    }
}

impl Modes {
    pub fn mouse(&self) -> MouseMode {
        self.mouse_mode
    }

    /// DECSET or DECRST of a mouse mode.
    pub(crate) fn set_mouse(&mut self, mode: MouseMode, on: bool) {
        self.mouse_mode = if on { mode } else { MouseMode::Off };
    }
}

/// What the window learns from the stream, in order (at most [`EVENTS_MAX`] waiting).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The title changed (cleaned, design §5.10).
    Title(String),
    Bell,
    /// Untrusted requests. Only the viewer policy can deliver these.
    Viewer(ViewerAction),
}

/// A request carries data only. No terminal escape opens a link by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewerAction {
    /// A viewer selected an OSC 8 hyperlink.
    Open(String),
    /// Only a desktop viewer may issue this after judging a local file URI.
    Reveal(String),
    /// OSC 52 write, after decoding and cleaning.
    Clipboard(String),
    /// OSC 7 report. This is never evidence of a usable cwd.
    Folder(String),
}

impl Event {
    /// What it holds, for the queue's cap.
    pub fn bytes(&self) -> usize {
        std::mem::size_of::<Event>()
            + match self {
                Event::Title(s)
                | Event::Viewer(
                    ViewerAction::Clipboard(s)
                    | ViewerAction::Folder(s)
                    | ViewerAction::Open(s)
                    | ViewerAction::Reveal(s),
                ) => s.len(),
                Event::Bell => 0,
            }
    }
}

/// What `term.cap` counts: everything a cap or a refusal stopped (design §15).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub osc_capped: u64,
    pub osc_cancelled: u64,
    pub dcs_capped: u64,
    pub marks_dropped: u64,
    pub clusters_full: u64,
    pub links_full: u64,
    pub extras_full: u64,
    pub replies_dropped: u64,
    pub events_dropped: u64,
    pub clipboard_reads_refused: u64,
    pub scrollback_evicted: u64,
    pub rep_clamped: u64,
    /// Screen-wide work cut short by the work budget REP shares (0.23.2: DECALN's fill, and the rows of SU, SD, IL
    /// and DL past the first): counted, never silent.
    pub work_clamped: u64,
    pub shapes_overflow: u64,
    /// Scans of both screens to collect a full cluster or link table (review M2).
    pub cluster_scans: u64,
    pub link_scans: u64,
    /// Clipboard writes and titles a newer one replaced while waiting (review M8).
    pub events_replaced: u64,
    /// Controls taken out of OSC 52 text (review m14).
    pub clipboard_controls_removed: u64,
}

/// When a full table may be scanned again (review M2). A scan of both screens frees what nothing holds; when it
/// freed an eighth of the table it has paid for itself and the next full table scans again at once. When it freed
/// less, the table is full of live entries and the next scan waits for [`ScanGate::BYTES`] of input: until then a
/// further entry is dropped and counted, so a stream of marks or links costs at most one scan per 8 KiB.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScanGate {
    credit: usize,
    paid: bool,
}

impl ScanGate {
    pub(crate) const BYTES: usize = 8 << 10;

    fn new() -> ScanGate {
        ScanGate {
            credit: 0,
            paid: true,
        }
    }

    /// Input read: credit towards the next scan.
    pub(crate) fn feed(&mut self, n: usize) {
        self.credit = (self.credit + n).min(Self::BYTES);
    }

    pub(crate) fn open(&self) -> bool {
        self.paid || self.credit >= Self::BYTES
    }

    pub(crate) fn scanned(&mut self, paid: bool) {
        self.credit = 0;
        self.paid = paid;
    }
}

/// An unsupported sequence by its shape only, never its bytes (design §5.2): the introducer (`[`, `]`, `P` or ESC's
/// own 0x1B), the private marker, the first intermediate, the final byte, the number of parameters, and for an OSC
/// its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Shape {
    pub intro: u8,
    pub private: u8,
    pub inter: u8,
    pub fin: u8,
    pub params: u8,
    pub num: u32,
}

/// A DCS being received.
#[derive(Debug)]
pub(crate) enum Dcs {
    /// DECRQSS (`$ q`)
    Rqss(Vec<u8>),
    /// XTGETTCAP (`+ q`)
    Getcap(Vec<u8>),
    Ignored,
}

/// The emulator's state; [`Term`] puts the parser in front of it.
pub struct Core {
    pub(crate) keyboard: crate::keyboard::Session,
    pub(crate) cfg: Config,
    pub(crate) widths: Widths,
    pub(crate) cols: usize,
    pub(crate) rows: usize,
    pub(crate) primary: Grid,
    pub(crate) alt: Grid,
    pub(crate) alt_on: bool,
    pub(crate) sb: Scrollback,
    pub(crate) cur: Cursor,
    /// The primary screen's cursor while the alternate screen is shown: kept at every switch, so a resize rewraps
    /// the primary screen around it under 47 and 1047 as under 1049 (review m3).
    pub(crate) primary_cur: Cursor,
    /// [primary, alternate]
    pub(crate) saved: [Saved; 2],
    pub(crate) top: usize,
    pub(crate) bottom: usize,
    pub(crate) modes: Modes,
    pub(crate) tabs: Vec<bool>,
    pub(crate) title: String,
    pub(crate) title_stack: Vec<String>,
    pub(crate) palette: Box<[[u8; 3]; 256]>,
    /// The theme's palette, kept so RIS copies it only when a program changed the palette (review M3's RIS).
    pub(crate) theme_palette: Box<[[u8; 3]; 256]>,
    pub(crate) fg: [u8; 3],
    pub(crate) bg: [u8; 3],
    pub(crate) cursor_color: [u8; 3],
    pub(crate) cursor_shape: Option<CursorShape>,
    pub(crate) cursor_blink_set: Option<bool>,
    /// The blink the program chose last, by DECSCUSR (None: the profile's) or by mode 12 (review m11).
    pub(crate) blink_last: Option<bool>,
    /// DECSCUSR's last value, for DECRQSS
    pub(crate) decscusr: u16,
    pub(crate) replies: Vec<u8>,
    pub(crate) events: VecDeque<Event>,
    /// The bytes the waiting events hold.
    pub(crate) events_bytes: usize,
    pub(crate) counts: Counts,
    pub(crate) shapes: BTreeMap<Shape, u64>,
    pub(crate) clusters: Clusters,
    pub(crate) extras: Extras,
    pub(crate) links: Links,
    pub(crate) row_extras: RowExtras,
    pub(crate) cluster_gate: ScanGate,
    pub(crate) link_gate: ScanGate,
    /// The cells REP may still write (review M3): earned by the bytes read, at most one screen carried from one
    /// `advance` to the next (question 3 (a)); a new tab starts with one screen. Since 0.23.2 the screen-wide
    /// sequences share it (the 0.23.1 verify's question 1 (a)): DECALN pays for its fill, and SU, SD, IL and DL for
    /// the rows they move. ED is never cut and spends none of it (`erase_display`).
    pub(crate) work_budget: usize,
    pub(crate) damage: u32,
    /// The generation at which every row of the screen last changed at once (a scroll, a switch of screens).
    pub(crate) screen_damage: u32,
    pub(crate) now: u64,
    pub(crate) last_char: Option<char>,
    /// Start column of the grapheme that the next scalar may extend on the cursor's row.
    pub(crate) grapheme_col: Option<usize>,
    pub(crate) grapheme_backup: Option<Box<crate::screen::GraphemeBackup>>,
    /// Segmentation context after the cell reached its storage cap. Empty in ordinary printing.
    pub(crate) grapheme_tail: String,
    /// REP's last grapheme (scalar or cluster-table key, and its width), independent of cursor movement.
    pub(crate) last_cluster: Option<(u32, usize)>,
    pub(crate) dcs: Option<Dcs>,
    pub(crate) selection: Option<Selection>,
    pub(crate) folder: Option<String>,
    pub(crate) prompt_mark: Option<char>,
    pub(crate) palette_dirty: bool,
    /// The cell's size in pixels, for XTWINOPS 14 and 16 (the window sets it).
    pub(crate) cell_px: (u32, u32),
    /// Ground-state ASCII span routing counters, for tests that pin the fast path.
    #[cfg(test)]
    pub(crate) ascii_span_calls: u64,
    #[cfg(test)]
    pub(crate) ascii_span_bytes: u64,
}

/// A tab's emulator.
pub struct Term {
    parser: vte::Parser,
    reader: OscReader,
    pub(crate) core: Core,
}

impl Core {
    fn new(mut cfg: Config) -> Core {
        cfg.cols = cfg.cols.clamp(MIN_COLS, MAX_COLS);
        cfg.rows = cfg.rows.clamp(MIN_ROWS, MAX_ROWS);
        let widths = match cfg.kind {
            TabKind::Program => Widths::Program {
                ambiguous_wide: cfg.ambiguous_wide,
            },
            TabKind::ConptyInbox => Widths::Conhost,
        };
        let (cols, rows) = (cfg.cols, cfg.rows);
        let sb = Scrollback::new(
            cfg.scrollback_rows,
            cfg.scrollback_bytes,
            cfg.budget.clone(),
        );
        let theme = cfg.theme.clone();
        Core {
            keyboard: Default::default(),
            widths,
            cols,
            rows,
            primary: Grid::new(cols, rows),
            alt: Grid::new(cols, rows),
            alt_on: false,
            sb,
            cur: Cursor::default(),
            primary_cur: Cursor::default(),
            saved: [Saved::default(); 2],
            top: 0,
            bottom: rows - 1,
            modes: Modes {
                grapheme: cfg.grapheme_always_on,
                ..Modes::default()
            },
            tabs: default_tabs(cols),
            title: String::new(),
            title_stack: Vec::new(),
            palette: Box::new(palette(&theme)),
            theme_palette: Box::new(palette(&theme)),
            fg: theme.fg,
            bg: theme.bg,
            cursor_color: theme.cursor,
            cursor_shape: None,
            cursor_blink_set: None,
            blink_last: None,
            decscusr: 0,
            replies: Vec::new(),
            events: VecDeque::new(),
            events_bytes: 0,
            counts: Counts::default(),
            shapes: BTreeMap::new(),
            clusters: Clusters::default(),
            extras: Extras::default(),
            links: Links::default(),
            row_extras: RowExtras::default(),
            cluster_gate: ScanGate::new(),
            link_gate: ScanGate::new(),
            work_budget: cols * rows,
            damage: 1,
            screen_damage: 1,
            now: 0,
            last_char: None,
            grapheme_col: None,
            grapheme_backup: None,
            grapheme_tail: String::new(),
            last_cluster: None,
            dcs: None,
            selection: None,
            folder: None,
            prompt_mark: None,
            palette_dirty: false,
            cell_px: (10, 20),
            #[cfg(test)]
            ascii_span_calls: 0,
            #[cfg(test)]
            ascii_span_bytes: 0,
            cfg,
        }
    }

    pub(crate) fn grid(&self) -> &Grid {
        if self.alt_on {
            &self.alt
        } else {
            &self.primary
        }
    }

    pub(crate) fn grid_mut(&mut self) -> &mut Grid {
        if self.alt_on {
            &mut self.alt
        } else {
            &mut self.primary
        }
    }

    pub(crate) fn blank(&self) -> Cell {
        Cell::erased(self.cur.pen.bg)
    }

    /// A reply for the pty: queued, or dropped and counted past [`REPLIES_MAX`].
    pub(crate) fn reply(&mut self, bytes: &[u8]) {
        if self.replies.len() + bytes.len() > REPLIES_MAX {
            self.counts.replies_dropped += 1;
        } else {
            self.replies.extend_from_slice(bytes);
        }
    }

    /// An event for the window (review M8): a clipboard write or a title replaces the one of its kind still
    /// waiting (the window takes at most one write a second, §8.3, and shows the last title), and the queue is capped
    /// in events and in bytes, past which events are dropped and counted.
    pub(crate) fn event(&mut self, e: Event) {
        let same = |w: &Event| {
            matches!(
                (w, &e),
                (
                    Event::Viewer(ViewerAction::Clipboard(_)),
                    Event::Viewer(ViewerAction::Clipboard(_))
                ) | (Event::Title(_), Event::Title(_))
            )
        };
        if let Some(i) = self.events.iter().position(same) {
            let old = self.events.remove(i).map_or(0, |w| w.bytes());
            self.events_bytes -= old;
            self.counts.events_replaced += 1;
        }
        if self.events.len() >= EVENTS_MAX || self.events_bytes + e.bytes() > EVENTS_BYTES_MAX {
            self.counts.events_dropped += 1;
        } else {
            self.events_bytes += e.bytes();
            self.events.push_back(e);
        }
    }

    pub(crate) fn unsupported(&mut self, shape: Shape) {
        if let Some(n) = self.shapes.get_mut(&shape) {
            *n += 1;
        } else if self.shapes.len() >= SHAPES_MAX {
            self.counts.shapes_overflow += 1;
        } else {
            self.shapes.insert(shape, 1);
        }
    }

    /// What `n` bytes of input pay for: credit towards a scan of a full table (review M2), and REP's cells,
    /// [`REP_CELLS_PER_BYTE`] a byte (review M3) on top of what the reads before left, at most one screen of it
    /// (question 3 (a)): a stream of `x CSI 65535 b` in reads of one sequence each earns what it does in one read.
    fn budget_input(&mut self, n: usize) {
        self.cluster_gate.feed(n);
        self.link_gate.feed(n);
        self.work_budget = self
            .work_budget
            .min(self.rows.saturating_mul(self.cols))
            .saturating_add(n.saturating_mul(REP_CELLS_PER_BYTE));
    }

    /// The end of a read: rows erased to another blank during it are written now, once each (review M3), so the
    /// window's copy, and everything outside the read, sees every row as it is.
    pub(crate) fn settle(&mut self) {
        self.primary.settle();
        self.alt.settle();
        self.discard_evicted_selection();
    }

    fn discard_evicted_selection(&mut self) {
        if self
            .selection
            .is_some_and(|s| !s.alt && s.ordered().0.line < self.sb.first_abs())
        {
            self.selection = None;
        }
    }

    /// The absolute line of a primary screen row (the scrollback's numbering, design §8.2).
    pub(crate) fn abs_row(&self, row: usize) -> u64 {
        self.sb.first_abs() + self.sb.len() as u64 + row as u64
    }
}

pub(crate) fn default_tabs(cols: usize) -> Vec<bool> {
    (0..cols).map(|c| c % 8 == 0 && c > 0).collect()
}

/// [`default_tabs`] in place, keeping the vector's room (RIS, many a second: review M3).
pub(crate) fn reset_tabs(tabs: &mut Vec<bool>, cols: usize) {
    tabs.clear();
    tabs.extend((0..cols).map(|c| c % 8 == 0 && c > 0));
}

impl Term {
    pub fn new(cfg: Config) -> Term {
        Term {
            parser: vte::Parser::new(),
            reader: OscReader::new(),
            core: Core::new(cfg),
        }
    }

    /// Feeds a tab's output.
    pub fn advance(&mut self, bytes: &[u8]) {
        let c = &mut self.core;
        c.damage = c.damage.wrapping_add(1).max(1);
        c.budget_input(bytes.len());
        let gone = c.sb.apply_budget(&mut c.row_extras);
        c.counts.scrollback_evicted += gone as u64;
        self.reader.advance(&mut self.parser, &mut self.core, bytes);
        self.core.settle();
    }

    /// The bench's comparison only (design §17, the OSC reader's cost): the bytes straight into `vte`, no reader in
    /// front. Never a tab's: OSC strings are then dropped.
    #[doc(hidden)]
    pub fn advance_vte_only(&mut self, bytes: &[u8]) {
        self.core.damage = self.core.damage.wrapping_add(1).max(1);
        self.core.budget_input(bytes.len());
        self.parser.advance(&mut self.core, bytes);
        self.core.settle();
    }

    /// Feeds output that arrived at `now` (the owner's clock; rows keep it, design §8.4).
    pub fn advance_at(&mut self, now: u64, bytes: &[u8]) {
        self.core.now = now;
        self.advance(bytes);
    }

    /// Lets scrollback rows go if the shared total asked this tab to; the window calls it for every tab now and then.
    pub fn apply_budget(&mut self) {
        let c = &mut self.core;
        let gone = c.sb.apply_budget(&mut c.row_extras);
        c.counts.scrollback_evicted += gone as u64;
        c.discard_evicted_selection();
    }

    pub fn cols(&self) -> usize {
        self.core.cols
    }

    pub fn rows(&self) -> usize {
        self.core.rows
    }

    pub fn cursor(&self) -> &Cursor {
        &self.core.cur
    }

    pub fn modes(&self) -> &Modes {
        &self.core.modes
    }

    pub fn alt_screen(&self) -> bool {
        self.core.alt_on
    }

    /// A row of the visible screen (cut to the width when a never-rewrap row keeps a clipped tail).
    pub fn row(&self, i: usize) -> &crate::grid::Row {
        self.core.grid().row(i)
    }

    pub fn row_cells(&self, i: usize) -> &[Cell] {
        &self.core.grid().row(i).cells[..self.core.cols]
    }

    pub fn scrollback(&self) -> &Scrollback {
        &self.core.sb
    }

    pub fn title(&self) -> &str {
        &self.core.title
    }

    /// Raw OSC 7 metadata for display only. Apply viewer policy before use.
    pub fn folder(&self) -> Option<&str> {
        self.core.folder.as_deref()
    }

    pub fn prompt_mark(&self) -> Option<char> {
        self.core.prompt_mark
    }

    /// The generation of the last change: a row whose `damage` is newer than what the window drew needs drawing.
    pub fn generation(&self) -> u32 {
        self.core.damage
    }

    /// The generation at which the whole screen last changed at once (a scroll moves every row): a row needs drawing
    /// when this or its own `damage` is newer than what the window drew.
    pub fn screen_damage(&self) -> u32 {
        self.core.screen_damage
    }

    /// The bytes to write to the pty, in order.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.core.replies)
    }

    /// Called for an explicit viewer gesture on the visible grid. Queue the
    /// address on the same bounded channel as clipboard and cwd requests.
    pub fn request_open_link(&mut self, row: usize, col: usize) {
        if row >= self.rows() || col >= self.cols() {
            return;
        }
        let id = self.cell_extra(&self.row_cells(row)[col]).link;
        if let Some(link) = self.core.links.get(id) {
            self.core
                .event(Event::Viewer(ViewerAction::Open(link.uri.to_string())));
        }
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        self.core.events_bytes = 0;
        self.core.events.drain(..).collect()
    }

    pub fn counts(&self) -> &Counts {
        &self.core.counts
    }

    /// The unsupported sequences seen, by shape, with their counts (`term.unsupported`).
    pub fn unsupported(&self) -> impl Iterator<Item = (&Shape, &u64)> {
        self.core.shapes.iter()
    }

    /// Whether a colour changed since the last call (OSC 4, 104, 10 to 12, 110 to 112, DECSCNM, RIS): the renderer
    /// takes it and redraws with the new colours (review m2).
    pub fn take_palette_dirty(&mut self) -> bool {
        std::mem::take(&mut self.core.palette_dirty)
    }

    /// The resolved colour of an index (OSC 4 may have changed it).
    pub fn palette(&self, i: u8) -> [u8; 3] {
        self.core.palette[i as usize]
    }

    pub fn default_colors(&self) -> ([u8; 3], [u8; 3], [u8; 3]) {
        (self.core.fg, self.core.bg, self.core.cursor_color)
    }

    /// The cursor's shape and whether it blinks, as the profile and the program say (design §5.5).
    pub fn cursor_style(&self) -> (CursorShape, bool) {
        let c = &self.core;
        let shape = c.cursor_shape.unwrap_or(c.cfg.cursor_shape);
        let blink = if c.cfg.programs_may_blink {
            // the later of DECSCUSR and mode 12 decides (review m11)
            c.blink_last.unwrap_or(c.cfg.cursor_blink)
        } else {
            c.cfg.cursor_blink
        };
        (shape, blink)
    }

    /// The text of one cell (a cluster in full).
    pub fn cell_text(&self, cell: &Cell, out: &mut String) {
        crate::select::push_cell(&self.core.clusters, cell, out);
    }

    /// The underline colour and link of a cell from this terminal.
    pub fn cell_extra(&self, cell: &Cell) -> crate::tables::Extra {
        self.core.extras.get(cell.extra)
    }

    /// The pixels of one cell, for XTWINOPS 14 and 16.
    pub fn set_cell_pixels(&mut self, w: u32, h: u32) {
        self.core.cell_px = (w.max(1), h.max(1));
    }

    /// Sets a row's extras (objects' design §15, 1.3), letting the old ones go; answers the index.
    pub fn set_row_extra(&mut self, row: usize, e: crate::tables::RowExtra) -> u32 {
        self.core.end_grapheme();
        let idx = self.core.row_extras.add(e);
        let c = &mut self.core;
        let old = std::mem::replace(&mut c.grid_mut().row_mut(row).extras, idx);
        c.row_extras.release(old);
        idx
    }

    pub fn row_extra(&self, idx: u32) -> Option<&crate::tables::RowExtra> {
        self.core.row_extras.get(idx)
    }

    pub fn row_extras(&self) -> &RowExtras {
        &self.core.row_extras
    }

    /// Marks a screen row "never rewrap" (objects' design §15, 1.4).
    pub fn set_never_rewrap(&mut self, row: usize, on: bool) {
        self.core.end_grapheme();
        let g = self.core.damage;
        let r = self.core.grid_mut().row_mut(row);
        r.set_flag(crate::grid::NEVER_REWRAP, on);
        r.damage = g;
    }

    /// The input modes the encoders need (design §6).
    pub fn input_modes(&self) -> crate::input::InputModes {
        let m = &self.core.modes;
        crate::input::InputModes {
            app_cursor: m.app_cursor,
            app_keypad: m.app_keypad,
            backspace_bs: m.backspace_bs,
            newline: m.newline,
            bracketed_paste: m.bracketed_paste,
            mouse: m.mouse(),
            sgr_mouse: m.sgr_mouse,
            pixel_mouse: m.pixel_mouse,
            focus: m.focus,
            alt_scroll: m.alt_scroll,
            alt_screen: self.core.alt_on,
        }
    }

    pub fn widths(&self) -> Widths {
        self.core.widths
    }

    pub fn color_of(&self, c: Color, fg: bool) -> [u8; 3] {
        match c.kind() {
            crate::cell::ColorKind::Default => {
                if fg {
                    self.core.fg
                } else {
                    self.core.bg
                }
            }
            crate::cell::ColorKind::Indexed(i) => self.core.palette[i as usize],
            crate::cell::ColorKind::Rgb(rgb) => rgb,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_extra_reads_the_cells_underline_colour_and_link() {
        let mut term = Term::new(Config::default());
        term.advance(b"\x1b]8;;https://example.org\x07\x1b[58;2;4;5;6mX\x1b]8;;\x07\x1b[59mY");
        let row = term.row_cells(0);
        let extra = term.cell_extra(&row[0]);
        assert_eq!(extra.ul, Color::rgb(4, 5, 6));
        assert_ne!(extra.link, 0);
        assert_eq!(
            term.cell_extra(&row[1]),
            crate::tables::Extra {
                ul: Color::DEFAULT,
                link: 0
            }
        );
    }
}
