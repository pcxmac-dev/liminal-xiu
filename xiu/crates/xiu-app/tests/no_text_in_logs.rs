//! Design §15. Check the complete macro argument list, including implicit captures in format strings.

use std::fs;
use std::path::{Path, PathBuf};

// Return a token and advance. Strings (including raw strings) and characters are single tokens,
// so parentheses in their contents do not close a call. Ignore comments, including nested ones.
fn token<'a>(source: &mut &'a str) -> Option<&'a str> {
    loop {
        *source = source.trim_start();
        let s = *source;
        if s.starts_with("//") {
            *source = &s[s.find('\n').unwrap_or(s.len())..];
            continue;
        }
        if s.starts_with("/*") {
            let mut depth = 1;
            let mut i = 2;
            while depth > 0 {
                let rest = &s[i..];
                if rest.starts_with("*/") {
                    depth -= 1;
                    i += 2;
                } else if rest.starts_with("/*") {
                    depth += 1;
                    i += 2;
                } else {
                    i += rest
                        .chars()
                        .next()
                        .expect("unclosed block comment")
                        .len_utf8();
                }
            }
            *source = &s[i..];
            continue;
        }
        let c = s.chars().next()?;
        let raw = s
            .strip_prefix("br")
            .or_else(|| s.strip_prefix("cr"))
            .or_else(|| s.strip_prefix('r'));
        let n = if let Some(tail) = raw.filter(|r| r.trim_start_matches('#').starts_with('"')) {
            let body = &tail.trim_start_matches('#')[1..];
            let prefix = s.len() - body.len();
            let end = format!("\"{}", "#".repeat(tail.len() - body.len() - 1));
            prefix + body.find(&end).expect("unclosed raw string") + end.len()
        } else if c == '"' {
            let mut chars = s[1..].char_indices();
            loop {
                match chars.next().expect("unclosed string") {
                    (i, '"') => break i + 2,
                    (_, '\\') => {
                        chars.next();
                    }
                    _ => {}
                }
            }
        } else if c == '\'' && s[1..].starts_with('\\') {
            // Escaped quotes, or a longer hexadecimal/unicode escape.
            3 + s[3..].find('\'').expect("unclosed character") + 1
        } else if c == '\'' && s[1..].chars().nth(1) == Some('\'') {
            2 + s[1..].chars().next().unwrap().len_utf8()
        } else if c.is_alphanumeric() || c == '_' {
            s.find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(s.len())
        } else {
            c.len_utf8()
        };
        let (word, rest) = s.split_at(n);
        *source = rest;
        return Some(word);
    }
}

fn log_calls(source: &str) -> Vec<(usize, String)> {
    let mut rest = source;
    let mut calls = Vec::new();
    while let Some(word) = token(&mut rest) {
        if word != "log" {
            continue;
        }
        let mut after = rest;
        if token(&mut after) != Some(":")
            || token(&mut after) != Some(":")
            || !matches!(
                token(&mut after),
                Some("trace" | "debug" | "info" | "warn" | "error")
            )
            || token(&mut after) != Some("!")
        {
            continue;
        }
        let open = token(&mut after).expect("log macro delimiter");
        let close = match open {
            "(" => ")",
            "[" => "]",
            "{" => "}",
            _ => panic!("log macro delimiter: {open}"),
        };
        let mut depth = 1;
        let mut args = String::new();
        while depth > 0 {
            let t = token(&mut after).expect("unclosed log call");
            if t == open {
                depth += 1;
            }
            if t == close {
                depth -= 1;
            }
            if depth > 0 {
                if args.ends_with(char::is_alphanumeric) && t.starts_with(char::is_alphanumeric) {
                    args.push(' ');
                }
                args.push_str(t);
            }
        }
        calls.push((source.len() - rest.len() - word.len(), args));
        rest = after;
    }
    calls
}

/// Omit only reviewed expressions, keeping surrounding identifiers and other arguments visible.
fn omit(args: &str, reviewed: &str) -> String {
    let identifier = |c: char| c == '_' || c.is_alphanumeric();
    let mut kept = String::new();
    let mut start = 0;
    for (at, value) in args.match_indices(reviewed) {
        let end = at + value.len();
        if !args[..at].ends_with(identifier) && !args[end..].starts_with(identifier) {
            kept.push_str(&args[start..at]);
            start = end;
        }
    }
    kept.push_str(&args[start..]);
    kept
}

