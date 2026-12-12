//! `vte`'s callbacks and the OSC reader's, decoded by Xiu's own code (design §5.1): C0 controls, ESC, CSI (with the
//! modes of §5.11 and the replies of §5.12), DCS (DECRQSS, XTGETTCAP) and OSC (§5.10, and OSC 20462 claimed for
//! objects: objects' design §15, 1.1).
//!
//! **Every reply is built from parsed numbers and enumerations,** never from bytes copied out of the stream.

use vte::{Params, Perform};

use crate::ViewerAction;
use crate::cell::{Color, flags};
use crate::osc::OscSink;
use crate::tables::Link;
use crate::term::{
    Charset, Core, CursorShape, DCS_MAX, Dcs, Event, MouseMode, Shape, TITLE_MAX, TITLE_STACK_MAX,
};

/// DA1: a VT220-class terminal with ANSI colour; no sixel claimed.
pub const DA1: &[u8] = b"\x1b[?62;22c";
/// DA2: a fixed protocol constant, never Xiu's build version (design §5.12).
pub const DA2: &[u8] = b"\x1b[>1;277;0c";

/// The first value of each parameter (at most 32, as `vte` keeps).
struct Args {
    v: [u16; 32],
    n: usize,
}

impl Args {
    fn new(params: &Params) -> Args {
        let mut v = [0u16; 32];
        let mut n = 0;
        for p in params.iter() {
            if n < 32 {
                v[n] = p.first().copied().unwrap_or(0);
                n += 1;
            }
        }
        Args { v, n }
    }

    /// The `i`th parameter, `def` when missing or 0 (counts and positions).
    fn get(&self, i: usize, def: u16) -> u16 {
        if i < self.n && self.v[i] != 0 {
            self.v[i]
        } else {
            def
        }
    }

    /// The `i`th parameter as written, 0 when missing (selectors).
    fn raw(&self, i: usize) -> u16 {
        if i < self.n { self.v[i] } else { 0 }
    }

    fn iter(&self) -> impl Iterator<Item = u16> + '_ {
        self.v[..self.n].iter().copied()
    }
}

/// A count, clamped to what the screen can show (design §5.2).
fn count(a: &Args, i: usize, max: usize) -> usize {
    (a.get(i, 1) as usize).min(max.max(1))
}

impl Perform for Core {
    #[inline]
    fn print(&mut self, c: char) {
        self.print_char(c);
    }

    #[inline]
    fn execute(&mut self, byte: u8) {
        self.end_grapheme();
        match byte {
            0x07 => self.event(Event::Bell),
            0x08 => {
                if self.cur.col > 0 {
                    self.cur.col -= 1;
                }
                self.cur.pending = false;
            }
            0x09 => self.tab_forward(1),
            0x0A..=0x0C => {
                self.linefeed();
                if self.modes.newline {
                    self.cur.col = 0;
                }
            }
            0x0D => {
                self.cur.col = 0;
                self.cur.pending = false;
            }
            0x0E => self.cur.gl = 1,
            0x0F => self.cur.gl = 0,
            // ENQ: no answerback; CAN and SUB (also the OSC reader's), NUL, and 8-bit C1 bytes: nothing (UTF-8 only)
            _ => {}
        }
    }

    fn hook(&mut self, params: &Params, inter: &[u8], ignore: bool, action: char) {
        self.end_grapheme();
        self.dcs = Some(match (inter, action, ignore) {
            ([b'$'], 'q', false) => Dcs::Rqss(Vec::new()),
            ([b'+'], 'q', false) => Dcs::Getcap(Vec::new()),
            _ => {
                self.unsupported(shape(b'P', inter, action, params.len()));
                Dcs::Ignored
            }
        });
    }

    fn put(&mut self, byte: u8) {
        let over = match &mut self.dcs {
            Some(Dcs::Rqss(b)) | Some(Dcs::Getcap(b)) => {
                if b.len() < DCS_MAX {
                    b.push(byte);
                    false
                } else {
                    true
                }
            }
            _ => false,
        };
        if over {
            self.counts.dcs_capped += 1;
            self.dcs = Some(Dcs::Ignored);
        }
    }

