use super::*;
use Deployment::{Desktop, Hosted};

#[test]
fn only_exact_profiles_never_get_or_query_dispatch() {
    let grants = Grants::default();
    assert!(matches!(
        resolve("shell://", Desktop, &grants),
        Ok(Launch::DesktopShell)
    ));
    assert!(matches!(
        resolve("shell://", Hosted, &grants),
        Ok(Launch::SandboxShell)
    ));
    assert!(matches!(
        resolve("wsl://", Desktop, &grants),
        Ok(Launch::Wsl)
    ));
    assert!(resolve("wsl://", Hosted, &grants).is_err());
    for mode in [Desktop, Hosted] {
        for invalid in [
            "",
            "shell:",
            "shell:///",
            "shell://host",
            "shell://?cmd=id",
            "wsl://name",
            "ssh://",
            "ssh://notgranted",
            "file://",
            "mailto://a",
            "http://a",
            "ftp://a",
            "javascript://a",
            "shell://\0",
            "shell://\n",
            "GET /?url=shell:// HTTP/1.1",
            "?url=wsl://",
            "shell://#file://x",
            " Shell://",
            "SHELL://",
        ] {
            assert!(resolve(invalid, mode, &grants).is_err(), "{invalid:?}");
        }
    }
}

#[test]
fn ssh_requires_the_pinned_endpoint_and_ends_options() {
    let grants = Grants {
        ssh: &[SshGrant {
            host: "host-1.test",
            port: 2222,
            host_key_sha256: [5; 32],
        }],
        ..Grants::default()
    };
    let Ok(Launch::SandboxSsh {
        args,
        host_key_sha256,
    }) = resolve("ssh://A._-1@host-1.test:2222", Hosted, &grants)
    else {
        panic!("expected the pinned profile")
    };
    assert_eq!(args, ["-p", "2222", "--", "A._-1@host-1.test"]);
    assert_eq!(host_key_sha256, [5; 32]);
    for url in [
        "ssh://a@other:2222",
        "ssh://a@host-1.test",
        "ssh://a@host-1.test:2223",
        "ssh://a@host-1.test.other:2222",
    ] {
        assert_eq!(
            resolve(url, Hosted, &grants).unwrap_err(),
            Refusal::Ungranted
        );
    }
    let Ok(Launch::DesktopSsh { args }) = resolve("ssh://a@other", Desktop, &grants) else {
        panic!("expected a desktop profile")
    };
    assert_eq!(args, ["-p", "22", "--", "a@other"]);
    let default_port = Grants {
        ssh: &[SshGrant {
            host: "other",
            port: 22,
            host_key_sha256: [7; 32],
        }],
        ..Grants::default()
    };
    assert!(matches!(
        resolve("ssh://a@other", Hosted, &default_port),
        Ok(Launch::SandboxSsh { args, .. }) if args == ["-p", "22", "--", "a@other"]
    ));
}

#[test]
fn ssh_rejects_invalid_names_and_ports_before_grant_lookup() {
    for body in [
        "@h",
        "a@",
        "a@b@h",
        "-oProxyCommand=x@h",
        "-x@h",
        "a@-x",
        "x:y@h",
        "a@h/command",
        "a@h?cmd=id",
        "a@h#fragment",
        "a%20@h",
        "a@h%00",
        "a b@h",
        "a@h x",
        "a@h:",
        "a@h:0",
        "a@h:65536",
        "a@h:+22",
        "a@h:-1",
        "a@h:1:2",
        "a@h;id",
        "a@h\n",
        "é@h",
        "a@é",
    ] {
        for mode in [Desktop, Hosted] {
            let url = format!("ssh://{body}");
            assert_eq!(
                resolve(&url, mode, &Grants::default()).unwrap_err(),
                Refusal::Syntax,
                "{body:?}"
            );
        }
    }
}

#[test]
fn https_is_viewer_data_and_metadata_literals_are_refused() {
    let grants = Grants::default();
    for mode in [Desktop, Hosted] {
        let url = "https://example.test/open?url=shell://#top";
        let Ok(Launch::Viewer(viewer)) = resolve(url, mode, &grants) else {
            panic!()
        };
        assert_eq!(viewer.as_str(), url);
        for invalid in [
            "https://",
            "https:///x",
            "https://?x",
            "https:// x",
            "https://x\\y",
            "https://a@b",
            "https://a:b@h",
            "https://a:65536",
        ] {
            assert!(resolve(invalid, mode, &grants).is_err(), "{invalid}");
        }
    }
    for url in [
        "https://169.254.169.254/",
        "https://0xa9fea9fe/",
        "https://[::ffff:a9fe:a9fe]/",
    ] {
        assert_eq!(
            resolve(url, Hosted, &grants).unwrap_err(),
            Refusal::Ungranted
        );
        assert!(matches!(
            resolve(url, Desktop, &grants),
            Ok(Launch::Viewer(_))
        ));
    }
}

