//! DESIGN I1/I8/I10. Inventory both native targets on either build host.
//! A new process boundary needs a deliberate review even before it is wired.

use std::{fs, path::Path};

fn inspect(dir: &Path, inspect_file: &mut impl FnMut(&Path, &str)) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            inspect(&path, inspect_file);
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
            inspect_file(&path, &fs::read_to_string(&path).unwrap());
        }
    }
}

#[test]
fn local_process_creation_is_confined_to_reviewed_desktop_sites() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut sites = Vec::new();
    for entry in fs::read_dir(crates).unwrap() {
        let src = entry.unwrap().path().join("src");
        if !src.is_dir() {
            continue;
        }
        inspect(&src, &mut |path, source| {
            let name = path
                .strip_prefix(crates)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            let compact: String = source.split_whitespace().collect();
            for denied in ["xdg-open", "ShellExecute", "env::vars_os(", "env::vars("] {
                assert!(!compact.contains(denied), "{name} uses {denied}");
            }
            for api in ["Command::new(", "CreateProcessW(", "CreateProcessA("] {
                for (at, _) in compact.match_indices(api) {
                    sites.push(name.clone());
                    assert!(compact[..at].contains(".require_desktop()?"), "{name}");
                    if api == "Command::new(" {
                        assert!(compact[at..].contains(".env_clear().envs("), "{name}");
                    }
                }
            }
        });
    }
    sites.sort();
    assert_eq!(
        sites,
        [
            "xiu-pty-host/src/pipecheck.rs",
            "xiu-pty/src/linux.rs",
            "xiu-pty/src/windows.rs",
        ]
    );
}

#[test]
fn both_profile_builders_gate_account_probes_and_use_allowlists() {
    for src in [
        include_str!("../src/tab/start.rs"),
        include_str!("../../xiu-pty-host/src/start.rs"),
    ] {
        assert_eq!(src.matches(".require_desktop()").count(), 2);
        assert!(src.contains("env::unix_source()") && src.contains("env::unix_vars("));
        assert!(src.contains("env::windows_vars(") || src.contains("env::child_vars("));
    }
    for src in [
        include_str!("../../xiu-pty-host/src/record.rs"),
        include_str!("../../xiu-pty-host/src/pipecheck.rs"),
    ] {
        assert!(src.contains("env::child_vars("));
    }
    // C2 is an ignored process test and the example for the future desktop parent.
    let c2 = include_str!("../../xiu-pty-host/tests/c2_stream.rs");
    assert!(c2.contains(".require_desktop()"));
    assert!(c2.contains(".env_clear()") && c2.contains("env::unix_source()"));
}

#[test]
fn the_private_grant_has_no_environment_or_command_line_fallback() {
    let host = include_str!("../../xiu-pty-host/src/main.rs");
    let parent = include_str!("../../xiu-pty-host/src/parent.rs");
    assert!(host.contains("parent::inherited(deployment)"));
    assert!(parent.contains("let pipe = private_pipe()?"));
    assert!(parent.contains("read_grant(pipe)"));
    assert!(!parent.contains("env::") && !parent.contains("env!("));
}
