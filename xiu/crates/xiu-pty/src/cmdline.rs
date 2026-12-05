//! A Windows command line from a program and its arguments, quoted so that the C runtime's rules (those of
//! `CommandLineToArgvW`) give the arguments back exactly; and a pure reading of a line by those rules, so the
//! quoting is tested by round trips (design §16.1). The program's full path also goes to `CreateProcessW` as its
//! application name, so the line's first word never decides what runs (§4.1, step 1).
//!
//! `cmd.exe` reads its own `/c` line by rules of its own; the profiles hand it no free text in 0.23.0.

/// The command line: the program in quotes, then each argument quoted when it must be.
pub fn command_line(program: &str, args: &[String]) -> String {
    let mut line = String::new();
    // a path cannot hold `"`, so plain quotes keep its spaces in one word
    line.push('"');
    line.push_str(program);
    line.push('"');
    for arg in args {
        line.push(' ');
        push_quoted(&mut line, arg);
    }
    line
}

/// Appends `arg` as one word: as it is when it needs nothing, else in quotes with each run of backslashes before a
/// quote (or before the closing quote) doubled and each quote escaped.
pub fn push_quoted(line: &mut String, arg: &str) {
    let plain = !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']);
    if plain {
        line.push_str(arg);
        return;
    }
    line.push('"');
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                line.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                line.push('"');
                backslashes = 0;
            }
            _ => {
                line.extend(std::iter::repeat_n('\\', backslashes));
                line.push(c);
                backslashes = 0;
            }
        }
    }
    line.extend(std::iter::repeat_n('\\', backslashes * 2));
    line.push('"');
}

/// The words of `line` by `CommandLineToArgvW`'s rules: the first (the program) runs to the next space or tab, or
/// to its closing quote, with no escapes; after it, 2n backslashes and a quote give n backslashes and open or close
/// a quoted part, 2n+1 backslashes and a quote give n backslashes and a quote, other backslashes are themselves.
pub fn split(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut chars = line.chars().peekable();
    // the program
    let mut program = String::new();
    if chars.peek() == Some(&'"') {
        chars.next();
        for c in chars.by_ref() {
            if c == '"' {
                break;
            }
            program.push(c);
        }
    } else {
        while let Some(&c) = chars.peek() {
            if c == ' ' || c == '\t' {
                break;
            }
            program.push(c);
            chars.next();
        }
    }
    words.push(program);
    loop {
        while matches!(chars.peek(), Some(' ' | '\t')) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut word = String::new();
        let mut quoted = false;
        while let Some(&c) = chars.peek() {
            match c {
                ' ' | '\t' if !quoted => break,
                '\\' => {
                    let mut n = 0;
                    while chars.peek() == Some(&'\\') {
                        chars.next();
                        n += 1;
                    }
                    if chars.peek() == Some(&'"') {
                        word.extend(std::iter::repeat_n('\\', n / 2));
                        if n % 2 == 1 {
                            word.push('"');
                            chars.next();
                        }
                    } else {
                        word.extend(std::iter::repeat_n('\\', n));
                    }
                }
                '"' => {
                    quoted = !quoted;
                    chars.next();
                }
                _ => {
                    word.push(c);
                    chars.next();
                }
            }
        }
        words.push(word);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";

    fn round_trip(args: &[&str]) {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let line = command_line(PROGRAM, &args);
        let mut want = vec![PROGRAM.to_string()];
        want.extend(args.iter().cloned());
        assert_eq!(split(&line), want, "the line was {line}");
    }

    #[test]
    fn arguments_come_back_exactly() {
        round_trip(&[]);
        round_trip(&["-NoLogo", "-NoProfile"]);
        round_trip(&[""]);
        round_trip(&["two words", "tab\there"]);
        round_trip(&[r#"say "hi""#, r"C:\path with space\", r"\\server\share\"]);
        round_trip(&[r#"a\\"b"#, r#"\""#, r"\", r"\\", r#"""#, r#""""#]);
        round_trip(&["é漢字😀", "x=y;z", "%PATH%", "^&|<>"]);
    }

    #[test]
    fn plain_words_are_not_quoted_and_the_program_always_is() {
        let line = command_line(r"C:\Windows\System32\cmd.exe", &["/d".into(), "/q".into()]);
        assert_eq!(line, r#""C:\Windows\System32\cmd.exe" /d /q"#);
    }

    #[test]
    fn backslashes_before_the_closing_quote_are_doubled() {
        let mut line = String::new();
        push_quoted(&mut line, r"C:\a b\");
        assert_eq!(line, r#""C:\a b\\""#);
        let mut line = String::new();
        push_quoted(&mut line, r#"a"b"#);
        assert_eq!(line, r#""a\"b""#);
    }

    #[test]
    fn the_programs_word_has_no_escapes() {
        assert_eq!(split(r#""C:\x\"  y"#), [r"C:\x\", "y"]);
        assert_eq!(split(r"C:\x\y.exe a"), [r"C:\x\y.exe", "a"]);
    }

    #[test]
    fn a_generated_set_of_arguments_round_trips() {
        // a fixed-seed walk over the characters that matter to the rules
        let alphabet = ['a', ' ', '\t', '\\', '"', 'é', '='];
        let mut seed: u32 = 0x9E37_79B9;
        for _ in 0..500 {
            let mut args = Vec::new();
            for _ in 0..(seed % 4) {
                let mut arg = String::new();
                for _ in 0..(seed % 7) {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    arg.push(alphabet[(seed >> 16) as usize % alphabet.len()]);
                }
                args.push(arg);
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            }
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            round_trip(&refs);
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        }
    }
}
