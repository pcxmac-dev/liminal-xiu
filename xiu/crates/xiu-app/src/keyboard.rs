//! The input owner for the root shell, its keyboard commands and the Menu page.

use std::collections::VecDeque;

use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::keyboard::{Key, ModifiersState, PhysicalKey};
use xiu_core::grid::{CellSize, Margins};
use xiu_core::shell::{Effect, Key as EditorKey, LineKind, Shell, View, ViewRow};
use xiu_term::input::Mods;
use xiu_term::key_event::RawKey;
use xiu_term::keyboard::Activity;
use xiu_term::layout::{Layout, LayoutResult};
use xiu_term::{Config, Term};

use crate::keyboard_page::KeyboardPage;

pub struct Stroke {
    pub code: String,
    pub scan: Option<u32>,
    pub logical: String,
    pub text: Option<String>,
    pub pressed: bool,
    pub repeat: bool,
    pub mods: ModifiersState,
    pub altgr: bool,
    pub caps: bool,
    pub numlock: Option<bool>,
}

impl Stroke {
    pub fn winit(event: &KeyEvent, mods: ModifiersState, caps: bool, altgr: bool) -> Self {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        let scan = {
            use winit::platform::scancode::PhysicalKeyExtScancode;
            event.physical_key.to_scancode()
        };
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let scan = None;
        let code = match event.physical_key {
            PhysicalKey::Code(code) => format!("{code:?}"),
            PhysicalKey::Unidentified(_) => "Unidentified".into(),
        };
        let logical = match &event.logical_key {
            Key::Character(s) => s.to_string(),
            Key::Named(key) => format!("{key:?}"),
            Key::Dead(Some(c)) => format!("dead {c}"),
            Key::Dead(None) => "dead".into(),
            Key::Unidentified(_) => String::new(),
        };
        Self {
            code,
            scan,
            logical,
            mods,
            caps,
            altgr,
            pressed: event.state == ElementState::Pressed,
            repeat: event.repeat,
            text: event.text.as_ref().map(ToString::to_string),
            numlock: native_numlock(),
        }
    }

    fn raw(&self) -> RawKey<'_> {
        RawKey {
            code: &self.code,
            scan: self.scan,
            logical: &self.logical,
            text: self.text.as_deref(),
            pressed: self.pressed,
            repeat: self.repeat,
            mods: Mods {
                shift: self.mods.shift_key(),
                alt: self.mods.alt_key(),
                ctrl: self.mods.control_key(),
            },
            super_key: self.mods.super_key(),
            caps: self.caps,
            altgr: self.altgr,
            numlock: self.numlock,
        }
    }
}

#[cfg(windows)]
fn native_numlock() -> Option<bool> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_NUMLOCK};
    // SAFETY: reads the toggle bit for Num Lock on the calling thread.
    Some(unsafe { GetKeyState(i32::from(VK_NUMLOCK)) } & 1 != 0)
}

#[cfg(not(windows))]
fn native_numlock() -> Option<bool> {
    None
}

/// The caller retains its original winit/DOM handling for System and unnamed
/// positions. A remapped Ctrl+V uses the native clipboard just like System.
pub enum Route {
    Host,
    Paste,
    Taken(Effect),
}

pub struct Keyboard {
    term: Term,
    pub page: KeyboardPage,
    output: VecDeque<String>,
    caps: bool,
    right_alt: bool,
    os_altgr: bool,
    /// Count explicit commits (including reselecting System while a Login read is pending).
    revision: u64,
    notice: Option<String>,
    /// Repeats of the key that closed a capture belong to that capture through keyup.
    closing_key: Option<String>,
}

impl Default for Keyboard {
    fn default() -> Self {
        let mut term = Term::new(Config {
            cols: 2,
            rows: 1,
            ..Config::default()
        });
        term.keyboard_owner(true);
        Self {
            term,
            page: KeyboardPage::default(),
            output: VecDeque::new(),
            caps: false,
            right_alt: false,
            os_altgr: false,
            revision: 0,
            notice: None,
            closing_key: None,
        }
    }
}

