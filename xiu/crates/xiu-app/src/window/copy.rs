//! Plain-text transfers initiated by the native window. On X11 the owner
//! must stay alive after setting the text to serve other applications.
use super::Xiu;

#[derive(Default)]
pub(super) struct Clipboard {
    native: Option<arboard::Clipboard>,
    #[cfg(test)]
    writes: Option<Vec<String>>,
}

impl Clipboard {
    fn native(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        if self.native.is_none() {
            self.native = Some(arboard::Clipboard::new()?);
        }
        Ok(self.native.as_mut().unwrap())
    }

    pub(super) fn text(&mut self) -> Option<String> {
        #[cfg(test)]
        if let Some(writes) = &self.writes {
            return writes.last().cloned();
        }
        match self.native().and_then(arboard::Clipboard::get_text) {
            Ok(text) => Some(text),
            Err(_) => {
                log::info!("term.cap: nothing pasted");
                None
            }
        }
    }

    fn set(&mut self, text: String) {
        #[cfg(test)]
        if let Some(writes) = &mut self.writes {
            writes.push(text);
            return;
        }
        if self.native().and_then(|c| c.set_text(text)).is_err() {
            log::info!("term.cap: nothing copied");
        }
    }
}

impl<P> Xiu<P> {
    pub(super) fn copy_selection(&mut self) {
        let Some(tab) = &self.surfaces.tab else {
            return;
        };
        // Take an owned snapshot before doing any OS work. Output may have
        // invalidated the selection since Ctrl+C was classified.
        let selected = tab.state.with(|s| s.term.selection_text());
        if let Some(text) = selected.filter(|s| !s.is_empty()) {
            self.clipboard.set(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::TabKey;
    use crate::tab::Tab;
    use crate::tab::tests::Harness;
    use crate::window::tests::{recv, stroke, ui};
    use winit::keyboard::ModifiersState;
    use xiu_pty::lifecycle::Kind;
    use xiu_term::select::{Point, SelKind};

    const CTRL: ModifiersState = ModifiersState::CONTROL;
    const BOTH: ModifiersState = CTRL.union(ModifiersState::SHIFT);

    fn selected(tab: Tab) -> Xiu<()> {
        let mut x = ui(tab);
        x.clipboard.writes = Some(Vec::new());
        x.surfaces.tab.as_ref().unwrap().state.with(|s| {
            s.term.advance("!e\u{301}語\r\nxy!".as_bytes());
            s.term.advance("\r\n".repeat(s.term.rows() - 1).as_bytes());
            assert!(!s.term.scrollback().is_empty());
            let line = s.term.first_line();
            s.term.select_start(Point { line, col: 1 }, SelKind::Chars);
            s.term.select_extend(Point {
                line: line + 1,
                col: 1,
            });
        });
        x
    }

    #[test]
    fn copy_chords_write_plain_history_once_and_retain_their_release() {
        // The OS supplies ActiveEventLoop and KeyEvent. Pin that final arm
        // here, then drive its input classifier and action without a window.
        assert!(include_str!("../window.rs").contains("TabKey::Copy => self.copy_selection()"));
        for (code, logical, mods) in [("KeyC", "C", BOTH), ("Insert", "Insert", CTRL)] {
            let h = Harness::new(Kind::Linux);
            let mut x = selected(h.tab);
            let mut key = stroke(code, logical);
            key.mods = mods;
            assert_eq!(x.route_stroke(&key, false, false), TabKey::Copy);
            x.copy_selection();
            assert_eq!(x.clipboard.text().as_deref(), Some("e\u{301}語\nxy"));
            x.surfaces
                .tab
                .as_ref()
                .unwrap()
                .state
                .with(|s| s.term.clear_selection());
            key.mods = ModifiersState::empty();
            key.repeat = true;
            assert_eq!(x.route_stroke(&key, false, false), TabKey::Consumed);
            key.repeat = false;
            key.pressed = false;
            assert_eq!(x.route_stroke(&key, false, false), TabKey::Consumed);
            key.mods = mods;
            key.pressed = true;
            assert_eq!(x.route_stroke(&key, false, false), TabKey::Copy);
            x.copy_selection();
            x.surfaces.tab.as_ref().unwrap().state.with(|s| {
                let line = s.term.last_line();
                s.term.select_start(Point { line, col: 0 }, SelKind::Chars);
            });
            x.copy_selection();
            assert_eq!(x.clipboard.writes.unwrap().len(), 1);
        }
    }

    #[test]
    fn ctrl_c_without_selection_reaches_the_program_on_every_platform() {
        let h = Harness::new(Kind::Linux);
        let mut x = selected(h.tab);
        let mut key = stroke("KeyC", "c");
        key.mods = CTRL;
        let selected = x.route_stroke(&key, false, false);
        if cfg!(windows) {
            assert_eq!(selected, TabKey::Copy);
            x.copy_selection();
            assert_eq!(x.clipboard.text().as_deref(), Some("e\u{301}語\nxy"));
        } else {
            assert_eq!(selected, TabKey::Program);
        }
        x.surfaces
            .tab
            .as_ref()
            .unwrap()
            .state
            .with(|s| s.term.clear_selection());
        key.pressed = false;
        x.route_stroke(&key, false, false);
        key.pressed = true;
        assert_eq!(x.route_stroke(&key, false, false), TabKey::Program);
        x.program_stroke(0, &key);
        assert_eq!(recv(&h.writes), [3]);
    }

    #[test]
    fn a_widget_exclusive_keys_and_root_have_priority_over_copy() {
        let h = Harness::new(Kind::Linux);
        let mut x = selected(h.tab);
        let mut key = stroke("KeyC", "C");
        key.mods = BOTH;
        assert_eq!(x.route_stroke(&key, true, false), TabKey::Program);
        x.open_menu();
        assert_eq!(x.route_stroke(&key, false, false), TabKey::Widget);
        x.switch_surface();
        assert_eq!(x.route_stroke(&key, false, false), TabKey::Root);
        assert!(x.clipboard.writes.unwrap().is_empty());
    }
}
