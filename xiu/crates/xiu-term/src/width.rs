//! How many columns a character takes (design §5.3), per kind of tab.
//!
//! - **Linux and WSL tabs** count as the program counts, glibc's wcwidth as zsh, readline and vim see it:
//!   `unicode-width` per character; 0 joins the cell before, 2 is wide, 1 otherwise. East Asian Ambiguous characters
//!   are narrow unless the profile makes them wide (D8).
//! - **Inbox ConPTY tabs** count as conhost does (C1, design-4.5 answer 4): per code point, and a zero-width
//!   character still takes a cell.
//!
//! **Plane 16's private use area is pinned** (objects' design §15, 1.5): one column, two only with the profile's wide
//! setting. Placement will count a placeholder as its cell's columns, so the range's width can never follow a table
//! that changes (an icon font's, say). C1's addendum measured one column there under both ConPTYs.

use unicode_width::UnicodeWidthChar;

/// Who decides a width in this tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Widths {
    /// As the program counts (Linux, WSL): zero-width characters join the cell before them.
    Program {
        /// East Asian Ambiguous characters (and plane 16) take two columns: a profile's CJK setting (D8).
        ambiguous_wide: bool,
    },
    /// As inbox conhost counts: per code point, a zero-width character one cell, ambiguous narrow.
    Conhost,
}

impl Default for Widths {
    fn default() -> Self {
        Widths::Program {
            ambiguous_wide: false,
        }
    }
}

/// Plane 16's private use area: U+100000 to U+10FFFD.
pub fn is_plane16_private(c: char) -> bool {
    matches!(c as u32, 0x10_0000..=0x10_FFFD)
}

fn is_regional_indicator(c: char) -> bool {
    matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

impl Widths {
    /// The columns `c` takes: 0 (it joins the cell before), 1 or 2. `c` is never a control: those are executed.
    #[inline]
    pub fn width(self, c: char) -> usize {
        if (c as u32) < 0x7F {
            return 1;
        }
        match self {
            Widths::Program { ambiguous_wide } => {
                // pinned before any table is asked (1.5)
                if is_plane16_private(c) {
                    return if ambiguous_wide { 2 } else { 1 };
                }
                let w = if ambiguous_wide {
                    c.width_cjk()
                } else {
                    c.width()
                };
                w.unwrap_or(0).min(2)
            }
            Widths::Conhost => {
                if is_plane16_private(c) {
                    return 1;
                }
                // conhost: a flag's two indicators are two wide cells each (C1: a flag 4 columns)
                if is_regional_indicator(c) {
                    return 2;
                }
                c.width().unwrap_or(1).clamp(1, 2)
            }
        }
    }

    /// Whether zero-width characters join the cell before (only when the program counts).
    pub fn joins_zero_width(self) -> bool {
        matches!(self, Widths::Program { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NARROW: Widths = Widths::Program {
        ambiguous_wide: false,
    };
    const WIDE: Widths = Widths::Program {
        ambiguous_wide: true,
    };

    /// Objects' design §15, 1.5: SF Symbols' reported start, the proposed range's two ends, kitty's placeholder.
    #[test]
    fn plane16_is_pinned_one_column_and_two_with_the_wide_setting() {
        for cp in [0x10_0000, 0x10_B000, 0x10_E1FF, 0x10_EEEE] {
            let c = char::from_u32(cp).unwrap();
            assert_eq!(NARROW.width(c), 1, "U+{cp:X}");
            assert_eq!(WIDE.width(c), 2, "U+{cp:X} wide");
            assert_eq!(Widths::Conhost.width(c), 1, "U+{cp:X} conhost");
        }
    }

    #[test]
    fn program_widths_as_glibc_counts() {
        assert_eq!(NARROW.width('a'), 1);
        assert_eq!(NARROW.width('修'), 2);
        assert_eq!(NARROW.width('\u{0301}'), 0);
        assert_eq!(NARROW.width('\u{200D}'), 0);
        assert_eq!(NARROW.width('\u{FE0F}'), 0);
        assert_eq!(NARROW.width('👩'), 2);
        assert_eq!(NARROW.width('±'), 1);
        assert_eq!(WIDE.width('±'), 2);
        assert_eq!(NARROW.width('│'), 1);
    }

    /// C1 (design-4.5 answer 4, and cmd's widths in the addendum): conhost's count per code point.
    #[test]
    fn conhost_widths_as_c1_measured() {
        let w = |s: &str| s.chars().map(|c| Widths::Conhost.width(c)).sum::<usize>();
        assert_eq!(w("修"), 2);
        assert_eq!(w("😀"), 2);
        assert_eq!(w("👍🏽"), 4); // a skin tone
        assert_eq!(w("👨\u{200D}👩\u{200D}👧"), 8); // the family
        assert_eq!(w("🇺🇸"), 4); // a flag
        assert_eq!(w("e\u{0301}"), 2);
        assert_eq!(w("⚠\u{FE0F}"), 2);
        assert_eq!(w("\u{200B}"), 1);
        assert_eq!(w("│Ω"), 2);
        assert_eq!(w("ｱ"), 1); // halfwidth kana
        assert_eq!(w("Ａ"), 2); // fullwidth A
        assert_eq!(w("한"), 2);
    }
}
