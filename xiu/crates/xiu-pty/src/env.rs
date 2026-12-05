//! What the child's environment holds (design §4.3), built without I/O so it is tested with a fake source:
//!
//! - first removed: other terminals' marks, which would mislead programs, and an outer Xiu's address;
//! - then added: `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=liminal-xiu`, its version, and the
//!   window's command address and the tab's id when there are any (from 0.23.3);
//! - on Windows, written as `CreateProcessW` wants it with `CREATE_UNICODE_ENVIRONMENT`: `NAME=value` strings in
//!   UTF-16, sorted by name without regard to case, each name once, each string ended by a NUL and the block by a
//!   second one.
//!
//! The values are never logged (§15): only their count is.

/// Other terminals' marks and an outer Xiu's, removed before anything is added (§4.3). A name ending in `*` is a
/// prefix.
pub const REMOVED: &[&str] = &[
    "WT_SESSION",
    "WT_PROFILE_ID",
    "TERM_PROGRAM*",
    "VTE_VERSION",
    "KITTY_*",
    "ALACRITTY_*",
    "WEZTERM_*",
    "TMUX",
    "TMUX_PANE",
    "STY",
    "COLUMNS",
    "LINES",
    "DESKTOP_STARTUP_ID",
    "XDG_ACTIVATION_TOKEN",
    "XIU_SOCKET",
    "XIU_TAB",
];

/// What Xiu adds of its own.
#[derive(Clone, Debug, Default)]
pub struct Additions {
    /// Xiu's version, for `TERM_PROGRAM_VERSION`.
    pub version: String,
    /// The window's command address (`XIU_SOCKET`, always absolute), from 0.23.3.
    pub socket: Option<String>,
    /// The tab's id (`XIU_TAB`: 64 random bits, never reused), from 0.23.3.
    pub tab: Option<String>,
}

/// Whether `name` is one of [`REMOVED`] (without regard to case on Windows, where names are not case-sensitive).
pub fn is_removed(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    REMOVED.iter().any(|r| match r.strip_suffix('*') {
        Some(prefix) => upper.starts_with(prefix),
        None => upper == *r,
    })
}

/// The child's variables: `source` without [`REMOVED`], then Xiu's own, each name once (a later one replacing an
/// earlier of the same name, without regard to case), sorted as Windows sorts an environment block. Pairs whose name
/// is empty or holds `=` after its first character are dropped (a block cannot carry them); the `=C:` kind of
/// per-drive folder, whose name starts with `=`, is kept.
pub fn child_vars(source: &[(String, String)], add: &Additions) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = Vec::new();
    let mut put = |name: &str, value: &str| {
        if name.is_empty()
            || after_first(name).contains('=')
            || name.contains('\0')
            || value.contains('\0')
        {
            return;
        }
        let key = fold_units(name);
        match vars.iter_mut().find(|(n, _)| fold_units(n) == key) {
            Some(slot) => *slot = (name.to_owned(), value.to_owned()),
            None => vars.push((name.to_owned(), value.to_owned())),
        }
    };
    for (name, value) in source {
        if !is_removed(name) {
            put(name, value);
        }
    }
    put("TERM", "xterm-256color");
    put("COLORTERM", "truecolor");
    put("TERM_PROGRAM", "liminal-xiu");
    put("TERM_PROGRAM_VERSION", &add.version);
    if let Some(socket) = &add.socket {
        put("XIU_SOCKET", socket);
    }
    if let Some(tab) = &add.tab {
        put("XIU_TAB", tab);
    }
    vars.sort_by_cached_key(|(name, _)| fold_units(name));
    vars
}

