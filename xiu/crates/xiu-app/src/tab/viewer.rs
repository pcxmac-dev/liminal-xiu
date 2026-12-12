//! D61. One sink per viewer and session incarnation. Only the attached viewer
//! can opt in to clipboard writes. Nothing here invokes an OS opener, fetches
//! a URI or writes a clipboard.

use std::path::{Path, PathBuf};
use xiu_core::Deployment;
use xiu_core::session_url::{Confined, confine};
use xiu_term::ViewerAction;
use xiu_term::links::{LinkAction, judge};

pub(super) struct Sink {
    mode: Deployment,
    root: Option<PathBuf>,
    clipboard: bool,
    pub(super) discarded: u64,
    pub(super) desktop_folder: Option<String>,
    cwd: Option<Confined>,
}

impl Sink {
    pub(super) fn local() -> Self {
        Self::new(Deployment::current(), None, false)
    }

    pub(super) fn new(mode: Deployment, root: Option<PathBuf>, clipboard_opt_in: bool) -> Self {
        Self {
            mode,
            root,
            clipboard: clipboard_opt_in,
            discarded: 0,
            desktop_folder: None,
            cwd: None,
        }
    }

    /// Return viewer-bound data only. Cwd reports stay with this session.
    pub(super) fn route(&mut self, action: ViewerAction) -> Option<ViewerAction> {
        match &action {
            ViewerAction::Open(uri) => match judge(uri, false, "") {
                LinkAction::Open(_) if url::Url::parse(uri).is_ok() => Some(action),
                // Desktop file links are reveal-only. They are never executed.
                LinkAction::Reveal(path) if self.mode == Deployment::Desktop => {
                    Some(ViewerAction::Reveal(path))
                }
                _ => None,
            },
            ViewerAction::Reveal(_) => None, // output only, never a terminal request
            ViewerAction::Clipboard(_) if self.clipboard => Some(action),
            ViewerAction::Clipboard(_) => {
                self.discarded += 1;
                None
            }
            ViewerAction::Folder(uri) => {
                match self.mode {
                    Deployment::Desktop => self.desktop_folder = Some(uri.clone()),
                    Deployment::Hosted => {
                        if let Some(cwd) = self.directory(uri) {
                            self.cwd = Some(cwd);
                        }
                    }
                }
                None
            }
        }
    }

    fn directory(&self, uri: &str) -> Option<Confined> {
        let root = self.root.as_deref()?;
        if !uri.starts_with("file://") || uri.contains(['?', '#']) {
            return None;
        }
        // Decode once before confinement. A URL parser would silently
        // normalize away traversal components. Reject non-local authorities.
        let LinkAction::Reveal(path) = judge(uri, false, "") else {
            return None;
        };
        #[cfg(windows)]
        let path = path.strip_prefix('/').unwrap_or(&path);
        let path = Path::new(&path);
        if !path.is_absolute() {
            return None;
        }
        confine(root, path).ok().filter(Confined::is_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_term::{Config, Event, Term};

    fn send(sink: &mut Sink, bytes: &[u8], click: bool) -> Vec<ViewerAction> {
        let mut term = Term::new(Config::default());
        term.advance(bytes);
        if click {
            term.request_open_link(0, 0);
        }
        assert!(term.take_replies().is_empty());
        term.take_events()
            .into_iter()
            .filter_map(|e| match e {
                Event::Viewer(request) => sink.route(request),
                _ => panic!("unexpected side effect"),
            })
            .collect()
    }

    #[test]
    fn hosted_links_need_a_gesture_and_http_or_https() {
        let mut hosted = Sink::new(Deployment::Hosted, None, false);
        let mut desktop = Sink::new(Deployment::Desktop, None, false);
        assert_eq!(
            send(
                &mut desktop,
                b"\x1b]8;;file:///local\x07click\x1b]8;;\x07",
                true
            ),
            [ViewerAction::Reveal("/local".into())]
        );
        assert!(
            hosted
                .route(ViewerAction::Reveal("/local".into()))
                .is_none()
        );
        for uri in ["http://example.test/", "HTTPS://example.test/path"] {
            let bytes = format!("\x1b]8;;{uri}\x07click\x1b]8;;\x07");
            assert!(send(&mut hosted, bytes.as_bytes(), false).is_empty());
            assert_eq!(
                send(&mut hosted, bytes.as_bytes(), true),
                [ViewerAction::Open(uri.into())]
            );
        }
        for uri in [
            "file:///local",
            "FiLe://localhost/local",
            "javascript:x",
            "data:text/plain,x",
            "vbscript:x",
            "https://a@b",
            "https://h:bad",
            "shell://",
        ] {
            let bytes = format!("\x1b]8;;{uri}\x07click\x1b]8;;\x07");
            assert!(
                send(&mut hosted, bytes.as_bytes(), true).is_empty(),
                "{uri}"
            );
        }
    }

    #[test]
    fn clipboard_consent_belongs_to_one_viewer_and_reads_are_silent() {
        let mut first = Sink::new(Deployment::Hosted, None, true);
        let mut second = Sink::new(Deployment::Hosted, None, false);
        let bytes = b"\x1b]52;c;WWVz\x07\x1b]52;c;?\x07";
        assert!(send(&mut second, bytes, false).is_empty());
        assert_eq!(
            send(&mut first, bytes, false),
            [ViewerAction::Clipboard("Yes".into())]
        );
        assert!(send(&mut second, bytes, false).is_empty());
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn hosted_cwd_requires_an_existing_local_session_directory() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let inside = root.join("tab");
        let address = |path: &Path| url::Url::from_file_path(path).unwrap().to_string();
        let folder = |s: &mut Sink, uri: &str| {
            let bytes = format!("\x1b]7;{uri}\x07");
            assert!(send(s, bytes.as_bytes(), false).is_empty());
            assert!(s.desktop_folder.is_none());
        };
        let mut sink = Sink::new(Deployment::Hosted, None, false);
        folder(&mut sink, &address(&inside));
        assert!(sink.cwd.is_none());
        sink.root = Some(root.clone());
        for bad in [
            address(root.parent().unwrap()),
            address(&root.join("main.rs")),
            format!("{}/%2e%2e", address(&inside)),
            "file://remote/somewhere".into(),
            "file:///../".into(),
            "https://example.test/".into(),
            "relative".into(),
        ] {
            folder(&mut sink, &bad);
            assert!(sink.cwd.is_none(), "{bad}");
        }
        folder(&mut sink, &address(&inside));
        assert_eq!(sink.cwd.unwrap().path(), inside);
    }
}