    fn unhook(&mut self) {
        match self.dcs.take() {
            Some(Dcs::Rqss(b)) => self.decrqss(&b),
            Some(Dcs::Getcap(b)) => self.xtgettcap(&b),
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, _params: &[&[u8]], _bel: bool) {
        // never reached: the OSC reader takes every OSC string out of the stream (design §5.1)
    }

    fn csi_dispatch(&mut self, params: &Params, inter: &[u8], ignore: bool, action: char) {
        self.end_grapheme();
        if ignore {
            self.unsupported(shape(b'[', inter, action, params.len()));
            return;
        }
        let a = Args::new(params);
        let (rows, cols) = (self.rows, self.cols);
        match (inter, action) {
            ([], '@') => {
                let (r, c) = (self.cur.row, self.cur.col);
                self.insert_blanks(r, c, count(&a, 0, cols));
                self.cur.pending = false;
            }
            ([], 'A') => self.up(count(&a, 0, rows)),
            ([], 'B') | ([], 'e') => self.down(count(&a, 0, rows)),
            ([], 'C') | ([], 'a') => {
                let c = self.cur.col + count(&a, 0, cols);
                self.goto(self.cur.row, c);
            }
            ([], 'D') => {
                let c = self.cur.col.saturating_sub(count(&a, 0, cols));
                self.goto(self.cur.row, c);
            }
            ([], 'E') => {
                self.down(count(&a, 0, rows));
                self.cur.col = 0;
            }
            ([], 'F') => {
                self.up(count(&a, 0, rows));
                self.cur.col = 0;
            }
            ([], 'G') | ([], '`') => self.goto(self.cur.row, a.get(0, 1) as usize - 1),
            ([], 'H') | ([], 'f') => self.goto_origin(a.get(0, 1) as usize, a.get(1, 1) as usize),
            ([], 'I') => self.tab_forward(count(&a, 0, cols)),
            ([], 'Z') => self.tab_back(count(&a, 0, cols)),
            ([], 'J') | ([b'?'], 'J') => self.erase_display(a.raw(0)),
            ([], 'K') | ([b'?'], 'K') => self.erase_line(a.raw(0)),
            ([], 'L') => self.insert_lines(count(&a, 0, rows)),
            ([], 'M') => self.delete_lines(count(&a, 0, rows)),
            ([], 'P') => self.delete_chars(count(&a, 0, cols)),
            ([], 'X') => {
                let (r, c) = (self.cur.row, self.cur.col);
                let n = count(&a, 0, cols);
                self.erase_cells(r, c, c + n);
                self.cur.pending = false;
            }
            ([], 'S') => self.scroll_up_by(count(&a, 0, rows), true),
            ([], 'T') if a.n <= 1 => self.scroll_down_by(count(&a, 0, rows), true),
            ([], 'b') => self.repeat(a.get(0, 1) as usize),
            ([], 'c') if a.raw(0) == 0 => self.reply(DA1),
            ([b'>'], 'c') if a.raw(0) == 0 => self.reply(DA2),
            ([], 'd') => {
                if self.modes.origin {
                    let r = (self.top + a.get(0, 1) as usize - 1).min(self.bottom);
                    self.goto(r, self.cur.col);
                } else {
                    self.goto(a.get(0, 1) as usize - 1, self.cur.col);
                }
            }
            ([], 'g') => match a.raw(0) {
                0 => {
                    let c = self.cur.col;
                    self.tabs[c] = false;
                }
                3 => self.tabs.iter_mut().for_each(|t| *t = false),
                _ => {}
            },
            ([], 'h') | ([], 'l') => {
                for m in a.iter() {
                    self.set_ansi_mode(m, action == 'h');
                }
            }
            ([b'?'], 'h') | ([b'?'], 'l') => {
                for m in a.iter() {
                    self.set_dec_mode(m, action == 'h');
                }
            }
            ([], 'm') => self.sgr(params),
            // modifyOtherKeys: accepted and ignored for now (design §5.15)
            ([b'>'], 'm') => {}
            ([], 'n') => match a.raw(0) {
                5 => self.reply(b"\x1b[0n"),
                6 => {
                    let (r, c) = self.report_pos();
                    self.reply(format!("\x1b[{r};{c}R").as_bytes());
                }
                _ => {}
            },
            ([b'?'], 'n') if a.raw(0) == 6 => {
                let (r, c) = self.report_pos();
                self.reply(format!("\x1b[?{r};{c};1R").as_bytes());
            }
            ([], 'r') => {
                let top = a.get(0, 1) as usize;
                let bottom = (a.get(1, rows as u16) as usize).min(rows);
                if top < bottom {
                    self.top = top - 1;
                    self.bottom = bottom - 1;
                    self.goto_origin(1, 1);
                }
            }
            ([], 's') if a.n == 0 || (a.n == 1 && a.raw(0) == 0) => self.save_cursor(),
            ([], 'u') => self.restore_cursor(),
            // kitty's keyboard query: no answer (programs take DA1's answer, asked next, as "unsupported"); its
            // push and pop are ignored
            ([b'?'], 'u') | ([b'>'], 'u') | ([b'<'], 'u') | ([b'='], 'u') => {}
            ([], 't') => self.window_op(&a),
            ([b' '], 'q') => {
                let n = a.raw(0);
                if n <= 6 {
                    self.cursor_shape = match n {
                        0 => None,
                        1 | 2 => Some(CursorShape::Block),
                        3 | 4 => Some(CursorShape::Underline),
                        _ => Some(CursorShape::Bar),
                    };
                    self.cursor_blink_set = if n == 0 { None } else { Some(n % 2 == 1) };
                    self.blink_last = self.cursor_blink_set;
                    self.decscusr = n;
                }
            }
            ([b'>'], 'q') if a.raw(0) == 0 => {
                let v = sanitize_version(&self.cfg.version);
                self.reply(format!("\x1bP>|liminal-xiu({v})\x1b\\").as_bytes());
            }
            ([b'!'], 'p') => self.soft_reset(),
            ([b'$'], 'p') => {
                let m = a.raw(0);
                let v = self.ansi_mode_report(m);
                self.reply(format!("\x1b[{m};{v}$y").as_bytes());
            }
            ([b'?', b'$'], 'p') => {
                let m = a.raw(0);
                let v = self.dec_mode_report(m);
                self.reply(format!("\x1b[?{m};{v}$y").as_bytes());
            }
            ([b'?'], 'W') if a.raw(0) == 5 => self.tabs = crate::term::default_tabs(cols),
            _ => self.unsupported(shape(b'[', inter, action, params.len())),
        }
    }

    fn esc_dispatch(&mut self, inter: &[u8], ignore: bool, byte: u8) {
        self.end_grapheme();
        if ignore {
            self.unsupported(shape(0x1B, inter, byte as char, 0));
            return;
        }
        match (inter, byte) {
            ([], b'7') => self.save_cursor(),
            ([], b'8') => self.restore_cursor(),
            ([], b'D') => self.linefeed(),
            ([], b'E') => {
                self.linefeed();
                self.cur.col = 0;
            }
            ([], b'H') => {
                let c = self.cur.col;
                self.tabs[c] = true;
            }
            ([], b'M') => self.reverse_index(),
            ([], b'c') => self.full_reset(),
            ([], b'=') => self.modes.app_keypad = true,
            ([], b'>') => self.modes.app_keypad = false,
            // ST ending a string the OSC reader or vte already handled
            ([], b'\\') => {}
            ([b'('], b'0') => self.cur.g[0] = Charset::Graphics,
            ([b'('], b'B') => self.cur.g[0] = Charset::Ascii,
            ([b')'], b'0') => self.cur.g[1] = Charset::Graphics,
            ([b')'], b'B') => self.cur.g[1] = Charset::Ascii,
            // UTF-8 stays: ESC % G accepted, ESC % @ refused (counted)
            ([b'%'], b'G') => {}
            ([b'#'], b'8') => self.alignment(),
            _ => self.unsupported(shape(0x1B, inter, byte as char, 0)),
        }
    }
}

/// An unsupported sequence's shape: its private marker apart from its first intermediate.
fn shape(intro: u8, inter: &[u8], fin: char, params: usize) -> Shape {
    let (private, rest) = match inter.first() {
        Some(&p @ 0x3C..=0x3F) => (p, &inter[1..]),
        _ => (0, inter),
    };
    Shape {
        intro,
        private,
        inter: rest.first().copied().unwrap_or(0),
        fin: if fin.is_ascii() { fin as u8 } else { b'?' },
        params: params.min(255) as u8,
        num: 0,
    }
}

/// The version as XTVERSION may carry it: printable ASCII only.
fn sanitize_version(v: &str) -> String {
    v.chars()
        .filter(|c| c.is_ascii_graphic())
        .take(32)
        .collect()
}

impl Core {
    /// The cursor for CPR, 1-based, relative to the region under origin mode.
    pub(crate) fn report_pos(&self) -> (usize, usize) {
        let row = if self.modes.origin {
            self.cur.row.saturating_sub(self.top)
        } else {
            self.cur.row
        };
        (row + 1, self.cur.col + 1)
    }

