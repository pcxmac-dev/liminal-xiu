//! The circle in the upper-left corner of Xiu's surface (0.22.4): clicked, tapped, or reached by
//! its shortcut, it shows or hides the terminal overlay, the shell's text layer (the banner, the
//! prompt, what commands printed, the cursor); the animation behind it stays. It is always drawn,
//! filled while the overlay is shown and a ring while it is hidden (xiu-render's `toggle`).
//!
//! Everything here is plain Rust, the same natively and in a browser, and tested without either:
//! where the circle is at a scale ([`circle`]), how far down the text starts so nothing is drawn
//! under it ([`text_top_px`]), whether a point is on it ([`Circle::hit`]), and what the pointer
//! (a mouse, a pen, a finger) does to it ([`Toggle`]). The overlay's state, and the gate that
//! keeps keys from the shell while it is hidden, are the shell's (`Shell::overlay`).
//!
//! The state is per window (or page): it is not kept for the next run.

/// The circle's diameter at scale 1, in pixels (logical pixels: CSS pixels in a browser).
pub const DIAMETER_PX: f64 = 28.0;

/// Its distance from the surface's top and left edges at scale 1: the text's own margin, so its
/// left edge lines up with the text's.
pub const EDGE_PX: f64 = 6.0;

/// The space between the circle's bottom and the text's first row at scale 1.
pub const GAP_PX: f64 = 6.0;

/// How far past its edge a finger still hits it, at scale 1: a 28 px circle is a small target
/// for a finger, so a touch has 40 px across (the band reserved above the text).
pub const TOUCH_SLOP_PX: f64 = 6.0;

/// The shortcut that shows or hides the overlay: Ctrl+Shift and the key left of 1 (its physical
/// key, `KeyboardEvent.code` "Backquote": ` on a US keyboard, wherever a layout puts its own
/// letter there). Nothing at the prompt uses Ctrl+Shift, and no browser takes this one. A key an
/// input method has is never the shortcut (natively and in a browser alike). On a Japanese (JIS)
/// keyboard that key is 半角/全角, which switches the input method itself, so there the shortcut
/// may not reach Xiu: the circle and the `overlay` command still do.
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

/// The circle, in physical pixels: its centre and radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    pub x: f64,
    pub y: f64,
    pub r: f64,
}

impl Circle {
    /// Whether the point (`x`, `y`), in physical pixels, is on the circle, or within `slop`
    /// pixels past its edge.
    pub fn hit(&self, x: f64, y: f64, slop: f64) -> bool {
        let (dx, dy) = (x - self.x, y - self.y);
        let reach = self.r + slop.max(0.0);
        dx * dx + dy * dy <= reach * reach
    }
}

/// The circle on a surface at `scale` (a monitor's scale factor, a browser's devicePixelRatio).
pub fn circle(scale: f64) -> Circle {
    let s = scale_of(scale);
    let r = DIAMETER_PX / 2.0 * s;
    let at = EDGE_PX * s + r;
    Circle { x: at, y: at, r }
}

