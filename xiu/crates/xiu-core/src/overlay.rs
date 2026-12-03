//! The circle in the upper-left corner of Xiu's surface (0.22.4; 0.22.5 its place): clicked, tapped, or reached by
//! its shortcut, it shows or hides the terminal overlay, the shell's text layer (the banner, the
//! prompt, what commands printed, the cursor); the animation behind it stays. It is always drawn,
//! as macOS draws a window's red close button: red while the overlay is shown, grey while it is
//! hidden (xiu-render's `toggle`). The overlay starts hidden ([`SHOWN_AT_START`]).
//!
//! Everything here is plain Rust, the same natively and in a browser, and tested without either:
//! where the circle is at a scale ([`circle`]), the invisible square around it that a click or a
//! tap hits ([`Circle::hit`]), how far down the text starts so nothing is drawn under either
//! ([`text_top_px`]), and what the pointer (a mouse, a pen, a finger) does to it ([`Toggle`]).
//! The overlay's state, and the gate that keeps keys from the shell while it is hidden, are the
//! shell's (`Shell::overlay`).
//!
//! The state is per window (or page): it is not kept for the next run, and each run (a reload, a
//! restart) starts hidden again.

/// Whether the shell's text is shown when Xiu starts (the user, 2026-12-03: "start terminal with
/// overlay disabled by default"): no, natively and in a browser. The shell starts all the same,
/// so the circle (or its shortcut) shows its banner and prompt as they are.
pub const SHOWN_AT_START: bool = false;

/// The circle's diameter at scale 1, in pixels (logical pixels: CSS pixels in a browser), as
/// macOS's close button.
pub const DIAMETER_PX: f64 = 12.0;

/// How far the circle's centre is from the surface's left edge at scale 1: half the reference's
/// 20 (0.22.4, the user: "50% closer to the corner"). 0.22.5 kept it: "More from the top only".
pub const CENTRE_X_PX: f64 = 10.0;

/// How far the circle's centre is from the surface's top at scale 1 (0.22.5): 4 px further down
/// than from the left, as the user asked looking at 0.22.4 in a browser ("the dot should be padded
/// from the side horizontally and vertically the same, needs more vertical padding", then "More
/// from the top only"), so it does not sit as close to the top edge as it looked.
pub const CENTRE_Y_PX: f64 = 14.0;

/// The side of the invisible square, centred on the circle, that a click or a tap hits, at scale
/// 1 (clamped to the surface: from its top-left corner to 25,29). A 12 px circle is a small
/// target; the square is a finger's.
pub const TARGET_PX: f64 = 30.0;

/// The space between the target's bottom edge and the text's first row at scale 1.
pub const GAP_PX: f64 = 6.0;

/// The shortcut that shows or hides the overlay: Ctrl+Shift and the key left of 1 (its physical
/// key, `KeyboardEvent.code` "Backquote": ` on a US keyboard, wherever a layout puts its own
/// letter there). Nothing at the prompt uses Ctrl+Shift, and no browser takes this one. A key an
/// input method has is never the shortcut (natively and in a browser alike). On a Japanese (JIS)
/// keyboard that key is 半角/全角, which switches the input method itself, so there the shortcut
/// may not reach Xiu: the circle still does (and, while the text is shown, the `overlay` command).
pub const SHORTCUT_CODE: &str = "Backquote";

/// The shortcut as `help` names it.
pub const SHORTCUT_NAME: &str = "Ctrl+Shift+`";

/// A scale factor as given, or 1 when it is not a positive finite number.
fn scale_of(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// The circle, in physical pixels: its centre, its radius, and half the side of the square
/// around it that a click or a tap hits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub half: f64,
}

impl Circle {
    /// The target square, clamped to the surface: (left, top, right, bottom), physical pixels.
    pub fn target(&self) -> (f64, f64, f64, f64) {
        (
            (self.x - self.half).max(0.0),
            (self.y - self.half).max(0.0),
            self.x + self.half,
            self.y + self.half,
        )
    }

