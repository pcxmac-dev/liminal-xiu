//! What the child's environment holds (design §4.3), built without I/O so it is tested with a fake source:
//!
//! - only terminal, locale, identity, search path and timezone settings pass through (D61);
//! - then added: `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=liminal-xiu`, its version, and the
//!   window's command address and the tab's id when there are any (from 0.23.3);
//! - on Windows, written as `CreateProcessW` wants it with `CREATE_UNICODE_ENVIRONMENT`: `NAME=value` strings in
//!   UTF-16, sorted by name without regard to case, each name once, each string ended by a NUL and the block by a
//!   second one.
//!
//! The values are never logged (§15): only their count is.

use xiu_core::Deployment;

// Enumerate locale categories too, so a made-up LC_* name cannot smuggle
// credentials through. TERM and COLORTERM are always supplied by Xiu.
const COMMON: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "PATH",
    "TZ",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "LC_NUMERIC",
    "LC_TIME",
    "LC_COLLATE",
    "LC_MONETARY",
    "LC_MESSAGES",
    "LC_PAPER",
    "LC_NAME",
    "LC_ADDRESS",
    "LC_TELEPHONE",
    "LC_MEASUREMENT",
    "LC_IDENTIFICATION",
];

// Desktop ConPTY, PowerShell and wsl.exe need Windows system, executable
// search, profile and scratch directories. WSLENV can request arbitrary
// variable forwarding, so is deliberately absent.
const WINDOWS_DESKTOP: &[&str] = &[
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERPROFILE",
    "USERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "TEMP",
    "TMP",
    "PSMODULEPATH",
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

/// A variable's name or value as Windows holds it: UTF-16 units, kept exactly end to end (a value may hold an
/// unpaired surrogate, which no `String` can carry). Names are folded only to be compared.
pub type Wide = Vec<u16>;

/// `text` as UTF-16 units.
pub fn wide(text: &str) -> Wide {
    text.encode_utf16().collect()
}

const EQUALS: u16 = b'=' as u16;

/// Build a fresh, sorted Windows block from allowed names and Xiu's own marks.
pub fn child_vars(source: &[(Wide, Wide)], add: &Additions) -> Vec<(Wide, Wide)> {
    windows_vars(Deployment::current(), source, add)
}

/// Like child_vars, with the launch specification's deployment made explicit.
pub fn windows_vars(
    mode: Deployment,
    source: &[(Wide, Wide)],
    add: &Additions,
) -> Vec<(Wide, Wide)> {
    let mut vars: Vec<(Wide, Wide)> = Vec::new();
    let mut put = |name: &[u16], value: &[u16]| {
        if name.is_empty() || name[1..].contains(&EQUALS) || name.contains(&0) || value.contains(&0)
        {
            return;
        }
        let key = fold_units(name);
        match vars.iter_mut().find(|(n, _)| fold_units(n) == key) {
            Some(slot) => *slot = (name.to_vec(), value.to_vec()),
            None => vars.push((name.to_vec(), value.to_vec())),
        }
    };
    for (name, value) in source {
        let key = String::from_utf16_lossy(name).to_ascii_uppercase();
        if COMMON.contains(&key.as_str())
            || (mode == Deployment::Desktop && WINDOWS_DESKTOP.contains(&key.as_str()))
        {
            put(name, value);
        }
    }
    put(&wide("TERM"), &wide("xterm-256color"));
    put(&wide("COLORTERM"), &wide("truecolor"));
    put(&wide("TERM_PROGRAM"), &wide("liminal-xiu"));
    put(&wide("TERM_PROGRAM_VERSION"), &wide(&add.version));
    if let Some(socket) = &add.socket {
        put(&wide("XIU_SOCKET"), &wide(socket));
    }
    if let Some(tab) = &add.tab {
        put(&wide("XIU_TAB"), &wide(tab));
    }
    vars.sort_by_cached_key(|(name, _)| fold_units(name));
    vars
}

/// The value of `name` among `vars` (without regard to case), as text; `None` when absent or not valid UTF-16.
pub fn lookup(vars: &[(Wide, Wide)], name: &str) -> Option<String> {
    let key = fold_units(&wide(name));
    vars.iter()
        .find(|(n, _)| fold_units(n) == key)
        .and_then(|(_, v)| String::from_utf16(v).ok())
}

/// The block `CreateProcessW` takes with `CREATE_UNICODE_ENVIRONMENT`: each `NAME=value` in UTF-16 ended by a NUL,
/// and one more NUL at the end (two at the end of an empty block, as Windows asks).
pub fn windows_block(vars: &[(Wide, Wide)]) -> Vec<u16> {
    let mut block = Vec::new();
    for (name, value) in vars {
        block.extend_from_slice(name);
        block.push(EQUALS);
        block.extend_from_slice(value);
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// A Unix variable's name or value: its bytes, kept exactly (a value need not be UTF-8).
pub type Bytes = Vec<u8>;

/// Whether any of the locale's variables names a locale (set and not empty).
fn has_locale(vars: &[(Bytes, Bytes)]) -> bool {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .any(|n| vars.iter().any(|(k, v)| k == n.as_bytes() && !v.is_empty()))
}

/// Fetch only allowed values. Both deployments have the same Unix list.
#[cfg(unix)]
pub fn unix_source() -> Vec<(Bytes, Bytes)> {
    use std::os::unix::ffi::OsStringExt;
    COMMON
        .iter()
        .filter_map(|name| {
            std::env::var_os(name).map(|value| (name.as_bytes().to_vec(), value.into_vec()))
        })
        .collect()
}

/// Allowed variables, then Xiu's own values, each name once (case matters on Unix: a later one
/// replaces an earlier of the same name), then `LANG=C.UTF-8` only when none of `LC_ALL`, `LC_CTYPE` and `LANG` names
/// a locale, since Xiu speaks UTF-8 only. Names that are empty or hold `=` or a NUL, and values holding a NUL, are
/// dropped (no `execve` can carry them). The order of `source` is kept.
pub fn unix_vars(source: &[(Bytes, Bytes)], add: &Additions) -> Vec<(Bytes, Bytes)> {
    let mut vars: Vec<(Bytes, Bytes)> = Vec::new();
    fn put(vars: &mut Vec<(Bytes, Bytes)>, name: &[u8], value: &[u8]) {
        if name.is_empty() || name.contains(&b'=') || name.contains(&0) || value.contains(&0) {
            return;
        }
        match vars.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = value.to_vec(),
            None => vars.push((name.to_vec(), value.to_vec())),
        }
    }
    for (name, value) in source {
        if COMMON.iter().any(|allowed| name == allowed.as_bytes()) {
            put(&mut vars, name, value);
        }
    }
    put(&mut vars, b"TERM", b"xterm-256color");
    put(&mut vars, b"COLORTERM", b"truecolor");
    put(&mut vars, b"TERM_PROGRAM", b"liminal-xiu");
    put(&mut vars, b"TERM_PROGRAM_VERSION", add.version.as_bytes());
    if let Some(socket) = &add.socket {
        put(&mut vars, b"XIU_SOCKET", socket.as_bytes());
    }
    if let Some(tab) = &add.tab {
        put(&mut vars, b"XIU_TAB", tab.as_bytes());
    }
    if !has_locale(&vars) {
        put(&mut vars, b"LANG", b"C.UTF-8");
    }
    vars
}

/// Reads a block as `CreateEnvironmentBlock` returns it (the same form) back into pairs, unit for unit. Strings
/// without `=` past their first unit are skipped.
pub fn parse_windows_block(block: &[u16]) -> Vec<(Wide, Wide)> {
    block
        .split(|&u| u == 0)
        .take_while(|s| !s.is_empty())
        .filter_map(|s| {
            let at = s[1..].iter().position(|&u| u == EQUALS)? + 1;
            Some((s[..at].to_vec(), s[at + 1..].to_vec()))
        })
        .collect()
}

/// A name as Windows compares names: its UTF-16 units upper-cased one by one ("sorted alphabetically by name, case
/// insensitive, Unicode order, without regard to locale", CreateProcessW's page).
fn fold_units(name: &[u16]) -> Vec<u16> {
    name.iter().map(|&u| upcase_unit(u)).collect()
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

    fn pairs(list: &[(&str, &str)]) -> Vec<(Wide, Wide)> {
        list.iter().map(|(n, v)| (wide(n), wide(v))).collect()
    }

    fn text(vars: &[(Wide, Wide)]) -> Vec<(String, String)> {
        vars.iter()
            .map(|(n, v)| (String::from_utf16_lossy(n), String::from_utf16_lossy(v)))
            .collect()
    }

    fn names(vars: &[(Wide, Wide)]) -> Vec<String> {
        text(vars).into_iter().map(|(n, _)| n).collect()
    }

    fn has(vars: &[(Wide, Wide)], name: &str, value: &str) -> bool {
        text(vars).contains(&(name.to_string(), value.to_string()))
    }

    fn add() -> Additions {
        Additions {
            version: "0.23.0".into(),
            socket: None,
            tab: None,
        }
    }

    fn unix(list: &[(&str, &str)]) -> Vec<(Bytes, Bytes)> {
        list.iter()
            .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec()))
            .collect()
    }

    fn get<'a>(vars: &'a [(Bytes, Bytes)], name: &str) -> Option<&'a [u8]> {
        vars.iter()
            .find(|(k, _)| k == name.as_bytes())
            .map(|(_, v)| v.as_slice())
    }

    #[test]
    fn only_allowlisted_child_settings_cross_either_boundary() {
        let mut source = vec![
            ("DIGITALOCEAN_TOKEN", "discard"),
            ("LIMINAL_SMTP_PASSWORD", "discard"),
            ("FOO_KEY", "discard"),
            ("LIMINAL_DEPLOYMENT", "discard"),
            ("LC_INVENTED", "discard"),
            ("LD_PRELOAD", "discard"),
            ("WSLENV", "discard"),
            ("XIU_SOCKET", "discard"),
            ("XIU_TAB", "discard"),
            ("SystemRoot", "system"),
            ("USERPROFILE", "profile"),
        ];
        let allowed = [
            "HOME",
            "USER",
            "LOGNAME",
            "SHELL",
            "PATH",
            "TZ",
            "LANG",
            "LC_ALL",
            "LC_CTYPE",
            "LC_NUMERIC",
            "LC_TIME",
            "LC_COLLATE",
            "LC_MONETARY",
            "LC_MESSAGES",
            "LC_PAPER",
            "LC_NAME",
            "LC_ADDRESS",
            "LC_TELEPHONE",
            "LC_MEASUREMENT",
            "LC_IDENTIFICATION",
        ];
        source.extend(allowed.map(|name| (name, "allowed")));
        let unix = unix_vars(&unix(&source), &add());
        assert_eq!(unix.len(), allowed.len() + 4);
        for name in allowed {
            assert_eq!(get(&unix, name), Some(&b"allowed"[..]));
        }
        for mode in [Deployment::Desktop, Deployment::Hosted] {
            let vars = windows_vars(mode, &pairs(&source), &add());
            let desktop = mode == Deployment::Desktop;
            assert_eq!(vars.len(), allowed.len() + 4 + if desktop { 2 } else { 0 });
            assert_eq!(lookup(&vars, "SystemRoot").is_some(), desktop);
            assert_eq!(lookup(&vars, "USERPROFILE").is_some(), desktop);
            assert!(text(&vars).iter().all(|(_, v)| v != "discard"));
        }
    }

    #[test]
    fn linux_children_get_xius_own_environment_without_other_terminals_marks() {
        let mut src = unix(&[
            ("PATH", "/usr/bin"),
            ("TERM", "dumb"),
            ("TMUX", "/tmp/t"),
            ("KITTY_WINDOW_ID", "3"),
            ("XIU_SOCKET", "/run/outer"),
            ("COLUMNS", "80"),
            ("LC_ALL", "de_DE.UTF-8"),
        ]);
        src.push((b"HOME".to_vec(), vec![0xff, 0xfe]));
        let vars = unix_vars(&src, &add());
        assert_eq!(get(&vars, "PATH"), Some(&b"/usr/bin"[..]));
        assert_eq!(get(&vars, "TERM"), Some(&b"xterm-256color"[..]));
        assert_eq!(get(&vars, "COLORTERM"), Some(&b"truecolor"[..]));
        assert_eq!(get(&vars, "TERM_PROGRAM"), Some(&b"liminal-xiu"[..]));
        for gone in ["TMUX", "KITTY_WINDOW_ID", "XIU_SOCKET", "COLUMNS"] {
            assert_eq!(get(&vars, gone), None, "{gone}");
        }
        // a value that is not UTF-8 reaches the child unchanged
        assert_eq!(get(&vars, "HOME"), Some(&[0xff, 0xfe][..]));
        // a locale is set: no LANG added
        assert_eq!(get(&vars, "LANG"), None);
        assert_eq!(vars.iter().filter(|(k, _)| k == b"TERM").count(), 1);
    }

    #[test]
    fn lang_is_c_utf8_only_when_no_locale_is_named() {
        let vars = unix_vars(&unix(&[("PATH", "/bin")]), &add());
        assert_eq!(get(&vars, "LANG"), Some(&b"C.UTF-8"[..]));
        for set in ["LC_ALL", "LC_CTYPE", "LANG"] {
            let vars = unix_vars(&unix(&[(set, "en_US.UTF-8")]), &add());
            assert_eq!(get(&vars, "LANG").is_some(), set == "LANG", "{set}");
        }
        // an empty one names no locale
        let vars = unix_vars(&unix(&[("LC_ALL", "")]), &add());
        assert_eq!(get(&vars, "LANG"), Some(&b"C.UTF-8"[..]));
        // names Unix cannot carry are dropped; case matters
        let vars = unix_vars(&unix(&[("A=B", "x"), ("", "y"), ("term", "z")]), &add());
        assert_eq!(get(&vars, "term"), None);
        assert!(
            vars.iter()
                .all(|(k, _)| !k.is_empty() && !k.contains(&b'='))
        );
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
            ("TERMINAL_EMULATOR", "unlisted"),
        ]);
        let vars = child_vars(&source, &add());
        assert_eq!(
            names(&vars),
            [
                "COLORTERM",
                "Path",
                "TERM",
                "TERM_PROGRAM",
                "TERM_PROGRAM_VERSION"
            ]
        );
        assert!(!text(&vars).iter().any(|(_, v)| v.contains("outer")));
        assert!(has(&vars, "TERM_PROGRAM_VERSION", "0.23.0"));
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
        assert!(has(&vars, "TERM", "xterm-256color"));
        assert!(has(&vars, "COLORTERM", "truecolor"));
        let paths: Vec<_> = text(&vars)
            .into_iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("path"))
            .collect();
        assert_eq!(paths, [("PATH".to_string(), "b".to_string())]);
        assert_eq!(lookup(&vars, "Path").as_deref(), Some("b"));
        assert_eq!(lookup(&vars, "nothing"), None);
    }

    #[test]
    fn the_block_is_sorted_without_regard_to_case_and_omits_drive_folders() {
        let source = pairs(&[
            ("home", "1"),
            ("LANG", "2"),
            ("=C:", "C:\\x"),
            ("user", "3"),
            ("TZ", "4"),
        ]);
        let vars = child_vars(&source, &add());
        let names = names(&vars);
        assert_eq!(names[..3], ["COLORTERM", "home", "LANG"]);
        assert_eq!(names[names.len() - 2..], ["TZ", "user"]);
    }

    #[test]
    fn the_new_address_and_tab_are_added_when_given() {
        let a = Additions {
            version: "0.23.0".into(),
            socket: Some("\\\\.\\pipe\\xiu-1".into()),
            tab: Some("00ff".into()),
        };
        let vars = child_vars(&pairs(&[("XIU_SOCKET", "old")]), &a);
        assert!(has(&vars, "XIU_SOCKET", "\\\\.\\pipe\\xiu-1"));
        assert!(has(&vars, "XIU_TAB", "00ff"));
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
        assert!(
            !text(&vars)
                .iter()
                .any(|(_, v)| v == "x" || v.contains('\0'))
        );
    }

    #[test]
    fn a_block_read_back_keeps_drive_folders_and_values_holding_equals() {
        let block: Vec<u16> = "=C:=C:\\w\0K=a=b\0\0".encode_utf16().collect();
        assert_eq!(
            parse_windows_block(&block),
            pairs(&[("=C:", "C:\\w"), ("K", "a=b")])
        );
    }

    /// m4: Windows' UTF-16 may hold an unpaired surrogate; the child gets the value unchanged, never U+FFFD.
    #[test]
    fn a_value_with_an_unpaired_surrogate_reaches_the_child_unchanged() {
        let mut block = wide("HOME=x");
        block.push(0xD800);
        block.extend([0, 0]);
        let vars = parse_windows_block(&block);
        assert_eq!(windows_block(&vars), block);
        let child = child_vars(&vars, &add());
        let a = child.iter().find(|(n, _)| n == &wide("HOME")).unwrap();
        assert_eq!(a.1, [u16::from(b'x'), 0xD800]);
        assert_eq!(
            lookup(&child, "HOME"),
            None,
            "not text, so not looked up as text"
        );
    }
}
