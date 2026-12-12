//! Physical keyboard input from the current session owner, independent of the
//! window toolkit. The PTY, picker and built-in scanner share the same encoder.

use std::collections::HashMap;

use crate::{
    Term,
    input::{InputModes, Key, KeyInput, Keypad, Mods, Named, encode_key},
    keyboard::ScanEvent,
    layout::{Composer, Layout, LayoutMods, LayoutResult},
};

/// W3C physical code and the host's logical key and text for this edge.
/// Leave unavailable scan codes, OS text and lock states as None.
#[derive(Clone, Copy, Default, Debug)]
pub struct RawKey<'a> {
    pub code: &'a str,
    pub scan: Option<u32>,
    pub logical: &'a str,
    pub text: Option<&'a str>,
    pub pressed: bool,
    pub repeat: bool,
    pub mods: Mods,
    pub super_key: bool,
    pub caps: bool,
    pub altgr: bool,
    pub numlock: Option<bool>,
}

#[derive(Debug)]
pub struct ResolvedKey {
    pub mapped: LayoutResult,
    pub mods: LayoutMods,
    pub scan: ScanEvent,
}

#[derive(Default, Debug)]
pub(crate) struct KeyState {
    composer: Composer,
    held: HashMap<String, String>,
}

fn term_named(key: &str) -> Option<Named> {
    Some(match key {
        "Enter" => Named::Enter,
        "Escape" => Named::Escape,
        "Tab" => Named::Tab,
        "Backspace" => Named::Backspace,
        "Delete" => Named::Delete,
        "Insert" => Named::Insert,
        "ArrowUp" => Named::Up,
        "ArrowDown" => Named::Down,
        "ArrowLeft" => Named::Left,
        "ArrowRight" => Named::Right,
        "Home" => Named::Home,
        "End" => Named::End,
        "PageUp" => Named::PageUp,
        "PageDown" => Named::PageDown,
        s => Named::F(
            s.strip_prefix('F')?
                .parse::<u8>()
                .ok()
                .filter(|n| (1..=12).contains(n))?,
        ),
    })
}

fn keypad(code: &str) -> Option<Keypad> {
    Some(match code.strip_prefix("Numpad")? {
        "Decimal" => Keypad::Decimal,
        "Add" => Keypad::Plus,
        "Subtract" => Keypad::Minus,
        "Multiply" => Keypad::Multiply,
        "Divide" => Keypad::Divide,
        "Enter" => Keypad::Enter,
        "Equal" => Keypad::Equal,
        digit if digit.len() == 1 => Keypad::Digit(digit.parse().ok()?),
        _ => return None,
    })
}

impl RawKey<'_> {
    fn host_text(&self) -> Option<&str> {
        self.text
            .filter(|s| !s.is_empty())
            .or_else(|| match self.logical {
                "Space" => Some(" "),
                s if s.chars().count() == 1 => Some(s),
                _ => None,
            })
    }

    fn bytes(&self, mapped: &LayoutResult, mods: LayoutMods, modes: InputModes) -> Vec<u8> {
        if !self.pressed || matches!(mapped, LayoutResult::Dead(_) | LayoutResult::Empty) {
            return vec![];
        }
        let named = term_named(self.logical);
        let physical = self
            .code
            .strip_prefix("Key")
            .filter(|s| s.len() == 1)
            .and_then(|s| s.chars().next())
            .filter(|_| matches!(mapped, LayoutResult::System) && !self.logical.is_ascii());
        let encode = |key| {
            encode_key(
                &KeyInput {
                    key,
                    mods: self.mods,
                    altgr: mods.altgr,
                    physical,
                    numlock: self.numlock.unwrap_or(
                        (named.is_none() && self.logical != "Clear") || self.logical == "Enter",
                    ),
                },
                &modes,
            )
            .unwrap_or_default()
        };
        let text = match mapped {
            LayoutResult::Text(s) => s.as_str(),
            LayoutResult::System => {
                if let Some(pad) = keypad(self.code) {
                    return encode(Key::Keypad(pad));
                }
                if let Some(named) = named {
                    return encode(Key::Named(named));
                }
                let Some(s) = self.host_text() else {
                    return vec![];
                };
                if self.mods.ctrl && !mods.altgr && s.chars().all(char::is_control) {
                    // Some backends supply ETX as text for Ctrl+C, while the
                    // existing terminal encoder wants the logical letter.
                    match self.logical {
                        "Space" => " ",
                        logical if logical.chars().count() == 1 => logical,
                        _ => return s.as_bytes().to_owned(),
                    }
                } else {
                    s
                }
            }
            LayoutResult::Dead(_) | LayoutResult::Empty => unreachable!(),
        };
        text.chars().flat_map(|c| encode(Key::Char(c))).collect()
    }

    fn modifiers(&self, mods: LayoutMods) -> String {
        [
            ("Shift", mods.shift),
            ("Ctrl", self.mods.ctrl),
            ("Alt", self.mods.alt),
            ("Super", self.super_key),
            ("AltGr", mods.altgr),
            ("CapsLock", mods.caps),
            ("NumLock", self.numlock == Some(true)),
        ]
        .into_iter()
        .filter_map(|(name, held)| held.then_some(name))
        .collect::<Vec<_>>()
        .join("+")
    }
}

impl Term {
    /// Resolve exactly once per edge. Host-owned pages inspect the result; a
    /// PTY owner normally uses pty_key to also route it.
    pub fn resolve_key(&mut self, now_ms: u64, key: &RawKey<'_>) -> ResolvedKey {
        let layout = self.keyboard_layout(now_ms);
        let modes = self.input_modes();
        let state = &mut self.core.keyboard.keys;
        let mods = LayoutMods {
            shift: key.mods.shift,
            caps: key.caps,
            altgr: key.altgr && (layout == Layout::System || layout.supports_altgr()),
        };
        let mapped = if key.pressed {
            state.composer.press(layout, key.code, mods)
        } else {
            LayoutResult::System
        };
        let mut result = match &mapped {
            LayoutResult::Text(s) => s.clone(),
            LayoutResult::Dead(c) => format!("dead {c}"),
            LayoutResult::Empty => "none".into(),
            LayoutResult::System => key.host_text().unwrap_or(key.logical).to_owned(),
        };
        if key.pressed {
            // Store at most a keyboard's worth even if an input driver misses up edges.
            if state.held.len() < 256 || state.held.contains_key(key.code) {
                state.held.insert(key.code.to_owned(), result.clone());
            }
        } else if let Some(previous) = state.held.remove(key.code) {
            result = previous;
        }
        let scan = ScanEvent {
            pressed: key.pressed,
            repeat: key.repeat,
            physical: key.code.into(),
            scancode: key.scan,
            result,
            bytes: key.bytes(&mapped, mods, modes),
            modifiers: key.modifiers(mods),
            binding: None,
        };
        ResolvedKey { mapped, mods, scan }
    }

    /// Normal bytes for the PTY writer. During scan/test the record is in
    /// take_replies, and the regular input stream receives zero bytes.
    pub fn pty_key(&mut self, now_ms: u64, key: &RawKey<'_>) -> Vec<u8> {
        if !self.core.keyboard.owner {
            return vec![];
        }
        let scan = self.resolve_key(now_ms, key).scan;
        if self.keyboard_input(now_ms, &scan) {
            vec![]
        } else {
            scan.bytes
        }
    }
}
