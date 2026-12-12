//! A primary-screen viewport. Its top is an absolute scrollback row. History
//! rows are padded or clipped to the current grid width by the renderer.
use super::Tab;
use xiu_core::grid::{CellSize, Margins};
use xiu_term::input::{
    Mods, MouseAction, MouseButton, MouseInput, encode_mouse, encode_wheel_as_keys,
};
use xiu_term::{MouseMode, Term};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Motion {
    Lines(isize),
    PageUp,
    PageDown,
    Top,
    Bottom,
}

#[derive(Default)]
pub(crate) struct Scroll {
    pub(crate) anchor: Option<u64>,
    pub(crate) new_output: bool,
}

impl Scroll {
    pub(crate) fn clamp(&mut self, term: &Term) {
        if let Some(row) = self.anchor {
            let sb = term.scrollback();
            self.anchor = sb
                .len()
                .checked_sub(1)
                .map(|last| row.clamp(sb.first_abs(), sb.first_abs().saturating_add(last as u64)));
            self.new_output &= self.anchor.is_some();
        }
    }

    fn apply(&mut self, term: &Term, motion: Motion) {
        if term.alt_screen() {
            return;
        }
        let sb = term.scrollback();
        let first = sb.first_abs();
        let bottom = first.saturating_add(sb.len() as u64);
        let top = self.anchor.unwrap_or(bottom).clamp(first, bottom);
        let page = term.rows().saturating_sub(1) as u64;
        let next = match motion {
            Motion::Top => first,
            Motion::Bottom => bottom,
            Motion::PageUp => top.saturating_sub(page),
            Motion::PageDown => top.saturating_add(page),
            Motion::Lines(up) if up > 0 => top.saturating_sub(up as u64),
            Motion::Lines(up) => top.saturating_add(up.unsigned_abs() as u64),
        }
        .clamp(first, bottom);
        self.anchor = (next < bottom).then_some(next);
        self.new_output &= self.anchor.is_some();
    }
}

pub(crate) fn cell_at(
    point: (f64, f64),
    cell: CellSize,
    margins: Margins,
    grid: (usize, usize),
) -> (usize, usize) {
    let axis = |coordinate, margin, size: u32, count: usize| {
        (((coordinate - f64::from(margin)) / f64::from(size.max(1))) as usize)
            .min(count.saturating_sub(1))
    };
    (
        axis(point.0, margins.left, cell.width, grid.0),
        axis(point.1, margins.top, cell.height, grid.1),
    )
}

impl Tab {
    pub(crate) fn scroll(&mut self, motion: Motion) {
        self.state.with(|s| s.scroll.apply(&s.term, motion));
    }

    pub(super) fn bottom_on_input(&mut self) {
        self.chrome_dirty |= self.state.with(|s| {
            let changed = s.scroll.anchor.take().is_some();
            s.scroll.new_output = false;
            changed
        });
    }

