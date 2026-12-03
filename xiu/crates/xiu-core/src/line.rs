//! The line being typed at the shell's prompt, and the lines typed before it.
//!
//! [`LineEditor`] holds UTF-8 text and a cursor that always stands at a grapheme boundary: Left,
//! Right, Backspace and Delete move over or remove a whole grapheme (修, "e" with its accent, a
//! flag), never a byte or half of one. [`History`] gives the lines entered before with Up and
//! Down, and keeps the line being typed while they are looked through.

use std::collections::VecDeque;

use unicode_segmentation::UnicodeSegmentation;

/// The line at the prompt and where its cursor is (a byte offset at a grapheme boundary).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineEditor {
    text: String,
    cursor: usize,
}

impl LineEditor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The cursor's byte offset in [`text`](Self::text).
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Types `typed` at the cursor, leaving the cursor after it. Control characters (a tab, a
    /// line break, what Ctrl with a letter gives) are dropped: the line holds only what is shown.
    pub fn insert(&mut self, typed: &str) {
        let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        self.text.insert_str(self.cursor, &clean);
        // what was typed may join the grapheme after it (a combining mark, a joiner): the cursor
        // goes to the end of the grapheme it lands in, never inside one
        self.cursor = self.boundary_at_or_after(self.cursor + clean.len());
    }

    /// Removes the grapheme before the cursor.
    pub fn backspace(&mut self) -> bool {
        match self.previous_boundary() {
            Some(start) => {
                self.text.replace_range(start..self.cursor, "");
                self.cursor = start;
                true
            }
            None => false,
        }
    }

    /// Removes the grapheme after the cursor.
    pub fn delete(&mut self) -> bool {
        match self.next_boundary() {
            Some(end) => {
                self.text.replace_range(self.cursor..end, "");
                true
            }
            None => false,
        }
    }

    pub fn left(&mut self) -> bool {
        match self.previous_boundary() {
            Some(start) => {
                self.cursor = start;
                true
            }
            None => false,
        }
    }

    pub fn right(&mut self) -> bool {
        match self.next_boundary() {
            Some(end) => {
                self.cursor = end;
                true
            }
            None => false,
        }
    }

    pub fn home(&mut self) -> bool {
        let moved = self.cursor != 0;
        self.cursor = 0;
        moved
    }

    pub fn end(&mut self) -> bool {
        let moved = self.cursor != self.text.len();
        self.cursor = self.text.len();
        moved
    }

    /// Replaces the line, the cursor at its end (a line from the history).
    pub fn set(&mut self, text: &str) {
        self.text = text.to_string();
        self.cursor = self.text.len();
    }

    /// The line as entered, leaving the editor empty.
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    fn previous_boundary(&self) -> Option<usize> {
        self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map(|(i, _)| i)
    }

    fn next_boundary(&self) -> Option<usize> {
        self.text[self.cursor..]
            .graphemes(true)
            .next()
            .map(|g| self.cursor + g.len())
    }

    fn boundary_at_or_after(&self, at: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|&i| i >= at)
            .unwrap_or(self.text.len())
    }
}

/// The most lines the history keeps; the oldest goes first.
pub const HISTORY_LINES: usize = 1000;

/// The lines entered before, oldest first, and where Up and Down are among them.
#[derive(Clone, Debug, Default)]
pub struct History {
    lines: VecDeque<String>,
    /// The line shown from the history (none: the line being typed).
    at: Option<usize>,
    /// The line being typed when Up was first pressed, given back by Down past the newest.
    draft: String,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn lines(&self) -> &VecDeque<String> {
        &self.lines
    }

