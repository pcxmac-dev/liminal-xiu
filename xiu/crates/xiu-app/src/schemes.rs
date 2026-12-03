//! The background schemes compiled into this Xiu (0.22.5; the user, 2026-12-03: "lets create a
//! plugin called demos for the terminal, and they will be different render schemes, that are
//! selectable"). Each plug-in's `register` adds its own schemes to xiu-scheme's registry, in the
//! order below; the first is drawn until the shell's `scheme set` chooses another, for the
//! session. plugin-xiu-demos brings `mystify`: Mystify's lines, as Xiu drew them itself before,
//! and a padded soccer ball bouncing in an invisible cube behind the window that ripples where it
//! hits.

use xiu_render::paint::TextShown;
use xiu_scheme::Registry;

/// Every scheme this Xiu has, the one drawn first first.
pub fn registry() -> Registry {
    Registry::new().with(xiu_demos::register)
}

/// The plug-ins told before every frame whether the shell's text is shown over their schemes
/// (0.22.6): xiu-scheme at the commit they build against has no word for it, so each takes it
/// through a function of its own. plugin-xiu-demos dims its ball and its ripples under the text.
pub const TEXT_LISTENERS: &[TextShown] = &[xiu_demos::set_text_shown];

#[cfg(test)]
mod tests {
    #[test]
    fn mystify_is_there_and_drawn_first() {
        let r = super::registry();
        assert_eq!(r.default_name(), Some("mystify"));
        assert!(r.entries().iter().all(|e| xiu_scheme::valid_name(e.name)));
        // what the entry makes is the scheme it names
        let made = (r.entries()[0].make)(xiu_scheme::SEED);
        assert_eq!(made.name(), "mystify");
        assert_eq!(made.description(), r.entries()[0].description);
    }

    #[test]
    fn plugin_xiu_demos_hears_whether_the_text_is_shown() {
        // what the painter does before every frame (xiu_render::paint::tell_text_shown)
        xiu_render::paint::tell_text_shown(super::TEXT_LISTENERS, true);
        assert!(xiu_demos::text_shown());
        xiu_render::paint::tell_text_shown(super::TEXT_LISTENERS, false);
        assert!(!xiu_demos::text_shown());
    }
}
