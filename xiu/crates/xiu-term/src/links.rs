//! What Xiu does with a link a program wrote (design §8.6, question 12 (a)): a program writes both a link's text and
//! its target, so only `http` and `https` addresses open, a `file:` link reveals its folder and never runs the file,
//! and every other scheme is refused. The window acts on the answer (0.23.6); this is the rule, without I/O.

/// A link's address at most this long.
pub const URI_MAX: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkAction {
    /// Open in the browser (natively `ShellExecuteExW` with the parsed address, or `xdg-open` with it as one argument).
    Open(String),
    /// Reveal this path's folder with the file selected; never open or run it.
    Reveal(String),
    /// Refused, said in the tab.
    Refuse(&'static str),
}

/// The rule for `uri`. `wsl` when the tab is a WSL tab: a path under `/mnt/<drive>/` is translated to Windows', any
/// other is refused.
pub fn judge(uri: &str, wsl: bool) -> LinkAction {
    if uri.len() > URI_MAX {
        return LinkAction::Refuse("the address is longer than 2 KiB");
    }
    if uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return LinkAction::Refuse("the address holds control characters or spaces");
    }
    let Some((scheme, rest)) = uri.split_once(':') else {
        return LinkAction::Refuse("the address names no scheme");
    };
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => {
            let Some(after) = rest.strip_prefix("//") else {
                return LinkAction::Refuse("the address is not absolute");
            };
            let host = after.split(['/', '?', '#']).next().unwrap_or("");
            let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
            let name = host.split(':').next().unwrap_or("");
            if name.is_empty() {
                return LinkAction::Refuse("the address has no host");
            }
            LinkAction::Open(uri.to_string())
        }
        "file" => {
            // file:///path or file://host/path; the host is not this machine's business here
            let path = rest.strip_prefix("//").map_or(rest, |r| match r.find('/') {
                Some(i) => &r[i..],
                None => "",
            });
            let path = percent_decode(path);
            if path.is_empty() {
                return LinkAction::Refuse("the file link names no path");
            }
            if wsl {
                let p = path.strip_prefix("/mnt/");
                match p.and_then(|p| {
                    let mut it = p.splitn(2, '/');
                    let drive = it.next()?;
                    (drive.len() == 1 && drive.chars().all(|c| c.is_ascii_alphabetic())).then(
                        || {
                            format!(
                                "{}:\\{}",
                                drive.to_ascii_uppercase(),
                                it.next().unwrap_or("").replace('/', "\\")
                            )
                        },
                    )
                }) {
                    Some(win) => LinkAction::Reveal(win),
                    None => LinkAction::Refuse(
                        "a WSL path outside /mnt/<drive>/ cannot be shown from Windows",
                    ),
                }
            } else {
                LinkAction::Reveal(path)
            }
        }
        _ => LinkAction::Refuse("links of this scheme are not opened"),
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
        {
            let d = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
            out.push(d(b[i + 1]) * 16 + d(b[i + 2]));
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_and_https_open() {
        assert_eq!(
            judge("https://example.com/a?b#c", false),
            LinkAction::Open("https://example.com/a?b#c".into())
        );
        assert!(matches!(judge("HTTP://h", false), LinkAction::Open(_)));
        for bad in [
            "javascript:alert(1)",
            "data:text/html,x",
            "blob:https://h/x",
            "search-ms:query=x",
            "ms-msdt:/id",
            "https:/nohost",
            "https:///path",
            "https://h/a b",
            "https://h/\u{7}",
            "noscheme",
        ] {
            assert!(matches!(judge(bad, false), LinkAction::Refuse(_)), "{bad}");
        }
        let long = format!("https://h/{}", "a".repeat(URI_MAX));
        assert!(matches!(judge(&long, false), LinkAction::Refuse(_)));
    }

    #[test]
    fn file_links_reveal_never_open() {
        assert_eq!(
            judge("file:///tmp/a%20b.exe", false),
            LinkAction::Reveal("/tmp/a b.exe".into())
        );
        assert_eq!(
            judge("file://host/home/u/x", false),
            LinkAction::Reveal("/home/u/x".into())
        );
        assert_eq!(
            judge("file:///mnt/c/Users/x.lnk", true),
            LinkAction::Reveal("C:\\Users\\x.lnk".into())
        );
        assert!(matches!(
            judge("file:///home/u/x", true),
            LinkAction::Refuse(_)
        ));
    }
}
