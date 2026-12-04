//! The background schemes compiled into this Xiu (0.22.5; the user, 2026-12-03: "lets create a
//! plugin called demos for the terminal, and they will be different render schemes, that are
//! selectable"). Each plug-in's `register` adds its own schemes to xiu-scheme's registry, in the
//! order below; the first is drawn until the shell's `scheme set` chooses another, for the
//! session. plugin-xiu-demos brings two (0.22.8, its 0.3.0; the user: "then lets split the ball
//! from mystify and have them as two schemes", "lets have the ball as the first scheme"): `ball`,
//! the default, a padded soccer ball bouncing in an invisible cube behind the window that ripples
//! where it hits, and `mystify`, Mystify's lines, as Xiu drew them itself before.

use xiu_render::paint::{Schemes, TextShown};
use xiu_scheme::Registry;

/// Every scheme this Xiu has, the one drawn first first.
pub fn registry() -> Registry {
    Registry::new().with(xiu_demos::register)
}

/// The plug-ins told before every frame whether the shell's text is shown over their schemes
/// (0.22.6): xiu-scheme at the commit they build against has no word for it, so each takes it
/// through a function of its own. plugin-xiu-demos dims its ball and its ripples under the text.
pub const TEXT_LISTENERS: &[TextShown] = &[xiu_demos::set_text_shown];

/// A plug-in's own way of hearing the display's refresh, in seconds (none: not known).
#[cfg(not(target_arch = "wasm32"))]
pub type Refresh = fn(Option<f64>);

/// The plug-ins told the display's refresh (0.22.8), like the text outside xiu-scheme's
/// interface: plugin-xiu-demos's ball judges its late frames against it. The window tells them
/// its monitor's rate when it opens and whenever it may be on another monitor ([`tell_refresh`]);
/// a browser has no way to say its display's rate, so the page leaves it unsaid (none).
#[cfg(not(target_arch = "wasm32"))]
pub const REFRESH_LISTENERS: &[Refresh] = &[xiu_demos::set_refresh];

/// A display's refresh length in seconds from its rate in millihertz (winit's
/// `MonitorHandle::refresh_rate_millihertz`, the monitor's current video mode's): none when the
/// monitor says none or 0.
#[cfg(not(target_arch = "wasm32"))]
pub fn refresh_seconds(millihertz: Option<u32>) -> Option<f64> {
    millihertz
        .filter(|&mhz| mhz > 0)
        .map(|mhz| 1000.0 / f64::from(mhz))
}

/// Tells every plug-in of [`REFRESH_LISTENERS`] the refresh of a monitor whose rate is
/// `millihertz` (none: not known); what it told them, in seconds.
#[cfg(not(target_arch = "wasm32"))]
pub fn tell_refresh(millihertz: Option<u32>) -> Option<f64> {
    let seconds = refresh_seconds(millihertz);
    for tell in REFRESH_LISTENERS {
        tell(seconds);
    }
    seconds
}