    /// Whether the point (`x`, `y`), in physical pixels, is in the target square (its edges
    /// included); a point off the surface (a negative one) never is.
    pub fn hit(&self, x: f64, y: f64) -> bool {
        let (left, top, right, bottom) = self.target();
        (left..=right).contains(&x) && (top..=bottom).contains(&y)
    }
}

/// The circle on a surface at `scale` (a monitor's scale factor, a browser's devicePixelRatio).
pub fn circle(scale: f64) -> Circle {
    let s = scale_of(scale);
    Circle {
        x: CENTRE_X_PX * s,
        y: CENTRE_Y_PX * s,
        r: DIAMETER_PX / 2.0 * s,
        half: TARGET_PX / 2.0 * s,
    }
}

/// Where the text's first row starts at `scale`, in physical pixels: below the circle's target
/// square and a gap (35 at scale 1, 70 at 2), so no text is ever drawn under the circle or where
/// a click on it lands (also when the view is scrolled).
pub fn text_top_px(scale: f64) -> u32 {
    ((CENTRE_Y_PX + TARGET_PX / 2.0 + GAP_PX) * scale_of(scale)).round() as u32
}

/// Whether a key pressed is the overlay's shortcut: the physical key `code` (KeyboardEvent.code,
/// or winit's KeyCode by the same name) with Ctrl and Shift held and neither Alt nor Meta.
pub fn is_shortcut(code: &str, ctrl: bool, shift: bool, alt: bool, meta: bool) -> bool {
    code == SHORTCUT_CODE && ctrl && shift && !alt && !meta
}

/// What the pointer did, for the window to act on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The overlay is to be shown or hidden (a click or a tap on the circle ended there).
    pub toggle: bool,
    /// The pointer came onto the circle's target (true: show the hand) or left it (false: the
    /// default pointer); none when that did not change. The circle's drawing does not change.
    pub hover: Option<bool>,
}

/// A gate that follows whether the overlay is shown (0.22.4): a browser's textarea read-only
/// while the text is hidden, the OS's input method off natively. What to set, only when it
/// changes, however the overlay changed (the circle, its shortcut, the `overlay` command).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Follow {
    /// Whether the gate is set as for a shown overlay now.
    applied: bool,
}

impl Follow {
    /// A gate set as for `shown` already (as the window or the textarea was made: for
    /// [`SHOWN_AT_START`]).
    pub fn new(shown: bool) -> Self {
        Follow { applied: shown }
    }

    /// The overlay is `shown` now: `Some(shown)` when the gate is to be set to it, none when it
    /// is set so already.
    pub fn now(&mut self, shown: bool) -> Option<bool> {
        (shown != self.applied).then(|| {
            self.applied = shown;
            shown
        })
    }
}

/// The circle's pointer: where the mouse is, whether a press began on the circle's target, and
/// the finger that touched it. A click toggles when the button is pressed and released on the
/// target (a press that slides off and is released elsewhere does nothing, as with any button);
/// a tap likewise, one finger at a time. A press elsewhere is not the circle's: the window gives
/// the shell its focus as before.
#[derive(Clone, Debug)]
pub struct Toggle {
    scale: f64,
    /// The mouse's last place, in physical pixels; none until it moved over the surface, or
    /// after it left.
    at: Option<(f64, f64)>,
    hovering: bool,
    /// A press of the main button began on the target.
    armed: bool,
    /// The finger whose touch began on the target.
    finger: Option<u64>,
}

impl Toggle {
    pub fn new(scale: f64) -> Self {
        Toggle {
            scale: scale_of(scale),
            at: None,
            hovering: false,
            armed: false,
            finger: None,
        }
    }

    /// The surface's scale changed (another monitor, a browser's zoom).
    pub fn set_scale(&mut self, scale: f64) {
        self.scale = scale_of(scale);
    }

    pub fn circle(&self) -> Circle {
        circle(self.scale)
    }

    /// Whether the mouse is over the circle's target now.
    pub fn hovering(&self) -> bool {
        self.hovering
    }

    /// Whether a press or a finger that began on the target is held now (its release decides).
    pub fn held(&self) -> bool {
        self.armed || self.finger.is_some()
    }

    fn on_target(&self, (x, y): (f64, f64)) -> bool {
        self.circle().hit(x, y)
    }