/// Where the text's first row starts at `scale`, in physical pixels: below the circle and its
/// gap, so no text is ever drawn under the circle (also when the view is scrolled).
pub fn text_top_px(scale: f64) -> u32 {
    ((EDGE_PX + DIAMETER_PX + GAP_PX) * scale_of(scale)).round() as u32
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
    /// The pointer came onto the circle (true: show the hand) or left it (false: the default
    /// pointer); none when that did not change.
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
    /// A gate set as for `shown` already (as the window or the textarea was made).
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

/// The circle's pointer: where the mouse is, whether a press began on the circle, and the finger
/// that touched it. A click toggles when the button is pressed and released on the circle (a
/// press that slides off and is released elsewhere does nothing, as with any button); a tap
/// likewise for one finger, with [`TOUCH_SLOP_PX`] more room. A press elsewhere is not the
/// circle's: the window gives the shell its focus as before.
#[derive(Clone, Debug)]
pub struct Toggle {
    scale: f64,
    /// The mouse's last place, in physical pixels; none until it moved over the surface, or
    /// after it left.
    at: Option<(f64, f64)>,
    hovering: bool,
    /// A press of the main button began on the circle.
    armed: bool,
    /// The finger whose touch began on the circle.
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

    /// Whether the mouse is over the circle now.
    pub fn hovering(&self) -> bool {
        self.hovering
    }

    /// Whether a press or a finger that began on the circle is held now (its release decides).
    pub fn held(&self) -> bool {
        self.armed || self.finger.is_some()
    }

    fn on_circle(&self, (x, y): (f64, f64), slop_px: f64) -> bool {
        self.circle().hit(x, y, slop_px * self.scale)
    }

    fn hover_now(&mut self) -> Option<bool> {
        let over = self.at.is_some_and(|at| self.on_circle(at, 0.0));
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

    /// The mouse left the surface: a press that began on the circle is given up.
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
        self.armed = self.at.is_some_and(|at| self.on_circle(at, 0.0));
        Outcome::default()
    }

    /// The main button was released where the mouse is: a press that began on the circle and
    /// ends on it toggles.
    pub fn released(&mut self) -> Outcome {
        let began_here = std::mem::take(&mut self.armed);
        let ends_here = self.at.is_some_and(|at| self.on_circle(at, 0.0));
        Outcome {
            toggle: began_here && ends_here,
            ..Outcome::default()
        }
    }

    /// A finger touched the surface at (`x`, `y`): one that lands on the circle (or within its
    /// slop) is followed, unless another finger is followed already.
    pub fn touch_started(&mut self, finger: u64, x: f64, y: f64) -> Outcome {
        if self.finger.is_none() && self.on_circle((x, y), TOUCH_SLOP_PX) {
            self.finger = Some(finger);
        }
        Outcome::default()
    }

    /// A finger was lifted at (`x`, `y`): the followed one lifted on the circle toggles.
    pub fn touch_ended(&mut self, finger: u64, x: f64, y: f64) -> Outcome {
        if self.finger != Some(finger) {
            return Outcome::default();
        }
        self.finger = None;
        Outcome {
            toggle: self.on_circle((x, y), TOUCH_SLOP_PX),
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
    fn the_circle_is_28_logical_pixels_across_6_from_the_corner_at_every_scale() {
        for s in SCALES {
            let c = circle(s);
            assert!((c.r * 2.0 - 28.0 * s).abs() < 1e-9, "{s}");
            assert!((c.x - (6.0 + 14.0) * s).abs() < 1e-9, "{s}");
            assert_eq!(c.x, c.y);
            // the text starts below it and its gap
            let top = f64::from(text_top_px(s));
            assert!(top >= c.y + c.r + 5.0 * s, "{s}: {top}");
        }
        assert_eq!(text_top_px(1.0), 40);
        assert_eq!(text_top_px(2.0), 80);
        assert_eq!(text_top_px(1.25), 50);
        // a scale that is not a number is taken as 1
        assert_eq!(circle(f64::NAN), circle(1.0));
        assert_eq!(circle(0.0), circle(1.0));
        assert_eq!(text_top_px(-2.0), 40);
    }

    #[test]
    fn a_point_hits_the_circle_inside_its_edge_and_a_finger_a_little_past_it() {
        let c = circle(1.0); // centre 20,20, radius 14
        assert!(c.hit(20.0, 20.0, 0.0));
        assert!(c.hit(34.0, 20.0, 0.0)); // on its edge
        assert!(!c.hit(34.5, 20.0, 0.0));
        // the corner of its square is not on the circle
        assert!(!c.hit(7.0, 7.0, 0.0));
        assert!(c.hit(39.9, 20.0, 6.0) && !c.hit(40.1, 20.0, 6.0));
        assert!(!c.hit(20.0, 20.0 + 14.5, -3.0), "a negative slop is none");
    }

    fn toggle_at(s: f64) -> Toggle {
        Toggle::new(s)
    }

    #[test]
    fn a_click_on_the_circle_toggles_at_every_scale_and_one_beside_it_does_not() {
        for s in SCALES {
            let c = circle(s);
            let mut t = toggle_at(s);
            // in the middle, and just inside its edge on a diagonal
            for (x, y) in [
                (c.x, c.y),
                (c.x + c.r * 0.7, c.y + c.r * 0.7),
                (c.x - c.r + 0.5, c.y),
            ] {
                t.moved(x, y);
                t.pressed();
                assert!(t.held(), "{s} {x},{y}");
                let up = t.released();
                assert!(up.toggle && !t.held(), "{s} {x},{y}");
            }
            // just past its edge, in its square's corner, on the text below, far away
            for (x, y) in [
                (c.x + c.r + 1.0, c.y),
                (c.x - c.r * 0.8, c.y - c.r * 0.8),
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
    fn a_click_at_scale_1_s_place_misses_at_scale_2_where_the_circle_is_twice_as_far() {
        // 36,36 is past the circle's edge at scale 1 (centre 20, radius 14) and inside it at 2
        let mut t = toggle_at(1.0);
        t.moved(36.0, 36.0);
        t.pressed();
        assert!(!t.released().toggle);
        t.set_scale(2.0);
        t.moved(36.0, 36.0);
        t.pressed();
        assert!(t.released().toggle);
    }

    #[test]
    fn a_press_that_slides_off_or_begins_elsewhere_does_not_toggle() {
        let mut t = toggle_at(1.0);
        t.moved(20.0, 20.0);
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
        t.moved(20.0, 20.0);
        assert_eq!(t.released(), Outcome::default());
        // pressed on it, the mouse left the surface, came back and was released on it
        t.pressed();
        t.left();
        t.moved(20.0, 20.0);
        assert!(!t.released().toggle);
        // a press before the mouse ever moved is nowhere
        let mut fresh = toggle_at(1.0);
        fresh.pressed();
        assert!(!fresh.held() && !fresh.released().toggle);
    }

    #[test]
    fn the_pointer_shows_the_hand_over_the_circle_and_says_so_only_on_a_change() {
        let mut t = toggle_at(1.5);
        let c = t.circle();
        assert_eq!(t.moved(300.0, 300.0).hover, None);
        assert_eq!(t.moved(c.x, c.y).hover, Some(true));
        assert!(t.hovering());
        assert_eq!(t.moved(c.x + 1.0, c.y).hover, None);
        assert_eq!(t.moved(c.x + c.r + 2.0, c.y).hover, Some(false));
        t.moved(c.x, c.y);
        assert_eq!(t.left().hover, Some(false));
        assert_eq!(t.left().hover, None);
        // a smaller scale moves the circle away from where the mouse stays
        t.moved(c.x, c.y);
        t.set_scale(0.5);
        assert_eq!(t.moved(c.x, c.y).hover, Some(false));
    }

    #[test]
    fn a_tap_toggles_with_a_little_more_room_and_one_finger_at_a_time() {
        for s in SCALES {
            let c = circle(s);
            let mut t = toggle_at(s);
            // just past the edge: a mouse misses, a finger hits
            let (x, y) = (c.x + c.r + 4.0 * s, c.y);
            t.moved(x, y);
            t.pressed();
            assert!(!t.released().toggle, "{s}");
            t.touch_started(1, x, y);
            assert!(t.held(), "{s}");
            // a second finger on the circle is not followed: its lift does nothing
            t.touch_started(2, c.x, c.y);
            assert_eq!(t.touch_ended(2, c.x, c.y), Outcome::default());
            assert!(t.held(), "{s}");
            assert!(t.touch_ended(1, c.x, c.y).toggle, "{s}");
            assert!(!t.held(), "{s}");
            // a tap whose finger slid off
            t.touch_started(3, c.x, c.y);
            let off = t.touch_ended(3, c.x + c.r + 10.0 * s, c.y);
            assert!(!off.toggle && !t.held(), "{s}");
            // a tap past the slop
            t.touch_started(4, c.x + c.r + 7.0 * s, c.y);
            assert!(!t.held(), "{s}");
            assert!(!t.touch_ended(4, c.x, c.y).toggle, "{s}");
        }
    }

    #[test]
    fn a_cancelled_touch_toggles_nothing_and_frees_the_circle_for_the_next() {
        let mut t = toggle_at(1.0);
        t.touch_started(7, 20.0, 20.0);
        assert_eq!(t.touch_cancelled(7), Outcome::default());
        assert!(!t.touch_ended(7, 20.0, 20.0).toggle);
        t.touch_started(8, 20.0, 20.0);
        assert!(t.held());
        assert!(t.touch_ended(8, 20.0, 20.0).toggle);
    }

    #[test]
    fn a_gate_follows_the_overlay_and_is_set_only_when_it_changes() {
        let mut f = Follow::new(true);
        assert_eq!(f.now(true), None, "made as for a shown overlay");
        assert_eq!(f.now(false), Some(false));
        assert_eq!(f.now(false), None, "set once, not at every frame");
        assert_eq!(f.now(true), Some(true));
        assert_eq!(f.now(true), None);
        let mut hidden = Follow::new(false);
        assert_eq!(hidden.now(true), Some(true));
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