#[test]
fn file_requires_a_session_root_in_hosted_mode() {
    assert!(
        matches!(resolve("file://path", Desktop, &Grants::default()), Ok(Launch::DesktopFile(p)) if p == Path::new("path"))
    );
    assert_eq!(
        resolve("file://path", Hosted, &Grants::default()).unwrap_err(),
        Refusal::Ungranted
    );
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn files_are_opened_only_beneath_the_root() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let grants = Grants {
        root: Some(&root),
        ..Grants::default()
    };
    let file = root.join("lib.rs");
    let absolute = format!("file://{}", file.display().to_string().replace('\\', "/"));
    for url in ["file://lib.rs", &absolute] {
        let Ok(Launch::SandboxFile(opened)) = resolve(url, Hosted, &grants) else {
            panic!()
        };
        assert_eq!(opened.path(), file);
        assert!(!opened.is_dir());
        assert!(opened.handle().metadata().unwrap().is_file());
    }
    assert!(confine(&root, &root).unwrap().is_dir());
    let outside = root.parent().unwrap().join("Cargo.toml");
    assert!(outside.is_file());
    assert!(confine(&root, &outside).is_err());
    assert!(confine(Path::new("."), Path::new("lib.rs")).is_err());
    for invalid in [
        "file:///etc/passwd",
        "file://x/../..",
        "file://../Cargo.toml",
        "file://session_url/../lib.rs",
        "file://%2e%2e/Cargo.toml",
        "file://lib.rs?query",
        "file://lib.rs#fragment",
        "file://missing.dir",
        "file://..\\Cargo.toml",
        "file:////server/share",
    ] {
        assert!(resolve(invalid, Hosted, &grants).is_err(), "{invalid}");
    }
    #[cfg(windows)]
    {
        assert!(confine(&root.canonicalize().unwrap(), &file).is_ok());
        assert!(confine(&root, &file.canonicalize().unwrap()).is_ok());
        let standard = absolute.replacen("file://", "file:///", 1);
        assert!(matches!(
            resolve(&standard, Hosted, &grants),
            Ok(Launch::SandboxFile(_))
        ));
        for name in [
            "lib.rs.",
            "lib.rs ",
            "lib.rs::$DATA",
            "NUL",
            "CON",
            "COM1.txt",
            "C:lib.rs",
            r"\lib.rs",
            r"\\server\share",
            "//server/share",
            r"\\.\NUL",
            r"\\?\UNC\server\share",
        ] {
            assert!(confine(&root, Path::new(name)).is_err(), "{name}");
        }
        // Combining a leading backslash with the root's drive would name
        // a real file inside this root. Reject the ambiguous form anyway.
        let rooted = file.components().skip(1).collect::<PathBuf>();
        assert!(rooted.has_root() && !rooted.is_absolute());
        assert!(confine(&root, &rooted).is_err());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn openat2_rejects_links_and_keeps_the_open_object() {
    use std::fs;
    use std::os::unix::fs::{MetadataExt, symlink};
    let base = std::env::temp_dir().join(format!("xiu-openat2-{}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let root = base.join("root");
    fs::create_dir(&root).unwrap();
    fs::write(base.join("outside"), b"").unwrap();
    fs::write(root.join("inside"), b"").unwrap();
    symlink("..", root.join("up")).unwrap();
    symlink("inside", root.join("link")).unwrap();
    symlink("root", base.join("alias")).unwrap();
    assert!(confine(&root, Path::new("up/outside")).is_err());
    assert!(confine(&root, Path::new("link")).is_err());
    assert!(confine(&base.join("alias"), Path::new("inside")).is_err());
    let opened = confine(&root, Path::new("inside")).unwrap();
    let original = opened.handle().metadata().unwrap().ino();
    fs::rename(root.join("inside"), root.join("moved")).unwrap();
    symlink("../outside", root.join("inside")).unwrap();
    assert_eq!(opened.handle().metadata().unwrap().ino(), original);
    assert!(confine(&root, Path::new("inside")).is_err());
    fs::remove_dir_all(base).unwrap();
}