    fn hover_now(&mut self) -> Option<bool> {
        let over = self.at.is_some_and(|at| self.on_target(at));
        (over != self.hovering).then(|| {
            self.hovering = over;
            over
        })
    }

    /// The mouse moved to (`x`, `y`), in physical pixels.
    pub fn moved(&mut self, x: f64, y: f64) -> Outcome {
        self.at = Some((x, y));
        Outcome {
            hover: self.hover_now(),
            ..Outcome::default()
        }
    }

    /// The mouse left the surface: a press that began on the target is given up.
    pub fn left(&mut self) -> Outcome {
        self.at = None;
        self.armed = false;
        Outcome {
            hover: self.hover_now(),
            ..Outcome::default()
        }
    }

    /// The main button was pressed where the mouse is.
    pub fn pressed(&mut self) -> Outcome {
        self.armed = self.at.is_some_and(|at| self.on_target(at));
        Outcome::default()
    }

    /// The main button was released where the mouse is: a press that began on the target and
    /// ends on it toggles.
    pub fn released(&mut self) -> Outcome {
        let began_here = std::mem::take(&mut self.armed);
        let ends_here = self.at.is_some_and(|at| self.on_target(at));
        Outcome {
            toggle: began_here && ends_here,
            ..Outcome::default()
        }
    }

    /// A finger touched the surface at (`x`, `y`): one that lands on the target is followed,
    /// unless another finger is followed already.
    pub fn touch_started(&mut self, finger: u64, x: f64, y: f64) -> Outcome {
        if self.finger.is_none() && self.on_target((x, y)) {
            self.finger = Some(finger);
        }
        Outcome::default()
    }

    /// A finger was lifted at (`x`, `y`): the followed one lifted on the target toggles.
    pub fn touch_ended(&mut self, finger: u64, x: f64, y: f64) -> Outcome {
        if self.finger != Some(finger) {
            return Outcome::default();
        }
        self.finger = None;
        Outcome {
            toggle: self.on_target((x, y)),
            ..Outcome::default()
        }
    }

