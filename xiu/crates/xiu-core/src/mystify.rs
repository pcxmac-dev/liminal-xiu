//! Whether the animation behind the shell's text runs, and how it is turned off (0.22.0; the
//! user, 2026-12-02: "an animation like the windows screensaver mystify running in the background
//! of a terminal"). What it draws is the background scheme chosen (0.22.5: xiu-scheme's host runs
//! it, plugin-xiu-demos brings the schemes: since 0.22.8 `ball` first, a ball in a box behind the
//! window, then `mystify`, Mystify's lines as this module drew them from 0.22.0 to 0.22.3); the
//! shell's `mystify` command, `--no-animation` and `?animation=off` turn it on and off, whichever
//! scheme it is.

/// The address's query parameter that turns the animation off in a browser (`?animation=off`).
pub const ANIMATION_QUERY: &str = "animation";

/// Whether the animation runs, given the `animation` query parameter's value (none: it runs;
/// `off`, `false`, `0` or `no`: it does not).
pub fn animation_from_query(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("off" | "false" | "0" | "no")
    )
}

/// Whether another frame is asked for at once after this one: only while the animation runs, the
/// frame was presented and the window (or the page) can be seen. Minimised, occluded, hidden or
/// failing, nothing more is drawn until something else asks (the rules a still frame keeps).
pub fn keeps_drawing(animation: bool, presented: bool, visible: bool) -> bool {
    animation && presented && visible
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_follow_one_another_only_while_animating_presented_and_seen() {
        assert!(keeps_drawing(true, true, true));
        assert!(!keeps_drawing(false, true, true));
        assert!(!keeps_drawing(true, false, true));
        assert!(!keeps_drawing(true, true, false));
    }

    #[test]
    fn the_address_turns_the_animation_off_only_when_it_says_so() {
        assert!(animation_from_query(None));
        assert!(animation_from_query(Some("on")));
        assert!(animation_from_query(Some("")));
        for off in ["off", "OFF", " false ", "0", "no"] {
            assert!(!animation_from_query(Some(off)), "{off}");
        }
    }
}