    /// Keeps an entered line (not a blank one, nor the same line twice in a row) and goes back to
    /// the line being typed.
    pub fn push(&mut self, line: &str) {
        self.at = None;
        self.draft.clear();
        if line.trim().is_empty() || self.lines.back().is_some_and(|l| l == line) {
            return;
        }
        if self.lines.len() == HISTORY_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line.to_string());
    }

    /// The line before the one shown (Up), given the line being typed now; None at the oldest.
    pub fn up(&mut self, current: &str) -> Option<&str> {
        let at = match self.at {
            None if self.lines.is_empty() => return None,
            None => {
                self.draft = current.to_string();
                self.lines.len() - 1
            }
            Some(0) => return None,
            Some(i) => i - 1,
        };
        self.at = Some(at);
        Some(&self.lines[at])
    }

    /// The line after the one shown (Down): the next newer one, or past the newest the line that
    /// was being typed; None when the line being typed is shown already.
    pub fn down(&mut self) -> Option<&str> {
        let at = self.at?;
        if at + 1 < self.lines.len() {
            self.at = Some(at + 1);
            Some(&self.lines[at + 1])
        } else {
            self.at = None;
            Some(&self.draft)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> LineEditor {
        let mut e = LineEditor::new();
        e.insert(text);
        e
    }

    #[test]
    fn typing_inserts_at_the_cursor() {
        let mut e = typed("hllo");
        e.home();
        e.right();
        e.insert("e");
        assert_eq!(e.text(), "hello");
        assert_eq!(e.cursor(), 2);
        e.end();
        e.insert(" 修");
        assert_eq!(e.text(), "hello 修");
        assert_eq!(e.cursor(), "hello 修".len());
    }

    #[test]
    fn backspace_and_delete_remove_a_whole_cjk_character() {
        let mut e = typed("a修b");
        e.left();
        assert!(e.backspace());
        assert_eq!(e.text(), "ab");
        assert_eq!(e.cursor(), 1);
        let mut e = typed("a修b");
        e.home();
        e.right();
        assert!(e.delete());
        assert_eq!(e.text(), "ab");
        // nothing before the start or after the end
        e.home();
        assert!(!e.backspace());
        e.end();
        assert!(!e.delete());
    }

    #[test]
    fn left_and_right_step_over_graphemes_not_bytes() {
        let mut e = typed("修e\u{301}🇯🇵");
        let ends: Vec<usize> = std::iter::from_fn(|| e.left().then(|| e.cursor())).collect();
        // from the end: before the flag (8 bytes), before é (3 bytes), before 修 (3 bytes)
        assert_eq!(ends, vec![6, 3, 0]);
        let starts: Vec<usize> = std::iter::from_fn(|| e.right().then(|| e.cursor())).collect();
        assert_eq!(starts, vec![3, 6, 14]);
        assert!(!e.right());
    }

    #[test]
    fn home_and_end_go_to_the_line_s_ends() {
        let mut e = typed("abc");
        assert!(e.home());
        assert_eq!(e.cursor(), 0);
        assert!(!e.home());
        assert!(e.end());
        assert_eq!(e.cursor(), 3);
        assert!(!e.end());
    }

    #[test]
    fn control_characters_are_never_typed() {
        let e = typed("a\tb\u{3}c\r\n");
        assert_eq!(e.text(), "abc");
        let mut e = typed("x");
        e.insert("\u{8}");
        assert_eq!(e.text(), "x");
    }

    #[test]
    fn a_combining_mark_typed_joins_the_character_before_it() {
        let mut e = typed("ex");
        e.home();
        e.right();
        e.insert("\u{301}");
        assert_eq!(e.text(), "e\u{301}x");
        assert_eq!(e.cursor(), 3);
        // one Backspace removes e with its accent
        assert!(e.backspace());
        assert_eq!(e.text(), "x");
    }

    #[test]
    fn the_cursor_never_lands_inside_a_grapheme() {
        // a joiner typed between two emoji makes them one grapheme: the cursor goes to its end
        let mut e = typed("👨👩");
        e.left();
        e.insert("\u{200D}");
        assert_eq!(e.text(), "👨\u{200D}👩");
        assert_eq!(e.cursor(), e.text().len());
    }

    #[test]
    fn take_gives_the_line_and_empties_the_editor() {
        let mut e = typed("echo 修");
        assert_eq!(e.take(), "echo 修");
        assert_eq!(e.text(), "");
        assert_eq!(e.cursor(), 0);
    }

    #[test]
    fn up_and_down_walk_the_history_and_keep_the_draft() {
        let mut h = History::new();
        assert_eq!(h.up("x"), None);
        h.push("one");
        h.push("two");
        assert_eq!(h.up("draft"), Some("two"));
        assert_eq!(h.up("ignored"), Some("one"));
        assert_eq!(h.up("ignored"), None);
        assert_eq!(h.down(), Some("two"));
        assert_eq!(h.down(), Some("draft"));
        assert_eq!(h.down(), None);
    }

    #[test]
    fn blank_and_repeated_lines_are_not_kept() {
        let mut h = History::new();
        h.push("  ");
        h.push("a");
        h.push("a");
        h.push("b");
        h.push("a");
        assert_eq!(*h.lines(), ["a", "b", "a"]);
    }

    #[test]
    fn the_history_keeps_the_newest_lines() {
        let mut h = History::new();
        for i in 0..HISTORY_LINES + 5 {
            h.push(&i.to_string());
        }
        assert_eq!(h.lines().len(), HISTORY_LINES);
        assert_eq!(h.lines()[0], "5");
    }
}