    fn set_ansi_mode(&mut self, m: u16, on: bool) {
        match m {
            4 => self.modes.insert = on,
            20 => self.modes.newline = on,
            _ => self.unsupported(Shape {
                intro: b'[',
                private: 0,
                inter: 0,
                fin: b'h',
                params: 1,
                num: m as u32,
            }),
        }
    }

    fn set_dec_mode(&mut self, m: u16, on: bool) {
        let md = &mut self.modes;
        match m {
            1 => md.app_cursor = on,
            // DECCOLM ignored (xterm without allowColumns); DECSCLM ignored silently; DECARM: keys always repeat
            3 | 4 | 8 => {}
            5 => {
                md.reverse = on;
                self.palette_dirty = true;
                // every row drawn again, no cell changed: a selection stays (review M5)
                self.screen_damage = self.damage;
            }
            6 => {
                md.origin = on;
                self.goto_origin(1, 1);
            }
            7 => {
                md.autowrap = on;
                if !on {
                    self.cur.pending = false;
                }
            }
            9 => md.set_mouse(MouseMode::X10, on),
            12 => {
                md.blink = on;
                self.blink_last = Some(on);
            }
            25 => md.cursor_visible = on,
            47 => self.set_alt(on, false),
            66 => md.app_keypad = on,
            67 => md.backspace_bs = on,
            1000 => md.set_mouse(MouseMode::Press, on),
            1002 => md.set_mouse(MouseMode::Button, on),
            1003 => md.set_mouse(MouseMode::Any, on),
            1004 => md.focus = on,
            1006 => md.sgr_mouse = on,
            1007 => md.alt_scroll = on,
            1016 => md.pixel_mouse = on,
            1047 => {
                if on {
                    self.set_alt(true, false);
                } else {
                    self.set_alt(false, true);
                }
            }
            1048 => {
                if on {
                    self.save_cursor();
                } else {
                    self.restore_cursor();
                }
            }
            1049 => {
                if on {
                    self.save_cursor();
                    self.set_alt(true, true);
                } else {
                    self.set_alt(false, true);
                    self.restore_cursor();
                }
            }
            2004 => md.bracketed_paste = on,
            2026 => md.sync = on,
            2027 => {
                if !self.cfg.grapheme_always_on && md.grapheme != on {
                    md.grapheme = on;
                    self.last_cluster = None;
                }
            }
            // the Alt key: never the eighth bit, always ESC first; win32-input-mode (0.23.7), DECLRMM and the other
            // mouse encodings not offered: recognised, nothing to do
            1034 | 1036 | 1039 | 9001 | 69 | 1005 | 1015 => {}
            _ => self.unsupported(Shape {
                intro: b'[',
                private: b'?',
                inter: 0,
                fin: b'h',
                params: 1,
                num: m as u32,
            }),
        }
    }

