//! Trusted questions are display data. The app retains clipboard contents and
//! the closer's choices until the user answers through chrome.
use crate::menu::{Action, Capability, Identity, Menu, MenuItem, Reserved, Scope};
use std::fmt::Write;

fn visible(text: &str) -> String {
    let mut shown = String::new();
    for c in text.chars() {
        match c {
            '\0'..='\u{1f}' => {
                shown.push('^');
                shown.push(char::from(c as u8 + b'@'));
            }
            '\u{7f}' => shown.push_str("^?"),
            // C1 and directional formatting could disguise the trusted words.
            '\u{80}'..='\u{9f}'
            | '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => {
                write!(shown, "\\u{{{:x}}}", c as u32).unwrap();
            }
            _ => shown.push(c),
        }
    }
    shown
}

fn choice(
    id: &'static str,
    label: &'static str,
    action: Action,
    cap: Option<Capability>,
) -> MenuItem {
    let mut item = MenuItem::new(id, label, Scope::Tab, action);
    item.capability = cap;
    item
}

pub fn paste(first_line: &str, lines: usize) -> Menu {
    Menu::new(
        Identity::Reserved(Reserved::Trust),
        vec![format!("Paste {lines} lines?"), visible(first_line)],
        vec![
            choice(
                "xiu.q.paste.paste",
                "Paste",
                Action::Paste,
                Some(Capability::SendInput),
            ),
            choice("xiu.q.paste.cancel", "Cancel", Action::Cancel, None),
        ],
        1,
    )
}

pub fn oversize(bytes: usize) -> Menu {
    notice(format!(
        "Paste is {bytes} bytes. The limit is 1 MiB (1048576 bytes)."
    ))
}

/// A separate identity keeps the paste shortcut and preview handling out of
/// a keyboard consent request. Escape and the initial Enter both decline.
pub fn keyboard(words: &str) -> Menu {
    Menu::new(
        Identity::Reserved(Reserved::Keyboard),
        vec![visible(words)],
        vec![
            choice(
                "xiu.q.keyboard.allow",
                "Allow",
                Action::AllowKeyboard,
                Some(Capability::SendInput),
            ),
            choice("xiu.q.keyboard.cancel", "Cancel", Action::Cancel, None),
        ],
        1,
    )
}

pub fn close(words: impl Into<String>, choices: &[Action], default: Action) -> Menu {
    let items: Vec<_> = choices
        .iter()
        .filter_map(|&action| {
            let (id, label) = match action {
                Action::InterruptAndClose => ("xiu.q.close.interrupt", "Interrupt and close"),
                Action::CloseNow => ("xiu.q.close.now", "Close now"),
                Action::EndForcibly => ("xiu.q.close.force", "End forcibly"),
                Action::Cancel => ("xiu.q.close.cancel", "Cancel"),
                _ => return None,
            };
            Some(choice(
                id,
                label,
                action,
                (action != Action::Cancel).then_some(Capability::Close),
            ))
        })
        .collect();
    let focus = items.iter().position(|i| i.action == default).unwrap_or(0);
    Menu::new(
        Identity::Reserved(Reserved::End),
        vec![visible(&words.into())],
        items,
        focus,
    )
}

pub fn left_behind(names: &[String]) -> Menu {
    Menu::new(
        Identity::Reserved(Reserved::End),
        vec![format!(
            "The shell exited. Still running: {}",
            visible(&names.join(", "))
        )],
        vec![
            choice(
                "xiu.q.left.close",
                "Close them",
                Action::CloseThem,
                Some(Capability::Close),
            ),
            choice("xiu.q.left.keep", "Keep the tab", Action::KeepTab, None),
        ],
        1,
    )
}

pub fn notice(text: impl Into<String>) -> Menu {
    Menu::new(
        Identity::Reserved(Reserved::Notice),
        vec![visible(&text.into())],
        vec![choice("xiu.q.notice.ok", "OK", Action::Ok, None)],
        0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::{MenuKey, MenuOutcome, key};

    #[test]
    fn paste_preview_escapes_controls_and_escape_declines_even_from_paste() {
        let mut menu = paste("a\u{1b}[mb\t\u{7f}\u{9b}\u{202e}", 7);
        assert_eq!(
            menu.title_lines,
            ["Paste 7 lines?", "a^[[mb^I^?\\u{9b}\\u{202e}"]
        );
        assert_eq!(menu.identity, Identity::Reserved(Reserved::Trust));
        assert_eq!(
            key(&mut menu, MenuKey::Enter),
            MenuOutcome::Activate(Action::Cancel)
        );
        key(&mut menu, MenuKey::Up);
        assert_eq!(menu.items[menu.focus].action, Action::Paste);
        assert_eq!(
            key(&mut menu, MenuKey::Escape),
            MenuOutcome::Activate(Action::Cancel)
        );
    }

    #[test]
    fn close_retains_only_the_offered_choices_and_the_closers_default() {
        let offered = [Action::CloseNow, Action::Cancel];
        let menu = close("program", &offered, Action::CloseNow);
        assert_eq!(menu.identity, Identity::Reserved(Reserved::End));
        assert_eq!(
            menu.items.iter().map(|i| i.action).collect::<Vec<_>>(),
            offered
        );
        assert_eq!(menu.items[menu.default].action, Action::CloseNow);
        let mut left = left_behind(&["job".into()]);
        assert!(left.title_lines[0].contains("job"));
        assert_eq!(
            key(&mut left, MenuKey::Escape),
            MenuOutcome::Activate(Action::KeepTab)
        );
        let large = oversize(2_000_000);
        assert_eq!(large.identity, Identity::Reserved(Reserved::Notice));
        assert!(large.title_lines[0].contains("2000000"));
        assert!(large.title_lines[0].contains("1 MiB"));
        assert_eq!(large.items.len(), 1);
        assert_eq!(large.items[0].action, Action::Ok);
    }
}