fn sensitive(file: &str, prefix: &str, args: &str) -> bool {
    // Reviewed exceptions are complete expressions or complete calls. A second argument is
    // checked even when an allowed count appears beside it.
    let mut args = omit(args, "env!(\"CARGO_PKG_VERSION\")"); // a build-time constant
    args = omit(&args, "APP_TITLE"); // the compile-time application name
    match file {
        "window.rs" if args == r#""pointer {event:?}""# => {
            // Only this arm has narrowed the WindowEvent to a pointer event.
            let arm = "WindowEvent::CursorMoved{..}|WindowEvent::CursorLeft{..}|WindowEvent::MouseInput{..}|WindowEvent::Touch(_)=>{";
            return !prefix
                .split_whitespace()
                .collect::<String>()
                .strip_suffix(arm)
                .is_some_and(|before| before.ends_with(['}', ',']));
        }
        "record.rs" => {
            args = omit(&omit(&args, "env_vars.len()"), "s.args.len()"); // counts
        }
        _ => {}
    }
    // Scan identifiers and the implicit arguments in format strings, including snake_case parts.
    // Split camelCase as well as snake_case so eventText and composition_text are both covered.
    let mut separated = String::new();
    let mut previous_lower = false;
    for c in args.chars() {
        if c.is_ascii_uppercase() && previous_lower {
            separated.push(' ');
        }
        separated.push(c);
        previous_lower = c.is_ascii_lowercase();
    }
    let words = separated.split(|c: char| !c.is_ascii_alphabetic());
    let debug = args.contains(":?") || args.contains(":#?");
    if debug
        && prefix
            .rsplit_once("WindowEvent::")
            .is_some_and(|(_, arm)| arm.starts_with("Ime(") || arm.starts_with("KeyboardInput "))
    {
        return true;
    }
    for word in words {
        if matches!(
            word.to_ascii_lowercase().as_str(),
            "text"
                | "preedit"
                | "commit"
                | "title"
                | "osc"
                | "payload"
                | "clipboard"
                | "paste"
                | "args"
                | "argv"
                | "env"
                | "distro"
                | "script"
        ) {
            return true;
        }
        if debug && (word.eq_ignore_ascii_case("ime") || word.eq_ignore_ascii_case("event")) {
            return true;
        }
    }
    false
}

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

#[test]
fn log_macros_do_not_carry_private_fields() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates = app.parent().unwrap();
    let mut files: Vec<_> = [
        "window.rs",
        "web.rs",
        "web_input.rs",
        "input.rs",
        "keyboard.rs",
        "os.rs",
        "keyboard_page.rs",
        "web_keys.rs",
        "web_keyboard_settings.rs",
    ]
    .iter()
    .map(|f| app.join("src").join(f))
    .collect();
    rust_files(&app.join("src/tab"), &mut files);
    for name in ["xiu-term", "xiu-pty", "xiu-pty-host"] {
        rust_files(&crates.join(name).join("src"), &mut files);
    }
    let mut failures = Vec::new();
    for path in files {
        let source = fs::read_to_string(&path).unwrap();
        for (at, args) in log_calls(&source) {
            let prefix = &source[..at];
            if sensitive(path.file_name().unwrap().to_str().unwrap(), prefix, &args) {
                let line = 1 + prefix.bytes().filter(|&b| b == b'\n').count();
                failures.push(format!(
                    "{}:{line}: {args}",
                    path.strip_prefix(crates).unwrap().display()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "unreviewed log fields:\n{}",
        failures.join("\n")
    );
}

#[test]
fn a_multiline_call_is_checked_to_its_closing_delimiter() {
    let source = r###"
        // log::info!("{text}");
        let example = r#"log::error!("{clipboard}")"#;
        log :: warn ! (
            "error ({}): {} )", counts.len(), /* ( /* nested */ */
            show(')', event.text)
        );
    "###;
    let calls = log_calls(source);
    assert_eq!(calls.len(), 1);
    assert!(sensitive("window.rs", "", &calls[0].1));
    for bad in [
        r#""ime {event:?}""#,
        r#""{:?}",Ime::Commit(value)"#,
        r#""{:?}",ime"#,
        r#""{}: {:?}",s.args.len(),s.args"#,
        r#""{env:?}""#,
        r#""{event:#?}""#,
        r#""{keyText}""#,
        r#""{key_text}""#,
    ] {
        assert!(sensitive("record.rs", "", bad), "{bad}");
    }
}

#[test]
fn native_and_browser_loops_accept_user_events() {
    for (name, src) in [
        ("Xiu", include_str!("../src/window.rs")),
        ("WebXiu", include_str!("../src/web.rs")),
    ] {
        let mut rest = src;
        let code: String = std::iter::from_fn(|| token(&mut rest)).collect();
        for needle in [
            "EventLoop::<UserEvent>::with_user_event().build()",
            &format!("implApplicationHandler<UserEvent>for{name}"),
            "fnuser_event(",
        ] {
            assert!(code.contains(needle), "{name} missing {needle}");
        }
    }
}