    /// DECRQM for ANSI modes: 1 set, 2 reset, 0 not recognised.
    fn ansi_mode_report(&self, m: u16) -> u8 {
        let on = match m {
            4 => self.modes.insert,
            20 => self.modes.newline,
            _ => return 0,
        };
        if on { 1 } else { 2 }
    }

    /// DECRQM for DEC modes (design §5.11): 1 set, 2 reset, 3 permanently set, 4 permanently reset, 0 not recognised.
    pub(crate) fn dec_mode_report(&self, m: u16) -> u8 {
        let md = &self.modes;
        let on = match m {
            1 => md.app_cursor,
            5 => md.reverse,
            6 => md.origin,
            7 => md.autowrap,
            9 => md.mouse_mode == MouseMode::X10,
            12 => md.blink,
            25 => md.cursor_visible,
            47 | 1047 => self.alt_on,
            1049 => self.alt_on,
            1048 => false,
            66 => md.app_keypad,
            67 => md.backspace_bs,
            1000 => md.mouse_mode == MouseMode::Press,
            1002 => md.mouse_mode == MouseMode::Button,
            1003 => md.mouse_mode == MouseMode::Any,
            1004 => md.focus,
            1006 => md.sgr_mouse,
            1007 => md.alt_scroll,
            1016 => md.pixel_mouse,
            2004 => md.bracketed_paste,
            2026 => md.sync,
            2027 if self.cfg.grapheme_always_on => return 3,
            2027 => md.grapheme,
            3 | 4 | 69 | 1005 | 1015 | 1034 | 9001 => return 4,
            8 | 1036 | 1039 => return 3,
            _ => return 0,
        };
        if on { 1 } else { 2 }
    }

    /// XTWINOPS: 14, 16 and 18 answered; 22 and 23 push and pop the title; nothing else (no title report, no moves).
    fn window_op(&mut self, a: &Args) {
        match a.raw(0) {
            14 => {
                let (w, h) = self.cell_px;
                let (pw, ph) = (w as usize * self.cols, h as usize * self.rows);
                self.reply(format!("\x1b[4;{ph};{pw}t").as_bytes());
            }
            16 => {
                let (w, h) = self.cell_px;
                self.reply(format!("\x1b[6;{h};{w}t").as_bytes());
            }
            18 => {
                let (r, c) = (self.rows, self.cols);
                self.reply(format!("\x1b[8;{r};{c}t").as_bytes());
            }
            22 if matches!(a.raw(1), 0 | 2) => {
                if self.title_stack.len() >= TITLE_STACK_MAX {
                    self.title_stack.remove(0);
                }
                self.title_stack.push(self.title.clone());
            }
            23 if matches!(a.raw(1), 0 | 2) => {
                if let Some(t) = self.title_stack.pop() {
                    self.set_title(t);
                }
            }
            // 20 and 21 (title reports) never: a program could make the terminal type text it chose (§5.14); window
            // moves, resizes and ConPTY's own `CSI 8;rows;cols t` ignored
            _ => {}
        }
    }