    pub(crate) fn wheel(
        &mut self,
        now: u64,
        delta: (isize, isize),
        (col, row): (usize, usize),
        mods: Mods,
    ) {
        if mods.ctrl || delta == (0, 0) || !self.accepts_input() {
            return;
        }
        let modes = self.state.with(|s| s.term.input_modes());
        let (x, y) = delta;
        if modes.mouse != MouseMode::Off {
            for (n, positive, negative) in [
                (y, MouseButton::WheelUp, MouseButton::WheelDown),
                (x, MouseButton::WheelRight, MouseButton::WheelLeft),
            ] {
                if n == 0 {
                    continue;
                }
                let event = MouseInput {
                    button: if n > 0 { positive } else { negative },
                    action: MouseAction::Press,
                    col,
                    row,
                    mods,
                };
                if let Some(bytes) = encode_mouse(&event, &modes) {
                    self.flush_resize();
                    self.write_key(now, &bytes);
                }
            }
        } else if y != 0 {
            if modes.alt_screen {
                // Bound the encoder's allocation to the existing input item limit.
                let rows = y.unsigned_abs().min(xiu_term::input::PASTE_MAX / 3);
                if let Some(bytes) = encode_wheel_as_keys(y > 0, rows, &modes) {
                    self.flush_resize();
                    self.write_key(now, &bytes);
                }
            } else {
                self.scroll(Motion::Lines(y));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab::tests::Harness;
    use std::time::Duration;
    use xiu_pty::{Size, lifecycle::Kind};
    use xiu_term::Config;

    #[test]
    fn scroll_anchor_survives_output_and_clamps_after_trim_and_reflow() {
        let mut h = Harness::new(Kind::Linux);
        h.tab.state.with(|s| {
            s.term = Term::new(Config {
                rows: 4,
                cols: 6,
                scrollback_rows: 80,
                ..Config::default()
            })
        });
        h.fed(&b"abcd\r\n".repeat(20));
        h.tab.scroll(Motion::PageUp);
        let at = h.tab.state.with(|s| s.scroll.anchor.unwrap());
        h.fed(&b"efgh\r\n".repeat(50));
        h.tab.state.with(|s| {
            assert_eq!(s.scroll.anchor, Some(at));
            assert!(s.scroll.new_output);
        });
        h.fed(b"\x1b[?1049h");
        h.tab.scroll(Motion::Bottom);
        h.fed(b"\x1b[?1049l");
        assert_eq!(h.tab.state.with(|s| s.scroll.anchor), Some(at));
        h.fed(&b"ijkl\r\n".repeat(100));
        h.tab
            .state
            .with(|s| assert_eq!(s.scroll.anchor, Some(s.term.scrollback().first_abs())));
        h.tab.scroll(Motion::Lines(-4));
        let before = h.tab.state.with(|s| s.scroll.anchor.unwrap());
        h.tab.resize(10, Size::cells(2, 3));
        h.tab.state.with(|s| {
            assert_eq!(s.history_epoch, 1);
            let sb = s.term.scrollback();
            let nearest = before.clamp(sb.first_abs(), sb.first_abs() + sb.len() as u64 - 1);
            assert_eq!(s.scroll.anchor, Some(nearest));
        });
        h.tab.scroll(Motion::Bottom);
        h.tab.scroll(Motion::Lines(1));
        assert!(h.tab.state.with(|s| s.scroll.anchor.is_some()));
        h.tab.focus(true);
        assert!(h.tab.state.with(|s| s.scroll.anchor.is_some()));
        h.tab.ime_commit("x");
        assert_eq!(h.writes.recv_timeout(Duration::from_secs(2)).unwrap(), b"x");
        assert!(
            h.tab
                .state
                .with(|s| s.scroll.anchor.is_none() && !s.scroll.new_output)
        );
    }

    #[test]
    fn wheel_routes_mouse_alternate_and_primary_using_the_program_encoders() {
        let mut h = Harness::new(Kind::Linux);
        let cell = CellSize {
            width: 8,
            height: 16,
        };
        let margins = Margins::even(4);
        assert_eq!(cell_at((-2., 90.), cell, margins, (6, 4)), (0, 3));
        let at = cell_at((30., 25.), cell, margins, (6, 4));
        assert_eq!(at, (3, 1));
        h.fed(&b"row\r\n".repeat(50));
        h.tab.wheel(
            1,
            (0, 3),
            at,
            Mods {
                ctrl: true,
                ..Mods::NONE
            },
        );
        assert_eq!(h.tab.state.with(|s| s.scroll.anchor), None);
        h.tab.wheel(2, (0, 3), at, Mods::NONE);
        h.tab.state.with(|s| {
            assert_eq!(
                s.scroll.anchor,
                Some(s.term.scrollback().first_abs() + s.term.scrollback().len() as u64 - 3)
            )
        });
        h.tab.wheel(2, (3, 0), at, Mods::NONE);
        assert!(h.writes.try_recv().is_err());
        for (mode, delta, button) in [
            (b"\x1b[?1000h".as_slice(), (0, 3), MouseButton::WheelUp),
            (b"\x1b[?1006h", (-3, 0), MouseButton::WheelLeft),
        ] {
            h.fed(mode);
            let expected = h.tab.state.with(|s| {
                encode_mouse(
                    &MouseInput {
                        button,
                        action: MouseAction::Press,
                        col: at.0,
                        row: at.1,
                        mods: Mods::NONE,
                    },
                    &s.term.input_modes(),
                )
                .unwrap()
            });
            h.tab.wheel(3, delta, at, Mods::NONE);
            assert_eq!(
                h.writes.recv_timeout(Duration::from_secs(2)).unwrap(),
                expected
            );
            assert_eq!(h.tab.state.with(|s| s.scroll.anchor), None);
        }
        h.fed(b"\x1b[?1000l\x1b[?1049h\x1b[?1007h");
        let expected = h
            .tab
            .state
            .with(|s| encode_wheel_as_keys(false, 3, &s.term.input_modes()).unwrap());
        h.tab.wheel(4, (0, -3), at, Mods::NONE);
        assert_eq!(
            h.writes.recv_timeout(Duration::from_secs(2)).unwrap(),
            expected
        );
        h.tab.wheel(5, (-3, 0), at, Mods::NONE);
        h.fed(b"\x1b[?1007l");
        h.tab.wheel(6, (0, 3), at, Mods::NONE);
        // The committed fence proves that neither of the preceding gestures wrote bytes.
        h.tab.ime_commit("fence");
        assert_eq!(
            h.writes.recv_timeout(Duration::from_secs(2)).unwrap(),
            b"fence"
        );
    }
}