impl Keyboard {
    pub fn winit_stroke(
        &mut self,
        event: &KeyEvent,
        modifiers: ModifiersState,
        now: u64,
    ) -> Stroke {
        use winit::keyboard::KeyCode;
        let down = event.state == ElementState::Pressed;
        if event.physical_key == KeyCode::AltRight {
            self.right_alt = down;
            self.os_altgr = down
                && (matches!(
                    event.logical_key,
                    Key::Named(winit::keyboard::NamedKey::AltGraph)
                ) || (cfg!(windows) && modifiers.control_key()));
        }
        if event.physical_key == KeyCode::CapsLock && down && !event.repeat {
            self.caps = !self.caps;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};
            // SAFETY: reads the calling thread's lock-key toggle bit.
            self.caps = unsafe { GetKeyState(i32::from(VK_CAPITAL)) } & 1 != 0;
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if down && !(modifiers.alt_key() || self.right_alt || modifiers.control_key()) {
            use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
            if let (Key::Character(base), Key::Character(typed)) =
                (event.key_without_modifiers(), &event.logical_key)
                && base.chars().count() == 1
                && base.chars().all(char::is_lowercase)
                && (typed == &base || typed.as_str() == base.to_uppercase())
            {
                self.caps = typed.chars().all(char::is_uppercase) ^ modifiers.shift_key();
            }
        }
        let altgr = if self.layout(now) == Layout::System {
            self.os_altgr
                || (cfg!(windows)
                    && modifiers.control_key()
                    && modifiers.alt_key()
                    && event.text.is_some())
        } else {
            self.right_alt
        };
        Stroke::winit(event, modifiers, self.caps, altgr)
    }

