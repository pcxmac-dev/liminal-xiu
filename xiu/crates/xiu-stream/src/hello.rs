//! The hellos (design §4.4: "the host says hello at once; the client checks the protocol and version, then says its
//! own hello within 5 s"): the protocol's check, the capability lists and what both agree, and the deadlines.
//!
//! **Capabilities** (objects' design §15, 2.1): both hellos carry a list of names, empty in 0.23. A name this build
//! does not know is ignored, so an older side meets a newer one and the stream runs. A capability names the reserved
//! types it brings (objects' 0x09 to 0x0F and 0x88 to 0x8F, later); a reserved type is decoded only when both lists
//! name a capability that brings it ([`Agreed`]). The window and the pty host ship apart (the host inside WSL at
//! step W), so a later addition arrives agreed or not at all, never misread.
//!
//! **Versions:** the protocol must be the same on both sides, or the stream is refused in words. The version is told
//! (the tab's chrome and the `pty.host` record name both) and does not refuse by itself: 0.23's pty host and window
//! are built from one tag, and a protocol change is what makes them unable to talk.

use std::time::Duration;

use crate::Refused;

/// Protocol 2 requires a signed spawn token. There is no unsigned protocol-1 fallback.
pub const PROTOCOL: u16 = 2;

/// The capabilities this build speaks, each with the reserved types it brings: none in 0.23.
pub const CAPABILITIES: &[(&str, &[u8])] = &[];

/// How long the client waits for the host's hello (WSL may be booting): "starting WSL Ubuntu…" meanwhile.
pub const HOST_HELLO_WAIT: Duration = Duration::from_secs(30);
/// How long the host waits for the client's hello after its own.
pub const CLIENT_HELLO_WAIT: Duration = Duration::from_secs(5);

/// The names this build offers in its hello: those of [`CAPABILITIES`].
pub fn offered() -> Vec<String> {
    CAPABILITIES.iter().map(|(n, _)| n.to_string()).collect()
}

/// The other side's protocol, checked.
pub fn check_protocol(theirs: u16) -> Result<(), Refused> {
    if theirs == PROTOCOL {
        Ok(())
    } else {
        Err(Refused::Protocol(theirs))
    }
}

/// The reserved types both hellos agreed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agreed {
    types: Vec<u8>,
    names: Vec<String>,
}

impl Agreed {
    /// Nothing agreed: before the hellos, and in 0.23.
    pub fn none() -> Agreed {
        Agreed::default()
    }

    /// What `ours` and `theirs` agree, by `table` (this build's [`CAPABILITIES`]; a test's own): the names in both
    /// lists that the table knows, and their types. Unknown names are ignored.
    pub fn between(ours: &[&str], theirs: &[String], table: &[(&str, &[u8])]) -> Agreed {
        let mut a = Agreed::default();
        for (name, types) in table {
            if ours.contains(name) && theirs.iter().any(|t| t == name) {
                a.names.push(name.to_string());
                a.types.extend_from_slice(types);
            }
        }
        a
    }

    /// What this build agrees with a hello's list.
    pub fn with(theirs: &[String]) -> Agreed {
        let ours: Vec<&str> = CAPABILITIES.iter().map(|(n, _)| *n).collect();
        Agreed::between(&ours, theirs, CAPABILITIES)
    }

    /// Whether a reserved type may be decoded.
    pub fn allows(&self, ty: u8) -> bool {
        self.types.contains(&ty)
    }

    /// The names agreed.
    pub fn names(&self) -> &[String] {
        &self.names
    }
}

/// A deadline on the caller's clock (any monotonic time since any start).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadline {
    at: Duration,
}

impl Deadline {
    /// `wait` from `now`.
    pub fn after(now: Duration, wait: Duration) -> Deadline {
        Deadline { at: now + wait }
    }

    /// Whether it has passed at `now`.
    pub fn passed(&self, now: Duration) -> bool {
        now >= self.at
    }

    /// How long until it passes, from `now` (nothing once it has).
    pub fn left(&self, now: Duration) -> Duration {
        self.at.saturating_sub(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_protocol_must_be_the_same_and_its_refusal_says_both() {
        assert_eq!(check_protocol(2), Ok(()));
        let e = check_protocol(1).unwrap_err();
        assert!(e.words().contains("protocol 1") && e.words().contains("this one 2"));
    }

    /// Objects' 2.1: a hello carrying an unknown name is accepted, and nothing is agreed by it.
    #[test]
    fn unknown_names_are_ignored_and_nothing_is_agreed_in_023() {
        let a = Agreed::with(&["objects".into(), "from-the-future".into()]);
        assert_eq!(a, Agreed::none());
        assert!((0..=255).all(|t| !a.allows(t)));
        assert!(offered().is_empty(), "0.23 offers no capability");
        assert!(CAPABILITIES.is_empty());
    }

    #[test]
    fn a_capability_is_agreed_only_when_both_name_it() {
        let table: &[(&str, &[u8])] = &[("a", &[0x09]), ("b", &[0x0A, 0x88])];
        let both = Agreed::between(&["a", "b"], &["b".into(), "z".into()], table);
        assert_eq!(both.names(), ["b"]);
        assert!(both.allows(0x0A) && both.allows(0x88) && !both.allows(0x09));
        let ours_only = Agreed::between(&["a"], &["b".into()], table);
        assert_eq!(ours_only, Agreed::none());
    }

    #[test]
    fn the_deadlines_are_five_and_thirty_seconds_on_the_callers_clock() {
        assert_eq!(CLIENT_HELLO_WAIT, Duration::from_secs(5));
        assert_eq!(HOST_HELLO_WAIT, Duration::from_secs(30));
        let d = Deadline::after(Duration::from_secs(10), CLIENT_HELLO_WAIT);
        assert!(!d.passed(Duration::from_millis(14_999)));
        assert_eq!(d.left(Duration::from_secs(12)), Duration::from_secs(3));
        assert!(d.passed(Duration::from_secs(15)));
        assert_eq!(d.left(Duration::from_secs(99)), Duration::ZERO);
    }
}