/// The block `CreateProcessW` takes with `CREATE_UNICODE_ENVIRONMENT`: each `NAME=value` in UTF-16 ended by a NUL,
/// and one more NUL at the end (two at the end of an empty block, as Windows asks).
pub fn windows_block(vars: &[(String, String)]) -> Vec<u16> {
    let mut block = Vec::new();
    for (name, value) in vars {
        block.extend(name.encode_utf16());
        block.push(u16::from(b'='));
        block.extend(value.encode_utf16());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// Reads a block as `CreateEnvironmentBlock` returns it (the same form) back into pairs. Strings without `=` past
/// their first character are skipped.
pub fn parse_windows_block(block: &[u16]) -> Vec<(String, String)> {
    block
        .split(|&u| u == 0)
        .take_while(|s| !s.is_empty())
        .filter_map(|s| {
            let text = String::from_utf16_lossy(s);
            let first = text.len() - after_first(&text).len();
            let at = after_first(&text).find('=')? + first;
            Some((text[..at].to_owned(), text[at + 1..].to_owned()))
        })
        .collect()
}

/// `text` after its first character (a name may start with `=`, as the per-drive folders' do).
fn after_first(text: &str) -> &str {
    let mut chars = text.chars();
    chars.next();
    chars.as_str()
}

/// A name as Windows compares names: its UTF-16 units upper-cased one by one ("sorted alphabetically by name, case
/// insensitive, Unicode order, without regard to locale", CreateProcessW's page).
fn fold_units(name: &str) -> Vec<u16> {
    name.encode_utf16().map(upcase_unit).collect()
}

fn upcase_unit(u: u16) -> u16 {
    match char::from_u32(u32::from(u)) {
        Some(c) => {
            let mut up = c.to_uppercase();
            match (up.next(), up.next()) {
                (Some(one), None) if (one as u32) <= 0xFFFF => one as u16,
                _ => u,
            }
        }
        None => u, // a surrogate: compared as it is
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect()
    }

    fn add() -> Additions {
        Additions {
            version: "0.23.0".into(),
            socket: None,
            tab: None,
        }
    }

    #[test]
    fn other_terminals_marks_and_an_outer_xius_address_are_removed() {
        let source = pairs(&[
            ("Path", "C:\\Windows"),
            ("WT_SESSION", "x"),
            ("wt_profile_id", "x"),
            ("TERM_PROGRAM_VERSION", "9"),
            ("KITTY_WINDOW_ID", "1"),
            ("ALACRITTY_LOG", "x"),
            ("WEZTERM_PANE", "1"),
            ("TMUX", "x"),
            ("TMUX_PANE", "%1"),
            ("STY", "x"),
            ("COLUMNS", "80"),
            ("LINES", "24"),
            ("VTE_VERSION", "7"),
            ("DESKTOP_STARTUP_ID", "x"),
            ("XDG_ACTIVATION_TOKEN", "x"),
            ("XIU_SOCKET", "\\\\.\\pipe\\outer"),
            ("XIU_TAB", "outer"),
            ("TERMINAL_EMULATOR", "kept: not a mark of ours to remove"),
        ]);
        let vars = child_vars(&source, &add());
        let names: Vec<&str> = vars.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "COLORTERM",
                "Path",
                "TERM",
                // 'I' (0x49) before '_' (0x5F): Windows' order, not a human's
                "TERMINAL_EMULATOR",
                "TERM_PROGRAM",
                "TERM_PROGRAM_VERSION"
            ]
        );
        assert!(!vars.iter().any(|(_, v)| v.contains("outer")));
        assert!(vars.contains(&("TERM_PROGRAM_VERSION".into(), "0.23.0".into())));
    }

    #[test]
    fn xius_own_values_win_and_each_name_is_kept_once_without_regard_to_case() {
        let source = pairs(&[
            ("term", "dumb"),
            ("ColorTerm", "no"),
            ("path", "a"),
            ("PATH", "b"),
        ]);
        let vars = child_vars(&source, &add());
        assert!(vars.contains(&("TERM".into(), "xterm-256color".into())));
        assert!(vars.contains(&("COLORTERM".into(), "truecolor".into())));
        let paths: Vec<_> = vars
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("path"))
            .collect();
        assert_eq!(paths, [&("PATH".to_string(), "b".to_string())]);
    }

    #[test]
    fn the_block_is_sorted_without_regard_to_case_with_the_drive_folders_first() {
        let source = pairs(&[
            ("b", "1"),
            ("A", "2"),
            ("=C:", "C:\\x"),
            ("_u", "3"),
            ("Z", "4"),
        ]);
        let vars = child_vars(&source, &add());
        let names: Vec<&str> = vars.iter().map(|(n, _)| n.as_str()).collect();
        // '=' (0x3D) before letters; '_' (0x5F) after 'Z' (0x5A) once both are upper-cased
        assert_eq!(names[..3], ["=C:", "A", "b"]);
        assert_eq!(names[names.len() - 2..], ["Z", "_u"]);
    }

    #[test]
    fn the_new_address_and_tab_are_added_when_given() {
        let a = Additions {
            version: "0.23.0".into(),
            socket: Some("\\\\.\\pipe\\xiu-1".into()),
            tab: Some("00ff".into()),
        };
        let vars = child_vars(&pairs(&[("XIU_SOCKET", "old")]), &a);
        assert!(vars.contains(&("XIU_SOCKET".into(), "\\\\.\\pipe\\xiu-1".into())));
        assert!(vars.contains(&("XIU_TAB".into(), "00ff".into())));
    }

    #[test]
    fn a_block_is_utf16_with_a_nul_after_each_string_and_two_at_the_end() {
        let block = windows_block(&pairs(&[("A", "é"), ("B", "")]));
        let want: Vec<u16> = "A=é\0B=\0\0".encode_utf16().collect();
        assert_eq!(block, want);
        assert_eq!(windows_block(&[]), [0, 0]);
        assert_eq!(parse_windows_block(&block), pairs(&[("A", "é"), ("B", "")]));
    }

    #[test]
    fn names_a_block_cannot_carry_are_dropped() {
        let source = pairs(&[("", "x"), ("A=B", "x"), ("N", "a\0b"), ("é=", "x")]);
        let vars = child_vars(&source, &add());
        assert!(!vars.iter().any(|(_, v)| v == "x" || v.contains('\0')));
    }

    #[test]
    fn a_block_read_back_keeps_drive_folders_and_values_holding_equals() {
        let block: Vec<u16> = "=C:=C:\\w\0K=a=b\0\0".encode_utf16().collect();
        assert_eq!(
            parse_windows_block(&block),
            pairs(&[("=C:", "C:\\w"), ("K", "a=b")])
        );
    }
}