    pub fn layout(&mut self, now: u64) -> Layout {
        self.tick(now);
        self.term.keyboard_layout(now)
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    pub fn saved(&self) -> Layout {
        self.term.keyboard_saved_layout()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    #[cfg(target_arch = "wasm32")]
    pub fn notice(&mut self, msg: &str) {
        self.notice = Some(msg.to_owned());
    }

    #[cfg(target_arch = "wasm32")]
    pub fn restore(&mut self, layout: Layout) {
        self.term.keyboard_restore(layout);
    }

    pub fn exclusive(&mut self, now: u64) -> bool {
        self.tick(now);
        self.page.active() || self.term.keyboard_activity(now) != Activity::Idle
    }

    pub fn deadline(&self) -> Option<u64> {
        self.term.keyboard_deadline()
    }

    pub fn tick(&mut self, now: u64) -> bool {
        if let Some(line) = self.term.keyboard_tick(now) {
            self.print(&line);
            true
        } else {
            false
        }
    }

    pub fn release(&mut self) {
        self.term.keyboard_release();
        self.right_alt = false;
        self.os_altgr = false;
        self.closing_key = None;
    }

    pub fn dismiss(&mut self) {
        self.release();
        self.page.dismiss();
        self.output.clear();
        self.notice = None;
    }

    pub fn menu(&mut self) {
        self.release();
        self.output.clear();
        self.page.toggle_menu();
    }

    pub fn pointer(&mut self, now: u64, event: &WindowEvent, cell: CellSize, margins: Margins) {
        if let Some(layout) = self.page.pointer(event, cell, margins) {
            self.select(now, layout);
        }
    }

    fn select(&mut self, now: u64, layout: Layout) {
        self.term
            .keyboard_command(now, &format!("keymap set {}", layout.name()));
        self.revision += 1;
        self.notice = None;
    }

    fn print(&mut self, text: &str) {
        for line in text.lines() {
            if self.output.len() == 80 {
                self.output.pop_front();
            }
            self.output.push_back(line.to_owned());
        }
    }

    pub fn view(&mut self, shell: &Shell, now: u64) -> View {
        let grid = shell.grid();
        let layout = self.layout(now);
        if let Some(view) = self.page.view(grid, layout, self.notice.as_deref()) {
            return view;
        }
        let mut view = shell.view();
        if !shell.overlay() || (self.output.is_empty() && self.notice.is_none()) {
            return view;
        }
        let mut report: Vec<_> = self
            .output
            .iter()
            .flat_map(|line| {
                xiu_core::text::wrap(line, grid.0)
                    .rows
                    .into_iter()
                    .map(|text| ViewRow {
                        text,
                        kind: LineKind::Output,
                    })
            })
            .collect();
        if let Some(text) = &self.notice {
            report.extend(
                xiu_core::text::wrap(text, grid.0)
                    .rows
                    .into_iter()
                    .map(|text| ViewRow {
                        text,
                        kind: LineKind::Error,
                    }),
            );
        }
        if self.exclusive(now) {
            let first = report.len().saturating_sub(grid.1);
            return View {
                rows: report.split_off(first),
                cursor: None,
                underlines: vec![],
            };
        }
        // Keep the result above the live prompt while the next command is typed.
        // Shell owns the cursor, wrapping, scrollback and composition underlines.
        if shell.scrolled() != 0 {
            return view;
        }
        let Some(prompt) = view.rows.iter().rposition(|r| {
            r.kind == LineKind::Input && r.text.starts_with(xiu_core::shell::PROMPT)
        }) else {
            return view;
        };
        let added = report.len();
        view.rows.splice(prompt..prompt, report);
        let clipped = view.rows.len().saturating_sub(grid.1);
        view.rows.drain(..clipped);
        if let Some(cursor) = &mut view.cursor {
            cursor.row = cursor.row + added - clipped;
        }
        for line in &mut view.underlines {
            line.row = line.row + added - clipped;
        }
        view
    }

    /// Intercept a completed command before the root editor dispatches it.
    pub fn editor(&mut self, shell: &mut Shell, key: EditorKey, now: u64) -> Effect {
        if !shell.overlay() || shell.is_closed() {
            return shell.key(key);
        }
        if key == EditorKey::Enter {
            let line = shell.input().0.trim();
            let menu = line == "xiu menu";
            let mut words = line.split_whitespace();
            let choosing = words.next() == Some("keymap")
                && words.next() == Some("set")
                && words.next().and_then(Layout::parse).is_some()
                && words.next().is_none();
            let answer = self.term.keyboard_command(now, line);
            if menu || answer.is_some() {
                self.output.clear();
                self.notice = None;
                if choosing {
                    self.revision += 1;
                }
                self.print(&format!("{}{line}", xiu_core::shell::PROMPT));
                // The root shell exposes editor actions to host-owned commands.
                shell.key(EditorKey::Home);
                while shell.key(EditorKey::Delete) == Effect::Redraw {}
                if menu {
                    self.menu();
                } else if let Some(answer) = answer {
                    self.print(&answer);
                    if self.term.keyboard_activity(now) == Activity::Scan {
                        self.print(
                            "Bytes show PTY encoding. The Xiu root editor has no zle keymap.",
                        );
                    }
                }
                return Effect::Redraw;
            }
        }
        if key == EditorKey::Enter {
            self.output.clear();
            self.notice = None;
        }
        shell.key(key)
    }

    pub fn paste(&mut self, shell: &mut Shell, text: &str, now: u64) -> Effect {
        use xiu_core::shell::{MAX_PASTE_CHARS, cut_at_grapheme, split_lines};
        if self.exclusive(now) {
            return Effect::None;
        }
        if !text.contains(['\n', '\r']) {
            return shell.paste(text);
        }
        // Delegate ordinary pastes whole, including the root editor's size warning.
        let (input, cursor) = shell.input();
        let mut first = split_lines(text);
        let prefix = first.next().unwrap_or("");
        let first_line = format!("{}{}{}", &input[..cursor], prefix, &input[cursor..]);
        let host_command = |line: &str| {
            matches!(line.split_whitespace().next(), Some("keymap" | "keyscan"))
                || line.trim() == "xiu menu"
        };
        if !host_command(&first_line) && !first.any(host_command) {
            self.output.clear();
            self.notice = None;
            return shell.paste(text);
        }
        let mut effect = Effect::None;
        let mut lines = split_lines(cut_at_grapheme(text, MAX_PASTE_CHARS)).peekable();
        while let Some(line) = lines.next() {
            if self.exclusive(now) || shell.is_closed() {
                break;
            }
            if !line.is_empty() {
                self.output.clear();
                let typed = shell.paste(line);
                if typed != Effect::None {
                    effect = typed;
                }
            }
            if lines.peek().is_some() {
                effect = self.editor(shell, EditorKey::Enter, now);
                if effect == Effect::Exit {
                    break;
                }
            }
        }
        effect
    }

    pub fn route(&mut self, shell: &mut Shell, key: &Stroke, now: u64) -> Route {
        self.tick(now);
        if self.closing_key.as_deref() == Some(&key.code) {
            if key.repeat {
                return Route::Taken(Effect::None);
            }
            self.closing_key = None;
            if !key.pressed {
                return Route::Taken(Effect::None);
            }
        }
        if !self.page.active() && (!shell.overlay() || shell.is_closed()) {
            return Route::Host;
        }
        let layout = self.layout(now);
        let exclusive = self.exclusive(now);
        // System stays on the original path unless an input owner is inspecting it.
        if !exclusive && layout == Layout::System {
            return Route::Host;
        }
        let resolved = self.term.resolve_key(now, &key.raw());
        let mods = resolved.mods;
        if exclusive {
            let scan = resolved.scan;
            if self.page.active() {
                if self.page.scanning() {
                    self.page.observe(&scan, mods);
                }
                if let Some(picked) = self.page.key(&key.code, key.pressed, layout) {
                    self.select(now, picked);
                }
            } else {
                let confirming = self.term.keyboard_activity(now) == Activity::Test
                    && key.pressed
                    && !key.repeat
                    && matches!(key.code.as_str(), "Enter" | "NumpadEnter");
                if let Some(line) = self.term.keyboard_event(now, &scan) {
                    self.print(&line);
                }
                if confirming {
                    self.revision += 1;
                }
            }
            if !self.exclusive(now) {
                self.term.keyboard_release();
                self.closing_key = Some(key.code.clone());
            }
            return Route::Taken(Effect::Redraw);
        }
        if !key.pressed {
            return Route::Host;
        }
        match resolved.mapped {
            LayoutResult::System => Route::Host,
            LayoutResult::Dead(_) | LayoutResult::Empty => Route::Taken(Effect::None),
            LayoutResult::Text(s) => {
                if !mods.altgr && key.mods == ModifiersState::CONTROL && s.eq_ignore_ascii_case("v")
                {
                    return Route::Paste;
                }
                if !mods.altgr
                    && (key.mods.control_key() || key.mods.alt_key() || key.mods.super_key())
                {
                    return Route::Taken(Effect::None);
                }
                Route::Taken(self.editor(shell, EditorKey::Text(s), now))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_core::shell::{Platform, ShellInfo};

    fn root() -> Shell {
        let mut shell = Shell::new(ShellInfo {
            version: "test".into(),
            renderer: "test".into(),
            adapter: String::new(),
            account: "test".into(),
            platform: Platform::Native,
        });
        shell.set_overlay(true);
        shell
    }

    fn stroke(code: &str, text: &str) -> Stroke {
        Stroke {
            code: code.into(),
            scan: Some(0x15),
            logical: text.into(),
            text: Some(text.into()),
            pressed: true,
            repeat: false,
            mods: ModifiersState::empty(),
            altgr: false,
            caps: false,
            numlock: None,
        }
    }

    fn screen(kb: &mut Keyboard, shell: &Shell, now: u64) -> String {
        kb.view(shell, now)
            .rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn scanner_and_picker_share_the_prompt_layout_and_inspect_both_edges() {
        let mut kb = Keyboard::default();
        let mut shell = root();
        shell.resize(240, 24);
        kb.paste(&mut shell, "keymap set german\r\nkeyscan\r\n", 0);
        let mut key = stroke("KeyY", "y");
        kb.route(&mut shell, &key, 1);
        key.pressed = false;
        kb.route(&mut shell, &key, 2);
        let transcript = screen(&mut kb, &shell, 2);
        assert!(transcript.lines().any(|s| s.contains("press physical=KeyY")
            && s.contains("scancode=0x15")
            && s.contains("hex=7a")));
        assert!(
            transcript
                .lines()
                .any(|s| s.contains("release physical=KeyY")
                    && s.contains("result=\"z\"")
                    && s.contains("bytes=\"\""))
        );
        assert_eq!(shell.input().0, "");
        for now in 3..5 {
            kb.route(&mut shell, &stroke("KeyQ", "q"), now);
        }
        assert!(!kb.exclusive(5));
        let mut held_q = stroke("KeyQ", "q");
        held_q.repeat = true;
        assert!(matches!(
            kb.route(&mut shell, &held_q, 5),
            Route::Taken(Effect::None)
        ));
        assert_eq!(shell.input().0, "");
        key.pressed = true;
        kb.route(&mut shell, &key, 6);
        assert_eq!(shell.input().0, "z");
        assert!(screen(&mut kb, &shell, 6).contains("Scan ended."));
        kb.menu();
        kb.route(&mut shell, &stroke("Enter", "Enter"), 7);
        kb.route(&mut shell, &stroke("ArrowRight", "ArrowRight"), 8);
        assert_eq!(kb.saved(), Layout::French);
        kb.dismiss();
        assert_eq!(shell.input().0, "z");
    }

    #[test]
    fn system_resumes_the_original_editor_path_including_ime_text_and_shortcuts() {
        let mut kb = Keyboard::default();
        let mut actual = root();
        let mut reference = root();
        kb.paste(
            &mut actual,
            "keymap set us-international\nkeymap set system\n",
            0,
        );
        for (code, logical, typed, mods) in [
            ("KeyY", "z", "z", ModifiersState::empty()),
            ("KeyA", "a", "å", ModifiersState::empty()),
            ("KeyE", "e", "e\u{301}", ModifiersState::empty()),
            (
                "KeyQ",
                "@",
                "@",
                ModifiersState::CONTROL | ModifiersState::ALT,
            ),
            ("KeyC", "c", "c", ModifiersState::CONTROL),
        ] {
            let mut raw = stroke(code, typed);
            raw.logical = logical.into();
            raw.mods = mods;
            assert!(matches!(kb.route(&mut actual, &raw, 1), Route::Host));
            let old = crate::input::shell_key(&Key::Character(logical.into()), Some(typed), mods);
            if let Some(old) = old {
                kb.editor(&mut actual, old.clone(), 1);
                reference.key(old);
            }
        }
        assert_eq!(actual.input().0.as_bytes(), reference.input().0.as_bytes());
    }

    #[test]
    fn trial_timeout_and_focus_loss_restore_input_without_typing_into_the_draft() {
        let mut kb = Keyboard::default();
        let mut shell = root();
        kb.paste(&mut shell, "keymap test french\n", 1);
        assert_eq!(kb.layout(2), Layout::French);
        assert!(kb.tick(kb.deadline().unwrap()));
        assert_eq!(kb.saved(), Layout::System);
        assert!(screen(&mut kb, &shell, 20_000).contains("timeout"));
        kb.paste(&mut shell, "keymap test german\n", 20_001);
        kb.route(&mut shell, &stroke("Enter", "Enter"), 20_002);
        assert_eq!(kb.saved(), Layout::German);
        kb.paste(&mut shell, "keyscan\n", 20_003);
        kb.dismiss();
        assert!(!kb.exclusive(20_004));
        assert_eq!(shell.input().0, "");
    }
}
