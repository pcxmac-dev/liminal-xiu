//! A recording's two forms (design §16.1's golden streams):
//!
//! - exact: one JSON object a line, `{"t":12.345,"k":"o","d":"..."}`, the bytes in `d` one character each (printable
//!   ASCII as itself, every other byte as `\u00XX`), so a recording is valid JSON and gives back every byte;
//! - readable: the bytes with escapes shown (`\e[?1049h`), a new line after each line feed, valid UTF-8 kept as
//!   its characters, for reading and for searching before anything is committed.

/// `bytes` as a JSON string's contents, one character per byte.
pub fn json_bytes(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\\\"),
            0x20..=0x7e => s.push(b as char),
            _ => s.push_str(&format!("\\u{b:04x}")),
        }
    }
    s
}

/// A JSON string's contents for text (a note, a name).
pub fn json_text(text: &str) -> String {
    let mut s = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => s.push_str(&format!("\\u{:04x}", c as u32)),
            c => s.push(c),
        }
    }
    s
}

/// Reads [`json_bytes`]'s form back: the tests' round trip now, a golden stream's replay with the emulator (0.23.1).
#[cfg(test)]
pub fn bytes_from_json(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                '"' => out.push(b'"'),
                '\\' => out.push(b'\\'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(u8::try_from(u32::from_str_radix(&hex, 16).ok()?).ok()?);
                }
                _ => return None,
            },
            c if c.is_ascii() => out.push(c as u8),
            _ => return None,
        }
    }
    Some(out)
}

/// The readable form of `bytes`: ESC as `\e`, other controls as `\r`, `\n`, `\t`, `\a`, `\b` or `\xNN`, a
/// backslash doubled, a new line after each `\n`; valid UTF-8 as its characters, other bytes as `\xNN`.
pub fn readable(bytes: &[u8]) -> String {
    let mut s = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            0x1b => s.push_str("\\e"),
            b'\r' => s.push_str("\\r"),
            b'\n' => s.push_str("\\n\n"),
            b'\t' => s.push_str("\\t"),
            0x07 => s.push_str("\\a"),
            0x08 => s.push_str("\\b"),
            b'\\' => s.push_str("\\\\"),
            0x20..=0x7e => s.push(b as char),
            0x80..=0xff => {
                let len = match b {
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf4 => 4,
                    _ => 0,
                };
                if let Some(Ok(text)) = (len > 0)
                    .then(|| bytes.get(i..i + len))
                    .flatten()
                    .map(std::str::from_utf8)
                {
                    s.push_str(text);
                    i += len;
                    continue;
                }
                s.push_str(&format!("\\x{b:02x}"));
            }
            _ => s.push_str(&format!("\\x{b:02x}")),
        }
        i += 1;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_value_round_trips_through_the_exact_form() {
        let all: Vec<u8> = (0..=255).collect();
        let s = json_bytes(&all);
        assert!(s.is_ascii());
        assert_eq!(bytes_from_json(&s).unwrap(), all);
    }

    #[test]
    fn the_readable_form_shows_escapes_and_keeps_utf8() {
        assert_eq!(readable(b"\x1b[?1049h\x1b]0;t\x07"), "\\e[?1049h\\e]0;t\\a");
        assert_eq!(readable(b"a\r\nb"), "a\\r\\n\nb");
        assert_eq!(readable("漢😀".as_bytes()), "漢😀");
        assert_eq!(
            readable(&[0xe6, 0xbc, b'x', 0xff, 0x00, b'\\']),
            "\\xe6\\xbcx\\xff\\x00\\\\"
        );
    }

    #[test]
    fn notes_are_valid_json_text() {
        assert_eq!(json_text("a\"b\\c\u{1b}é"), "a\\\"b\\\\c\\u001bé");
    }
}