    /// A touch was cancelled (the system took it: a gesture, a palm): the followed finger is no
    /// longer followed, and nothing toggles.
    pub fn touch_cancelled(&mut self, finger: u64) -> Outcome {
        if self.finger == Some(finger) {
            self.finger = None;
        }
        Outcome::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCALES: [f64; 6] = [1.0, 1.25, 1.5, 1.75, 2.0, 3.0];

    #[test]
    fn the_circle_is_12_logical_pixels_across_its_centre_10_from_the_left_and_14_from_the_top() {
        for s in SCALES {
            let c = circle(s);
            assert!((c.r * 2.0 - 12.0 * s).abs() < 1e-9, "{s}");
            assert!((c.x - 10.0 * s).abs() < 1e-9, "{s}");
            assert!((c.y - 14.0 * s).abs() < 1e-9, "{s}");
            // the target: a 30 px square centred on it, clamped to the surface's corner
            assert!((c.half * 2.0 - 30.0 * s).abs() < 1e-9, "{s}");
            let (l, t, r, b) = c.target();
            assert_eq!((l, t), (0.0, 0.0), "{s}");
            assert!(
                (r - 25.0 * s).abs() < 1e-9 && (b - 29.0 * s).abs() < 1e-9,
                "{s}"
            );
            // the text starts below the target and a 6 px gap: never under either
            let top = f64::from(text_top_px(s));
            assert!(top >= b + 5.5 * s, "{s}: {top}");
            assert!(top <= b + 6.5 * s, "{s}: {top}, no more room than the gap");
        }
        assert_eq!(text_top_px(1.0), 35);
        assert_eq!(text_top_px(2.0), 70);
        assert_eq!(text_top_px(1.25), 44);
        // a scale that is not a number is taken as 1
        assert_eq!(circle(f64::NAN), circle(1.0));
        assert_eq!(circle(0.0), circle(1.0));
        assert_eq!(text_top_px(-2.0), 35);
    }

    #[test]
    fn the_circle_sits_lower_than_it_is_far_from_the_left_and_the_text_stays_below_it() {
        // 0.22.5, the user: "More from the top only": 14 down, 10 across, at every scale
        for s in [1.0, 1.25, 2.0, 3.0] {
            let c = circle(s);
            assert!((c.x - 10.0 * s).abs() < 1e-9, "{s}: x {}", c.x);
            assert!((c.y - 14.0 * s).abs() < 1e-9, "{s}: y {}", c.y);
            assert!(c.y > c.x, "{s}: further from the top than from the left");
            // the text never starts above the target's bottom and the gap
            let (_, _, _, bottom) = c.target();
            let top = f64::from(text_top_px(s));
            assert!(top >= bottom + GAP_PX * s, "{s}: {top} < {bottom} + gap");
            assert!(top >= c.y + c.r, "{s}: the text under the circle");
        }
    }

    #[test]
    fn a_point_hits_the_target_square_and_nothing_past_it() {
        let c = circle(1.0); // centre 10,14, radius 6; the target 0,0 to 25,29
        assert!(c.hit(10.0, 14.0));
        assert!(c.hit(0.0, 0.0), "the surface's corner is the target's");
        assert!(c.hit(25.0, 29.0) && c.hit(25.0, 0.0) && c.hit(0.0, 29.0));
        // a square: its corner beyond the circle is still in it
        assert!(c.hit(24.0, 28.0));
        assert!(!c.hit(25.5, 14.0) && !c.hit(10.0, 29.5));
        assert!(!c.hit(-0.5, 14.0) && !c.hit(10.0, -0.5), "off the surface");
        let c2 = circle(2.0); // centre 20,28; the target to 50,58
        assert!(c2.hit(50.0, 58.0) && !c2.hit(50.5, 28.0) && !c2.hit(20.0, 58.5));
    }

    fn toggle_at(s: f64) -> Toggle {
        Toggle::new(s)
    }

    #[test]
    fn a_click_on_the_target_toggles_at_every_scale_and_one_beside_it_does_not() {
        for s in SCALES {
            let c = circle(s);
            let mut t = toggle_at(s);
            // on the circle, in the target's far corner, at the surface's corner
            for (x, y) in [(c.x, c.y), (24.5 * s, 28.5 * s), (0.0, 0.0), (c.x, 1.0)] {
                t.moved(x, y);
                t.pressed();
                assert!(t.held(), "{s} {x},{y}");
                let up = t.released();
                assert!(up.toggle && !t.held(), "{s} {x},{y}");
            }
            // just past the target, on the text's first row, far away
            for (x, y) in [
                (25.0 * s + 1.0, c.y),
                (c.x, 29.0 * s + 1.0),
                (c.x, f64::from(text_top_px(s)) + 2.0),
                (500.0 * s, 300.0 * s),
            ] {
                t.moved(x, y);
                t.pressed();
                assert!(!t.held(), "{s} {x},{y}");
                assert_eq!(t.released(), Outcome::default(), "{s} {x},{y}");
            }
        }
    }

    #[test]
    fn a_click_at_scale_1_s_place_misses_at_scale_1_and_hits_at_2_where_the_target_is_larger() {
        // 40,40 is past the target at scale 1 (to 25,29) and inside it at 2 (to 50,58)
        let mut t = toggle_at(1.0);
        t.moved(40.0, 40.0);
        t.pressed();
        assert!(!t.released().toggle);
        t.set_scale(2.0);
        t.moved(40.0, 40.0);
        t.pressed();
        assert!(t.released().toggle);
    }

    #[test]
    fn a_press_that_slides_off_or_begins_elsewhere_does_not_toggle() {
        let mut t = toggle_at(1.0);
        t.moved(10.0, 10.0);
        t.pressed();
        assert!(t.held());
        t.moved(200.0, 200.0);
        let up = t.released();
        assert!(
            !up.toggle && !t.held(),
            "the circle's press, ended elsewhere"
        );
        // pressed elsewhere, released on the circle
        t.moved(200.0, 200.0);
        t.pressed();
        assert!(!t.held());
        t.moved(10.0, 10.0);
        assert_eq!(t.released(), Outcome::default());
        // pressed on it, the mouse left the surface, came back and was released on it
        t.pressed();
        t.left();
        t.moved(10.0, 10.0);
        assert!(!t.released().toggle);
        // a press before the mouse ever moved is nowhere
        let mut fresh = toggle_at(1.0);
        fresh.pressed();
        assert!(!fresh.held() && !fresh.released().toggle);
    }

    #[test]
    fn the_pointer_shows_the_hand_over_the_target_and_says_so_only_on_a_change() {
        let mut t = toggle_at(1.5);
        let c = t.circle();
        assert_eq!(t.moved(300.0, 300.0).hover, None);
        assert_eq!(t.moved(c.x, c.y).hover, Some(true));
        assert!(t.hovering());
        assert_eq!(t.moved(c.x + 1.0, c.y).hover, None);
        // past the circle, still in the target: the hand stays
        assert_eq!(t.moved(c.x + c.r + 2.0, c.y).hover, None);
        assert_eq!(t.moved(c.x + c.half + 2.0, c.y).hover, Some(false));
        t.moved(c.x, c.y);
        assert_eq!(t.left().hover, Some(false));
        assert_eq!(t.left().hover, None);
        // a smaller scale moves the target away from where the mouse stays
        t.moved(30.0, 30.0);
        assert!(t.hovering());
        t.set_scale(0.5);
        assert_eq!(t.moved(30.0, 30.0).hover, Some(false));
    }

    #[test]
    fn a_tap_toggles_on_the_target_one_finger_at_a_time() {
        for s in SCALES {
            let c = circle(s);
            let mut t = toggle_at(s);
            // past the circle's edge, in the target: a finger hits, as the mouse does
            let (x, y) = (c.x + c.r + 4.0 * s, c.y);
            t.touch_started(1, x, y);
            assert!(t.held(), "{s}");
            // a second finger on the circle is not followed: its lift does nothing
            t.touch_started(2, c.x, c.y);
            assert_eq!(t.touch_ended(2, c.x, c.y), Outcome::default());
            assert!(t.held(), "{s}");
            assert!(t.touch_ended(1, c.x, c.y).toggle, "{s}");
            assert!(!t.held(), "{s}");
            // a tap whose finger slid off the target
            t.touch_started(3, c.x, c.y);
            let off = t.touch_ended(3, 25.0 * s + 2.0, c.y);
            assert!(!off.toggle && !t.held(), "{s}");
            // a tap past the target
            t.touch_started(4, 25.0 * s + 2.0, c.y);
            assert!(!t.held(), "{s}");
            assert!(!t.touch_ended(4, c.x, c.y).toggle, "{s}");
        }
    }

    #[test]
    fn a_cancelled_touch_toggles_nothing_and_frees_the_circle_for_the_next() {
        let mut t = toggle_at(1.0);
        t.touch_started(7, 10.0, 10.0);
        assert_eq!(t.touch_cancelled(7), Outcome::default());
        assert!(!t.touch_ended(7, 10.0, 10.0).toggle);
        t.touch_started(8, 10.0, 10.0);
        assert!(t.held());
        assert!(t.touch_ended(8, 10.0, 10.0).toggle);
    }

    #[test]
    fn a_gate_follows_the_overlay_and_is_set_only_when_it_changes() {
        let mut f = Follow::new(SHOWN_AT_START);
        assert_eq!(f.now(false), None, "made as for a hidden overlay");
        assert_eq!(f.now(true), Some(true));
        assert_eq!(f.now(true), None, "set once, not at every frame");
        assert_eq!(f.now(false), Some(false));
        assert_eq!(f.now(false), None);
        let mut shown = Follow::new(true);
        assert_eq!(shown.now(false), Some(false));
    }

    #[test]
    fn the_shortcut_is_ctrl_shift_and_the_key_left_of_1_and_nothing_else() {
        assert!(is_shortcut("Backquote", true, true, false, false));
        assert!(!is_shortcut("Backquote", true, false, false, false));
        assert!(!is_shortcut("Backquote", false, true, false, false));
        assert!(!is_shortcut("Backquote", true, true, true, false));
        assert!(!is_shortcut("Backquote", true, true, false, true));
        assert!(!is_shortcut("KeyO", true, true, false, false));
        assert!(!is_shortcut("", true, true, false, false));
    }
}