/// When the window asks its monitor's rate again (0.22.8 review). Some systems name the
/// monitor only once the window is on the screen: under Wayland a surface has entered no output
/// until it is mapped, and entering one sends no event (winit has no `Moved` there), so the rate
/// asked at the open is none. While the monitor has said no rate, each of the next
/// [`RefreshAsk::FRAMES`] drawn frames asks again; an event that may change the monitor (the
/// reveal, a move, a resize, a change of scale, the window seen again) starts them over. Once a
/// rate is heard, frames ask no more. A rate is said to the plug-ins only when it changed.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshAsk {
    /// The rate last said, in millihertz (none: not yet; `Some(None)`: the monitor said none).
    told: Option<Option<u32>>,
    /// The drawn frames that may still ask while no rate is known.
    frames_left: u32,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for RefreshAsk {
    fn default() -> Self {
        RefreshAsk {
            told: None,
            frames_left: Self::FRAMES,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl RefreshAsk {
    /// About two seconds of frames at 60 Hz: long enough for a compositor to say where the
    /// window is, short enough that a monitor with no rate is not asked every frame.
    pub const FRAMES: u32 = 120;

    /// An event that may have put the window on another monitor: the frames ask again.
    pub fn rearm(&mut self) {
        self.frames_left = Self::FRAMES;
    }

    /// Whether a drawn frame asks the monitor: only while no rate is known, a limited number
    /// of times.
    pub fn after_frame(&mut self) -> bool {
        if matches!(self.told, Some(Some(_))) || self.frames_left == 0 {
            return false;
        }
        self.frames_left -= 1;
        true
    }

    /// Whether the rate just read is news for the plug-ins (none was said yet, or it changed);
    /// remembered.
    pub fn heard(&mut self, rate: Option<u32>) -> bool {
        if self.told == Some(rate) {
            return false;
        }
        self.told = Some(rate);
        true
    }
}

/// What the window, the page and a snapshot hand the painter: the registry and its listeners
/// together, so none of them draws the schemes without telling them about the text.
pub fn compiled() -> Schemes {
    Schemes {
        registry: registry(),
        text_listeners: TEXT_LISTENERS.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_ball_is_drawn_first_and_mystify_is_there_too() {
        let r = super::registry();
        assert_eq!(r.default_name(), Some("ball"));
        let names: Vec<&str> = r.names().iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["ball", "mystify"]);
        assert!(r.entries().iter().all(|e| xiu_scheme::valid_name(e.name)));
        // what each entry makes is the scheme it names
        for e in r.entries() {
            let made = (e.make)(xiu_scheme::SEED);
            assert_eq!(made.name(), e.name);
            assert_eq!(made.description(), e.description);
        }
    }

    #[test]
    fn plugin_xiu_demos_hears_whether_the_text_is_shown() {
        // what the painter does before every frame (xiu_render::paint::run_scheme), with the
        // listeners the window, the page and a snapshot hand it (compiled)
        let compiled = super::compiled();
        assert_eq!(compiled.registry.names(), super::registry().names());
        for shown in [true, false, true, false] {
            xiu_render::paint::run_scheme(&compiled.text_listeners, shown, (1, 1), 1.0, |_| {});
            assert_eq!(xiu_demos::text_shown(), shown);
        }
    }

    #[test]
    fn a_monitors_rate_is_a_refresh_length_and_plugin_xiu_demos_hears_it() {
        assert_eq!(super::refresh_seconds(Some(60_000)), Some(1.0 / 60.0));
        assert_eq!(super::refresh_seconds(Some(144_000)), Some(1.0 / 144.0));
        let fractional = super::refresh_seconds(Some(59_940)).unwrap();
        assert!((fractional - 1.0 / 59.94).abs() < 1e-12);
        assert_eq!(super::refresh_seconds(Some(0)), None);
        assert_eq!(super::refresh_seconds(None), None);
        // told: the plug-in's ball reads it at its next step; a monitor that says nothing
        // leaves it unknown (the ball then judges by the frames alone)
        let before = xiu_demos::refresh();
        assert_eq!(super::tell_refresh(Some(120_000)), Some(1.0 / 120.0));
        assert_eq!(xiu_demos::refresh(), Some(1.0 / 120.0));
        assert_eq!(super::tell_refresh(None), None);
        assert_eq!(xiu_demos::refresh(), None);
        xiu_demos::set_refresh(before);
    }

    #[test]
    fn a_monitor_that_names_no_rate_at_the_open_is_asked_again_by_the_frames() {
        // Wayland: no output entered at the open, so none; a later frame hears the rate
        let mut ask = super::RefreshAsk::default();
        assert!(ask.heard(None), "the first answer is always said");
        assert!(!ask.heard(None), "the same answer is not said twice");
        let mut asked = 0;
        while ask.after_frame() {
            asked += 1;
        }
        assert_eq!(
            asked,
            super::RefreshAsk::FRAMES,
            "the frames ask a limited number of times"
        );
        assert!(!ask.after_frame());
        // a reveal, move, resize, scale or the window seen again starts them over
        ask.rearm();
        assert!(ask.after_frame());
        assert!(ask.heard(Some(60_000)), "the rate, once heard, is said");
        assert!(!ask.after_frame(), "a known rate is not asked per frame");
        ask.rearm();
        assert!(
            !ask.after_frame(),
            "nor after an event; the event itself asks"
        );
        assert!(!ask.heard(Some(60_000)));
        assert!(ask.heard(Some(144_000)), "another monitor's rate is said");
    }
}
