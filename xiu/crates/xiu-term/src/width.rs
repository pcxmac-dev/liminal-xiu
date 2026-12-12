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
//!
//! **glibc's own cases** ([`glibc_override`], the 0.23.1 verify's question 8 (a), review m5): on Linux and WSL tabs a
//! small table gives glibc's width where glibc decides a character on purpose and `unicode-width` answers otherwise.
//! Measured 2026-12-07 against glibc 2.39's `wcwidth` in C.UTF-8 (every code point; the planning logs'
//! `T10-0.23.1/glibc-widths.log`): 231 code points differ, and these 16 are glibc's own rules (its `utf8_gen.py`):
//! - U+00AD SOFT HYPHEN: 1 (glibc keeps it visible), 0 in `unicode-width`;
//! - U+3164 HANGUL FILLER: 2 (a wide letter), and U+FFA0 HALFWIDTH HANGUL FILLER: 1; `unicode-width` gives both 0 as
//!   default ignorables;
//! - the prepended concatenation marks U+0605, U+070F, U+0890, U+0891 and U+08E2: 1 (glibc's rule for them), 0;
//! - U+3248 to U+324F, circled numbers on black squares: 2 (glibc takes these ambiguous ones as wide), 1.
//!
//! Left to `unicode-width` (C3 compares against the system's `wcwidth` later): Unicode 16's new wide symbols that glibc
//! 2.39 (Unicode 15) does not have yet (124: U+2630 to U+2637, U+268A to U+268F, U+1D300 to U+1D376); marks and
//! signs that join a grapheme, 0 here and 1 or 2 in glibc (68, U+09BE, U+302E and U+16FF0 among them); 21 that
//! glibc gives 0 and `unicode-width` 1: the marks U+2D7F and U+1171E, and the format controls U+FFF9 to U+FFFB and
//! U+13430 to U+1343F; U+17A4 and U+17D8 (1 in glibc, 2 here).
//! Inbox ConPTY tabs keep conhost's count.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// glibc's width where glibc decides a character on purpose and `unicode-width` answers otherwise (the module's list).
/// Linux and WSL tabs only, before `unicode-width` is asked; `None` for every other character.
#[inline]
pub fn glibc_override(c: char) -> Option<usize> {
    match c as u32 {
        0x00AD | 0x0605 | 0x070F | 0x0890 | 0x0891 | 0x08E2 | 0xFFA0 => Some(1),
        0x3164 | 0x3248..=0x324F => Some(2),
        _ => None,
    }
}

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
    /// Columns occupied by one extended grapheme in DEC mode 2027. Keep the profile's scalar
    /// overrides, and measure sequences together (emoji presentation, ZWJ, Hangul and flags).
    /// An isolated zero-width grapheme occupies one cell, as in the shell's text layout.
    pub fn cluster_width(self, grapheme: &str) -> usize {
        let mut chars = grapheme.chars();
        if let Some(base) = chars.next()
            && chars.next().is_none()
        {
            return self.width(base).max(1);
        }
        // An explicit text presentation of a pictograph is narrow even in a wide-ambiguous
        // profile. UAX #29's GB11 identifies Extended_Pictographic using the same Unicode tables
        // as the print path. An unrelated ideograph followed by VS15 retains its normal width.
        if let Some((before, after)) = grapheme.split_once('\u{fe0e}')
            && !after.contains('\u{200d}')
            && let Some(base) = before.chars().next_back()
        {
            let mut probe = String::from(base);
            probe.push_str("\u{200d}🙂");
            if probe.graphemes(true).nth(1).is_none() {
                return 1;
            }
        }
        let width = match self {
            Self::Program {
                ambiguous_wide: true,
            } => grapheme.width_cjk(),
            _ => grapheme.width(),
        };
        width.clamp(1, 2)
    }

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
                // then glibc's own cases, as the program measures them (question 8 (a))
                if let Some(w) = glibc_override(c) {
                    return w;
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

    /// Question 8 (a): on Linux and WSL tabs glibc's own cases win over `unicode-width` (glibc 2.39's `wcwidth`,
    /// measured 2026-12-07), with either ambiguous setting; inbox ConPTY tabs keep conhost's count.
    #[test]
    fn glibc_overrides_on_linux_tabs() {
        let cases = [
            ('\u{00AD}', 1),
            ('\u{3164}', 2),
            ('\u{FFA0}', 1),
            ('\u{0605}', 1),
            ('\u{070F}', 1),
            ('\u{0890}', 1),
            ('\u{0891}', 1),
            ('\u{08E2}', 1),
        ];
        for (c, w) in cases {
            assert_eq!(NARROW.width(c), w, "U+{:04X}", c as u32);
            assert_eq!(WIDE.width(c), w, "U+{:04X} wide", c as u32);
        }
        // every code point of U+3248 to U+324F, its middle included (the 0.23.1 verify's not-blocking 1)
        for cp in 0x3248..=0x324F {
            let c = char::from_u32(cp).unwrap();
            assert_eq!(NARROW.width(c), 2, "U+{cp:04X}");
            assert_eq!(WIDE.width(c), 2, "U+{cp:04X} wide");
        }
        // their neighbours, and what glibc 2.39 lacks of Unicode 16, still follow unicode-width
        assert_eq!(NARROW.width('\u{3163}'), 2);
        assert_eq!(NARROW.width('\u{3247}'), 2);
        assert_eq!(NARROW.width('\u{0604}'), 1);
        assert_eq!(NARROW.width('\u{2630}'), 2);
        assert_eq!(NARROW.width('\u{0301}'), 0);
        // inbox ConPTY tabs: conhost's count, untouched
        assert_eq!(Widths::Conhost.width('\u{00AD}'), 1);
        assert_eq!(Widths::Conhost.width('\u{3164}'), 1);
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

    #[test]
    fn vs15_narrows_pictographs_in_either_width_profile() {
        for widths in [NARROW, WIDE, Widths::Conhost] {
            assert_eq!(widths.cluster_width("⌚︎"), 1);
            assert_eq!(widths.cluster_width("🈚︎"), 1);
            assert_eq!(widths.cluster_width("修︎"), 2);
        }
    }
}