    // ---- SGR (design §5.4) ----

    fn sgr(&mut self, params: &Params) {
        let ps: Vec<&[u16]> = params.iter().collect();
        if ps.is_empty() {
            self.reset_pen();
            return;
        }
        let mut i = 0;
        let mut ul = self.cur.pen.ul;
        while i < ps.len() {
            let p = ps[i];
            let code = p[0];
            let pen = &mut self.cur.pen;
            match code {
                0 => {
                    let link = pen.link;
                    *pen = Default::default();
                    pen.link = link;
                    ul = Color::DEFAULT;
                }
                1 => pen.flags |= flags::BOLD,
                2 => pen.flags |= flags::FAINT,
                3 => pen.flags |= flags::ITALIC,
                4 => {
                    let style = if p.len() > 1 { p[1].min(5) } else { 1 };
                    pen.flags = (pen.flags & !flags::UL_MASK) | (style << flags::UL_SHIFT);
                }
                5 | 6 => pen.flags |= flags::BLINK,
                7 => pen.flags |= flags::INVERSE,
                8 => pen.flags |= flags::INVISIBLE,
                9 => pen.flags |= flags::STRIKE,
                21 => pen.flags = (pen.flags & !flags::UL_MASK) | (2 << flags::UL_SHIFT),
                22 => pen.flags &= !(flags::BOLD | flags::FAINT),
                23 => pen.flags &= !flags::ITALIC,
                24 => pen.flags &= !flags::UL_MASK,
                25 => pen.flags &= !flags::BLINK,
                27 => pen.flags &= !flags::INVERSE,
                28 => pen.flags &= !flags::INVISIBLE,
                29 => pen.flags &= !flags::STRIKE,
                30..=37 => pen.fg = Color::indexed((code - 30) as u8),
                39 => pen.fg = Color::DEFAULT,
                40..=47 => pen.bg = Color::indexed((code - 40) as u8),
                49 => pen.bg = Color::DEFAULT,
                53 => pen.flags |= flags::OVERLINE,
                55 => pen.flags &= !flags::OVERLINE,
                59 => ul = Color::DEFAULT,
                90..=97 => pen.fg = Color::indexed((code - 90 + 8) as u8),
                100..=107 => pen.bg = Color::indexed((code - 100 + 8) as u8),
                38 | 48 | 58 => {
                    let (color, used) = extended_color(&ps, i);
                    i += used;
                    if let Some(c) = color {
                        match code {
                            38 => pen.fg = c,
                            48 => pen.bg = c,
                            _ => ul = c,
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
        // SGR 0 kept the link: the extras' index is set again for (ul, link) either way
        let link = self.cur.pen.link;
        self.set_pen_extra(ul, link);
    }

    fn reset_pen(&mut self) {
        let link = self.cur.pen.link;
        self.cur.pen = Default::default();
        self.set_pen_extra(Color::DEFAULT, link);
    }

    /// DECRQSS's answer for SGR: the pen as a program would set it.
    fn pen_sgr(&self) -> String {
        let pen = &self.cur.pen;
        let mut s = String::from("0");
        let f = pen.flags;
        for (bit, code) in [
            (flags::BOLD, "1"),
            (flags::FAINT, "2"),
            (flags::ITALIC, "3"),
            (flags::BLINK, "5"),
            (flags::INVERSE, "7"),
            (flags::INVISIBLE, "8"),
            (flags::STRIKE, "9"),
            (flags::OVERLINE, "53"),
        ] {
            if f & bit != 0 {
                s.push(';');
                s.push_str(code);
            }
        }
        let ul = (f & flags::UL_MASK) >> flags::UL_SHIFT;
        if ul == 1 {
            s.push_str(";4");
        } else if ul > 1 {
            s.push_str(&format!(";4:{ul}"));
        }
        let color = |s: &mut String, base: u16, c: Color| match c.kind() {
            crate::cell::ColorKind::Default => {}
            crate::cell::ColorKind::Indexed(i) => s.push_str(&format!(";{};5;{i}", base)),
            crate::cell::ColorKind::Rgb([r, g, b]) => {
                s.push_str(&format!(";{};2;{r};{g};{b}", base))
            }
        };
        color(&mut s, 38, pen.fg);
        color(&mut s, 48, pen.bg);
        color(&mut s, 58, pen.ul);
        s
    }

    // ---- DCS answers ----

    fn decrqss(&mut self, b: &[u8]) {
        let answer = match b {
            b"m" => Some(format!("{}m", self.pen_sgr())),
            b"r" => Some(format!("{};{}r", self.top + 1, self.bottom + 1)),
            b" q" => Some(format!("{} q", self.decscusr)),
            _ => None,
        };
        match answer {
            Some(a) => self.reply(format!("\x1bP1$r{a}\x1b\\").as_bytes()),
            None => self.reply(b"\x1bP0$r\x1b\\"),
        }
    }

    /// XTGETTCAP: TN, Co and colors, RGB; `DCS 0 + r ST` for every other name (its name never echoed).
    fn xtgettcap(&mut self, b: &[u8]) {
        for name in b.split(|&c| c == b';') {
            let Some(name) = unhex(name) else {
                self.reply(b"\x1bP0+r\x1b\\");
                continue;
            };
            let known: Option<(&str, &str)> = match name.as_slice() {
                b"TN" => Some(("TN", "xterm-256color")),
                b"Co" => Some(("Co", "256")),
                b"colors" => Some(("colors", "256")),
                b"RGB" => Some(("RGB", "8")),
                _ => None,
            };
            match known {
                Some((n, v)) => {
                    let r = format!("\x1bP1+r{}={}\x1b\\", hex(n.as_bytes()), hex(v.as_bytes()));
                    self.reply(r.as_bytes());
                }
                None => self.reply(b"\x1bP0+r\x1b\\"),
            }
        }
    }

    // ---- titles ----

    pub(crate) fn set_title(&mut self, t: String) {
        if t != self.title {
            self.title = t.clone();
            self.event(Event::Title(t));
        }
    }
}

/// 38, 48 and 58's colours, in both separators (`38;5;n`, `38;2;r;g;b`, `38:5:n`, `38:2::r:g:b`, `38:2:r:g:b`).
/// Answers the colour and how many further parameters it took.
fn extended_color(ps: &[&[u16]], i: usize) -> (Option<Color>, usize) {
    let p = ps[i];
    if p.len() > 1 {
        // colon form: everything in this parameter
        return match p[1] {
            5 if p.len() >= 3 => (Some(Color::indexed(p[2].min(255) as u8)), 0),
            2 if p.len() >= 6 => (Some(rgb(p[3], p[4], p[5])), 0),
            2 if p.len() == 5 => (Some(rgb(p[2], p[3], p[4])), 0),
            _ => (None, 0),
        };
    }
    let next = |k: usize| ps.get(i + k).map(|q| q[0]);
    match next(1) {
        Some(5) => match next(2) {
            Some(n) => (Some(Color::indexed(n.min(255) as u8)), 2),
            None => (None, 1),
        },
        Some(2) => match (next(2), next(3), next(4)) {
            (Some(r), Some(g), Some(b)) => (Some(rgb(r, g, b)), 4),
            _ => (None, ps.len() - i - 1),
        },
        Some(_) => (None, 1),
        None => (None, 0),
    }
}

fn rgb(r: u16, g: u16, b: u16) -> Color {
    Color::rgb(r.min(255) as u8, g.min(255) as u8, b.min(255) as u8)
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

fn unhex(s: &[u8]) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || s.is_empty() {
        return None;
    }
    let d = |c: u8| (c as char).to_digit(16);
    s.chunks(2)
        .map(|p| Some((d(p[0])? * 16 + d(p[1])?) as u8))
        .collect()
}

impl OscSink for Core {
    fn escape(&mut self) {
        self.end_grapheme();
    }

    #[inline]
    fn print_ascii(&mut self, bytes: &[u8]) -> bool {
        self.print_ascii_span(bytes);
        true
    }

    fn osc(&mut self, data: &[u8], bel: bool) {
        self.handle_osc(data, bel);
    }

    fn osc_capped(&mut self, num: Option<u32>, _len: usize) {
        self.counts.osc_capped += 1;
        let _ = num;
    }

    fn osc_cancelled(&mut self) {
        self.counts.osc_cancelled += 1;
    }
}

/// Unicode's `Default_Ignorable_Code_Point` set (DerivedCoreProperties.txt, Unicode 15.1 and 16.0): invisible by
/// definition. It holds the bidi controls, the zero-width characters, the Hangul fillers, the variation selectors and
/// the tags (which spell ASCII nobody sees).
pub fn default_ignorable(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x034F
            | 0x061C
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFF0..=0xFFF8
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
    )
}

/// A title without what could reorder or hide the window's own prefix (design §5.10): control characters, every
/// default-ignorable code point (review m16) and the line and paragraph separators; at most [`TITLE_MAX`] bytes.
pub fn clean_title(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars() {
        let drop = c.is_control() || default_ignorable(c) || matches!(c, '\u{2028}' | '\u{2029}');
        if drop {
            continue;
        }
        if out.len() + c.len_utf8() > TITLE_MAX {
            break;
        }
        out.push(c);
    }
    out
}

/// A program's clipboard text without C0 and C1 controls but TAB and LF (a CR before LF goes, a lone CR becomes LF), so
/// a paste elsewhere cannot run what it hid (review m14). Answers the text and how many controls went.
pub fn clipboard_clean(raw: &str) -> (String, usize) {
    let mut out = String::with_capacity(raw.len());
    let mut removed = 0;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\t' | '\n' => out.push(c),
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                }
            }
            c if c.is_control() => removed += 1,
            c => out.push(c),
        }
    }
    (out, removed)
}

/// A colour spec as xterm reads it: `rgb:r/g/b` (1 to 4 hex digits each) or `#rgb`, `#rrggbb`, `#rrrgggbbb`,
/// `#rrrrggggbbbb`. Names are not read.
pub fn parse_color(s: &[u8]) -> Option<[u8; 3]> {
    let s = std::str::from_utf8(s).ok()?;
    let scale = |h: &str| -> Option<u8> {
        if h.is_empty() || h.len() > 4 {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        let max = (1u32 << (4 * h.len())) - 1;
        Some(((v * 255 + max / 2) / max) as u8)
    };
    if let Some(rest) = s.strip_prefix("rgb:") {
        let mut it = rest.split('/');
        let (r, g, b) = (it.next()?, it.next()?, it.next()?);
        if it.next().is_some() {
            return None;
        }
        return Some([scale(r)?, scale(g)?, scale(b)?]);
    }
    if let Some(h) = s.strip_prefix('#') {
        if !matches!(h.len(), 3 | 6 | 9 | 12) || !h.is_ascii() {
            return None;
        }
        let k = h.len() / 3;
        return Some([scale(&h[..k])?, scale(&h[k..2 * k])?, scale(&h[2 * k..])?]);
    }
    None
}

/// xterm's answer form for a colour: 16 bits a channel.
pub fn format_color(c: [u8; 3]) -> String {
    format!(
        "rgb:{:04x}/{:04x}/{:04x}",
        c[0] as u16 * 257,
        c[1] as u16 * 257,
        c[2] as u16 * 257
    )
}

/// Base64 as OSC 52 carries it; None when it is not.
pub fn base64_decode(s: &[u8]) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let s: Vec<u8> = s.iter().copied().filter(|&c| c != b'=').collect();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.chunks(4) {
        let mut n = 0u32;
        for (k, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * k);
        }
        match chunk.len() {
            4 => out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]),
            3 => out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8]),
            2 => out.push((n >> 16) as u8),
            _ => return None,
        }
    }
    Some(out)
}

