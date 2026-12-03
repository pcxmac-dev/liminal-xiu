//! The background schemes compiled into this Xiu (0.22.5; the user, 2026-12-03: "lets create a
//! plugin called demos for the terminal, and they will be different render schemes, that are
//! selectable"). Each plug-in's `register` adds its own schemes to xiu-scheme's registry, in the
//! order below; the first is drawn until the shell's `scheme set` chooses another, for the
//! session. plugin-xiu-demos brings `mystify`: Mystify's lines, as Xiu drew them itself before,
//! and a padded soccer ball bouncing in an invisible cube behind the window that ripples where it
//! hits.

use xiu_scheme::Registry;

/// Every scheme this Xiu has, the one drawn first first.
pub fn registry() -> Registry {
    Registry::new().with(xiu_demos::register)
}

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
}
