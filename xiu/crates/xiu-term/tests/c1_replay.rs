//! C1's inbox recordings replayed through the emulator (design-4.5 answer 3; the C1 addendum's answer 3): after
//! every resize each `line NN` is still in the scrollback or on the screen, and conhost's repaint lands on a screen
//! that already shows what it paints.
//!
//! The recordings are not in this repository (design §16.1: a recording is added once reviewed and searched for
//! names, hosts and paths). This test reads them from the folders `XIU_C1_RECORDINGS` names (separated by `;`). It is
//! ignored by default, so a run without the recordings never passes it silently (review m8; question 8 (a)): reviews
//! and landings run it with `--ignored` and the variable set, and it fails when the variable names no recording. It
//! starts nothing.

use xiu_term::{Config, TabKind, Term};

/// One record of a recording: its kind and its data (bytes for output and input, text for the rest).
fn records(text: &str) -> Vec<(String, Vec<u8>)> {
    text.lines()
        .filter_map(|l| Some((field(l, "k")?, bytes(&field(l, "d")?)?)))
        .collect()
}

/// A string field's raw JSON contents (escapes kept).
fn field(line: &str, name: &str) -> Option<String> {
    let key = format!("\"{name}\":\"");
    let start = line.find(&key)? + key.len();
    let mut out = String::new();
    let mut chars = line[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                out.push('\\');
                out.push(chars.next()?);
            }
            c => out.push(c),
        }
    }
    None
}

/// The recorder's form back to bytes: printable ASCII as itself, every other byte as `\u00XX`.
fn bytes(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let v = u32::from_str_radix(&hex, 16).ok()?;
                    match char::from_u32(v) {
                        Some(ch) if v > 0xff => out.extend_from_slice(ch.to_string().as_bytes()),
                        _ => out.push(v as u8),
                    }
                }
                e => out.push(e as u8),
            },
            c => out.extend_from_slice(c.to_string().as_bytes()),
        }
    }
    Some(out)
}

fn all_lines(t: &Term) -> String {
    let mut s = t.scrollback_lines().join("\n");
    s.push('\n');
    s.push_str(&t.screen_lines().join("\n"));
    s
}

#[test]
#[ignore = "needs C1's recordings, which are not in the repository: set XIU_C1_RECORDINGS and pass --ignored"]
fn inbox_recordings_keep_every_line_through_resizes() {
    let dirs = std::env::var("XIU_C1_RECORDINGS")
        .expect("XIU_C1_RECORDINGS names no folders of C1 recordings");
    let mut seen = 0;
    for dir in dirs.split(';').filter(|d| !d.is_empty()) {
        for name in [
            "ps-resize-inbox",
            "cmd-session-inbox",
            "ps-shrink-inbox",
            "cmd-shrink-inbox",
        ] {
            let path = std::path::Path::new(dir).join(format!("{name}.jsonl"));
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            seen += 1;
            let recs = records(&text);
            let size = text
                .lines()
                .find_map(|l| field(l, "d").filter(|d| d.starts_with("session:")))
                .and_then(|d| {
                    d.split(", ").find_map(|p| {
                        let (a, b) = p.split_once('x')?;
                        Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?))
                    })
                })
                .unwrap_or((120, 30));
            let mut t = Term::new(Config {
                cols: size.0,
                rows: size.1,
                kind: TabKind::ConptyInbox,
                ..Default::default()
            });
            let mut printed: Vec<String> = Vec::new();
            let mut after_resize: Option<Vec<String>> = None;
            let mut report = Vec::new();
            for (k, d) in &recs {
                match k.as_str() {
                    "o" => t.advance(d),
                    "r" => {
                        if let Some(before) = after_resize.take() {
                            report.push(compare(&before, &t.screen_lines()));
                        }
                        let s = String::from_utf8_lossy(d);
                        let (c, r) = s.split_once('x').unwrap();
                        let have = all_lines(&t);
                        for n in 1..=40 {
                            let l = format!("line {n:02}");
                            if have.contains(&l) && !printed.contains(&l) {
                                printed.push(l);
                            }
                        }
                        t.resize(c.parse().unwrap(), r.parse().unwrap());
                        let now = all_lines(&t);
                        for l in &printed {
                            assert!(
                                now.contains(l.as_str()),
                                "{name}: {l} lost by the resize to {s}"
                            );
                        }
                        after_resize = Some(t.screen_lines());
                    }
                    "i" | "n" => {
                        if let Some(before) = after_resize.take() {
                            report.push(compare(&before, &t.screen_lines()));
                        }
                    }
                    _ => {}
                }
            }
            eprintln!(
                "{name}: {} resizes; the rows conhost's repaint changed: {:?}",
                report.len(),
                report
            );
            assert!(
                report.iter().all(|r| r.is_empty()),
                "{name}: conhost's repaint changed the reflowed screen"
            );
        }
    }
    eprintln!("replayed {seen} recordings");
    assert!(seen > 0, "no recordings found in {dirs}");
}

/// The rows conhost's repaint changed on the screen Xiu had reflowed (an empty list: it already matched).
fn compare(before: &[String], after: &[String]) -> Vec<usize> {
    (0..before.len().max(after.len()))
        .filter(|&i| before.get(i) != after.get(i))
        .collect()
}