impl Core {
    fn handle_osc(&mut self, data: &[u8], bel: bool) {
        let (num, rest) = match data.iter().position(|&b| b == b';') {
            Some(i) => (&data[..i], &data[i + 1..]),
            None => (data, &data[data.len()..]),
        };
        // ASCII digits only, as the OSC reader reads it (`+52` is no number; review n4)
        let num: Option<u32> = std::str::from_utf8(num)
            .ok()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse().ok());
        let end: &[u8] = if bel { b"\x07" } else { b"\x1b\\" };
        let nparams = data.split(|&b| b == b';').count().min(255) as u8;
        let Some(num) = num else {
            self.unsupported(Shape {
                intro: b']',
                private: 0,
                inter: 0,
                fin: 0,
                params: nparams,
                num: u32::MAX,
            });
            return;
        };
        match num {
            0 | 2 => {
                let t = clean_title(&String::from_utf8_lossy(rest));
                self.set_title(t);
            }
            // the icon name alone: nothing of Xiu's shows it
            1 => {}
            4 => self.osc_palette(rest, end),
            104 => self.osc_palette_reset(rest),
            10..=12 => self.osc_dynamic(num, rest, end),
            110..=112 => {
                match num {
                    110 => self.fg = self.cfg.theme.fg,
                    111 => self.bg = self.cfg.theme.bg,
                    _ => self.cursor_color = self.cfg.theme.cursor,
                }
                self.palette_dirty = true;
            }
            7 => {
                let f = String::from_utf8_lossy(rest).into_owned();
                self.folder = Some(f.clone());
                self.event(Event::Viewer(ViewerAction::Folder(f)));
            }
            8 => self.osc_link(rest),
            52 => self.osc_clipboard(rest),
            20463 => self.keyboard_request(rest),
            133 => {
                self.prompt_mark = rest
                    .first()
                    .map(|&b| b as char)
                    .filter(|c| c.is_ascii_alphabetic())
            }
            // notifications, progress, iTerm2's: accepted and ignored (design §5.10)
            9 | 777 | 1337 => {}
            // OSC 20462 is claimed for objects (objects' design §15, 1.1): taken within its cap, never answered,
            // never drawn, counted by its shape until objects step 1
            _ => self.unsupported(Shape {
                intro: b']',
                private: 0,
                inter: 0,
                fin: 0,
                params: nparams,
                num,
            }),
        }
    }

    fn osc_palette(&mut self, rest: &[u8], end: &[u8]) {
        let parts: Vec<&[u8]> = rest.split(|&b| b == b';').collect();
        for pair in parts.chunks(2) {
            let [idx, spec] = pair else { break };
            let Some(i) = std::str::from_utf8(idx)
                .ok()
                .and_then(|s| s.parse::<u8>().ok())
            else {
                continue;
            };
            if *spec == b"?" {
                let c = format_color(self.palette[i as usize]);
                let mut r = format!("\x1b]4;{i};{c}").into_bytes();
                r.extend_from_slice(end);
                self.reply(&r);
            } else if let Some(c) = parse_color(spec) {
                self.palette[i as usize] = c;
                self.palette_dirty = true;
            }
        }
    }

    fn osc_palette_reset(&mut self, rest: &[u8]) {
        let theme = *self.theme_palette;
        if rest.is_empty() {
            *self.palette = theme;
        } else {
            for idx in rest.split(|&b| b == b';') {
                if let Some(i) = std::str::from_utf8(idx)
                    .ok()
                    .and_then(|s| s.parse::<u8>().ok())
                {
                    self.palette[i as usize] = theme[i as usize];
                }
            }
        }
        self.palette_dirty = true;
    }

    /// OSC 10, 11 and 12, and xterm's chaining (`OSC 10;fg;bg` sets 10 then 11).
    fn osc_dynamic(&mut self, num: u32, rest: &[u8], end: &[u8]) {
        for (k, spec) in rest.split(|&b| b == b';').enumerate() {
            let which = num as usize + k;
            if which > 12 {
                break;
            }
            if spec == b"?" {
                let c = match which {
                    10 => self.fg,
                    11 => self.bg,
                    _ => self.cursor_color,
                };
                let mut r = format!("\x1b]{which};{}", format_color(c)).into_bytes();
                r.extend_from_slice(end);
                self.reply(&r);
            } else if let Some(c) = parse_color(spec) {
                match which {
                    10 => self.fg = c,
                    11 => self.bg = c,
                    _ => self.cursor_color = c,
                }
                self.palette_dirty = true;
            }
        }
    }

    /// OSC 8: `params;uri`, an empty uri ends the link. Only `id=` is read of the params.
    fn osc_link(&mut self, rest: &[u8]) {
        let Some(i) = rest.iter().position(|&b| b == b';') else {
            return;
        };
        let (params, uri) = (&rest[..i], &rest[i + 1..]);
        let ul = self.cur.pen.ul;
        if uri.is_empty() {
            self.set_pen_extra(ul, 0);
            return;
        }
        let id = params
            .split(|&b| b == b':')
            .find_map(|p| p.strip_prefix(b"id="))
            .map(|v| String::from_utf8_lossy(v).into_owned().into());
        let link = Link {
            id,
            uri: String::from_utf8_lossy(uri).into_owned().into(),
        };
        let id = self.link_id(link);
        self.set_pen_extra(ul, id);
    }

    /// OSC 52: a write becomes an event for the window's rules (§8.3); a read (`?`) is never answered.
    fn osc_clipboard(&mut self, rest: &[u8]) {
        let Some(i) = rest.iter().position(|&b| b == b';') else {
            return;
        };
        let data = &rest[i + 1..];
        if data == b"?" {
            self.counts.clipboard_reads_refused += 1;
            return;
        }
        if let Some(bytes) = base64_decode(data) {
            let text = String::from_utf8_lossy(&bytes);
            let (text, removed) = clipboard_clean(&text);
            self.counts.clipboard_controls_removed += removed as u64;
            self.event(Event::Viewer(ViewerAction::Clipboard(text)));
        }
    }
}
