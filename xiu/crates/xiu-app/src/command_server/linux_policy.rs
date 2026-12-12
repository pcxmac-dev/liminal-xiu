//! Linux peer policy. The kernel supplies both UIDs, and /proc supplies the scope
//! and ancestry. In particular, neither the tab ID nor the folder proves a session.

use xiu_command::Caller;

pub(super) fn private_dir(uid: u32, owner: u32, mode: u32, is_dir: bool) -> bool {
    is_dir && owner == uid && mode & 0o7777 == 0o700
}

pub(super) fn caller(uid: u32, peer_uid: u32, same_session: bool) -> Caller {
    Caller {
        principal: xiu_command::Principal::DesktopOwner,
        account_matches: peer_uid == uid,
        integrity_at_least_window: true,
        same_session,
        window_session_is_admin: false,
    }
}

#[derive(PartialEq, Eq)]
enum Scope<'a> {
    Login(&'a str),
    Absent,
    Unknown,
}

// Accept the unified hierarchy or the legacy systemd controller. A session-like
// directory deeper in a delegated user service does not establish a login.
fn scope(cgroup: &str, uid: u32) -> Scope<'_> {
    let mut found = None;
    if cgroup.is_empty() {
        return Scope::Unknown;
    }
    for line in cgroup.lines() {
        let mut fields = line.splitn(3, ':');
        let (Some(id), Some(controller), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            return Scope::Unknown;
        };
        if id.parse::<u32>().is_err() || !path.starts_with('/') {
            return Scope::Unknown;
        }
        if !(id == "0" && controller.is_empty() || controller == "name=systemd") {
            continue;
        }
        let Some(rest) = path.strip_prefix("/user.slice/user-") else {
            continue;
        };
        let Some((owner, rest)) = rest.split_once(".slice/") else {
            continue;
        };
        let Some(name) = rest
            .split('/')
            .next()
            .and_then(|s| s.strip_prefix("session-"))
        else {
            continue;
        };
        let Some(number) = name.strip_suffix(".scope") else {
            return Scope::Unknown;
        };
        let digits = number.strip_prefix('c').unwrap_or(number);
        if digits.is_empty()
            || !digits.bytes().all(|b| b.is_ascii_digit())
            || owner.parse::<u32>() != Ok(uid)
            || found.is_some_and(|previous| previous != number)
        {
            return Scope::Unknown;
        }
        found = Some(number);
    }
    found.map_or(Scope::Absent, Scope::Login)
}

pub(super) fn same_session(
    uid: u32,
    window: &str,
    peer: &str,
    no_logind: bool,
    tab_descendant: impl FnOnce() -> bool,
) -> bool {
    match (scope(window, uid), scope(peer, uid)) {
        (Scope::Login(a), Scope::Login(b)) => a == b,
        (Scope::Absent, Scope::Absent) if no_logind => tab_descendant(),
        _ => false,
    }
}

// A stale tab PID alone must not grant access. Require a live session leader
// directly parented by this window, and bound the walk even if parents change.
pub(super) fn descends(
    mut pid: u32,
    window: u32,
    tab: Option<u32>,
    stat: impl Fn(u32) -> Option<(u32, i32)>,
) -> bool {
    let Some(root) = tab else { return false };
    for _ in 0..128 {
        if pid <= 1 || pid == window {
            break;
        }
        let Some((parent, session)) = stat(pid) else {
            break;
        };
        if pid == root {
            return parent == window && u32::try_from(session) == Ok(root);
        }
        pid = parent;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_command::{Rating, check};

    #[test]
    fn peercred_uid_mismatch_is_refused_even_in_the_same_session() {
        for rating in [Rating::Query, Rating::Act, Rating::Log] {
            assert!(!check(rating, caller(1000, 1001, true)));
        }
        assert!(check(Rating::Query, caller(1000, 1000, false)));
        assert!(!check(Rating::Act, caller(1000, 1000, false)));
        assert!(check(Rating::Act, caller(1000, 1000, true)));
        assert!(!check(Rating::Log, caller(1000, 1000, true)));
    }

    #[test]
    fn only_private_owned_directories_are_accepted() {
        assert!(private_dir(1, 1, 0o40700, true));
        assert!(!private_dir(1, 2, 0o700, true));
        assert!(!private_dir(1, 1, 0o700, false));
        for mode in [0o770, 0o755, 0o705, 0o600, 0o1700] {
            assert!(!private_dir(1, 1, mode, true));
        }
    }

    #[test]
    fn only_the_same_logind_scope_permits_actions() {
        let window = "0::/user.slice/user-42.slice/session-23.scope";
        let job = "0::/user.slice/user-42.slice/session-23.scope/job";
        let old = "2:cpu:/\n1:name=systemd:/user.slice/user-42.slice/session-c9.scope";
        assert!(same_session(42, window, job, false, || false));
        assert!(same_session(42, old, old, false, || false));
        for peer in [
            "0::/user.slice/user-42.slice/session-230.scope",
            "0::/user.slice/user-43.slice/session-23.scope",
            "0::/user.slice/user-42.slice/session-23.scope.bad",
            "0::/user.slice/user-42.slice/user@42.service/session-23.scope",
            "1:cpu:/user.slice/user-42.slice/session-23.scope",
            "",
            "bad",
            "0::/",
            old,
        ] {
            assert!(!same_session(42, window, peer, true, || true), "{peer}");
        }
        assert!(!same_session(42, "", "", true, || true));
        assert!(!same_session(42, "0::/", "0::/", false, || true));
        assert!(!same_session(42, "0::/", "0::/", true, || false));
        assert!(same_session(42, "0::/", "0::/", true, || true));
    }

    #[test]
    fn fallback_requires_a_live_tab_ancestor() {
        let stat = |pid| match pid {
            35 => Some((25, 15)),
            25 => Some((15, 15)),
            15 => Some((5, 15)),
            _ => None,
        };
        assert!(descends(35, 5, Some(15), stat));
        assert!(!descends(35, 5, None, stat));
        assert!(!descends(35, 5, Some(25), stat));
        assert!(!descends(35, 6, Some(15), stat));
        assert!(!descends(36, 5, Some(15), stat));
        assert!(!descends(35, 5, Some(15), |pid| Some((pid, 15))));
    }
}
