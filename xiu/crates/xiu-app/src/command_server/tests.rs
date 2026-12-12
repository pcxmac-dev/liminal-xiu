use super::*;
use xiu_core::shell::{Platform, Shell, ShellInfo};

fn shell() -> Shell {
    Shell::new(ShellInfo {
        version: "reply-marker".into(),
        renderer: "test".into(),
        adapter: String::new(),
        account: "account-marker".into(),
        platform: Platform::Native,
    })
}

// The fake UI consumes the real ticket synchronously, including in the transport tests.
pub(super) fn test_dispatcher() -> Dispatcher {
    Dispatcher::with_mode(Deployment::Desktop, |dispatch, ticket| {
        dispatch.execute(ticket, &mut shell(), Some(17));
    })
}

const OWNER: Caller = Caller {
    principal: Principal::DesktopOwner,
    account_matches: true,
    same_session: true,
    integrity_at_least_window: true,
    window_session_is_admin: false,
};

fn call(args: &[&str]) -> Call {
    Call {
        args: args.iter().map(|s| (*s).to_owned()).collect(),
        folder: b"folder-marker".into(),
        size: Some((80, 25)),
        tab: None,
    }
}

struct Peer {
    input: io::Cursor<Vec<u8>>,
    output: Vec<u8>,
    identity: Option<Caller>,
    closed: bool,
}

impl Peer {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            input: io::Cursor::new(bytes),
            output: Vec::new(),
            identity: Some(OWNER),
            closed: false,
        }
    }

    fn run(&mut self, dispatch: &Dispatcher) -> Vec<Chunk> {
        serve(self, dispatch, &AtomicBool::new(false));
        let mut chunks = Vec::new();
        let mut answer = self.output.as_slice();
        let mut decoder = Decoder::new(Direction::Answer);
        while !answer.is_empty() {
            let Progress::Message {
                message: Message::Chunk(chunk),
                consumed,
            } = decoder.push(answer)
            else {
                panic!("bad answer")
            };
            answer = &answer[consumed..];
            chunks.push(chunk);
        }
        decoder.finish().unwrap();
        chunks
    }
}

impl Read for Peer {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.input.read(bytes)
    }
}

impl Write for Peer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = bytes.len().min(3);
        self.output.extend(&bytes[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Connection for Peer {
    fn caller(&self) -> io::Result<Caller> {
        self.identity.ok_or(io::ErrorKind::PermissionDenied.into())
    }
    fn disconnected(&self) -> bool {
        self.closed
    }
}

#[test]
fn only_os_facts_can_admit_a_command() {
    let other = Caller {
        account_matches: false,
        ..OWNER
    };
    let remote = Caller {
        same_session: false,
        ..OWNER
    };
    let lower = Caller {
        integrity_at_least_window: false,
        ..OWNER
    };
    let never = Dispatcher::new(|_, _| panic!("refusal must precede wake"));
    for (identity, args) in [
        (None, &["version"][..]),
        (Some(other), &["version"]),
        (Some(lower), &["backend"]),
        (Some(remote), &["title", "same_session=true"]),
        (Some(remote), &["scene", "reset"]),
        (Some(remote), &["scheme", "set", "mystify"]),
    ] {
        let mut peer = Peer::new(call(args).encode().unwrap());
        peer.identity = identity;
        assert_eq!(peer.run(&never), [Chunk::End(Status::Refused)]);
    }
    let mut query = Peer::new(call(&["version"]).encode().unwrap());
    query.identity = Some(remote);
    let chunks = query.run(&test_dispatcher());
    assert!(matches!(
        &chunks[..],
        [Chunk::Out(_), Chunk::End(Status::Done)]
    ));
    assert_eq!(
        authorize(Deployment::Desktop, Rating::Log, OWNER, None),
        Err(Decision::Admin)
    );
    assert!(
        authorize(
            Deployment::Desktop,
            Rating::Log,
            Caller {
                window_session_is_admin: true,
                ..OWNER
            },
            None,
        )
        .is_ok()
    );
}

#[test]
fn hosted_act_requires_a_verified_tab_binding_before_wake() {
    let hosted = Dispatcher::with_mode(Deployment::Hosted, |_, _| panic!("unbound Act dispatched"));
    for principal in [
        Principal::DesktopOwner,
        Principal::Liminal {
            user: 1,
            session: 7,
        },
        Principal::Liminal {
            user: 1,
            session: 8,
        },
        Principal::Liminal {
            user: 2,
            session: 7,
        },
    ] {
        let caller = Caller { principal, ..OWNER };
        assert!(authorize(Deployment::Hosted, Rating::Query, caller, None).is_ok());
        assert_eq!(
            authorize(Deployment::Hosted, Rating::Log, caller, None),
            Err(Decision::Admin)
        );
        for tab in [None, Some(0), Some(17), Some(18)] {
            assert_eq!(
                authorize(Deployment::Hosted, Rating::Act, caller, tab),
                Err(Decision::Principal)
            );
            for args in [&["title", "change"][..], &["scheme", "set", "mystify"]] {
                let mut request = call(args);
                request.tab = tab;
                let mut peer = Peer::new(request.encode().unwrap());
                peer.identity = Some(caller);
                assert_eq!(peer.run(&hosted), [Chunk::End(Status::Refused)]);
            }
        }
    }
    assert_eq!(
        authorize(Deployment::Desktop, Rating::Act, OWNER, Some(17)),
        Ok(())
    );
    let direct = Dispatcher::new(|_, _| panic!("unexpected wake"));
    assert_eq!(direct.0.mode, Deployment::current());
}

#[test]
fn wire_can_neither_invoke_editor_actions_nor_retarget_a_stale_tab() {
    let never = Dispatcher::new(|_, _| panic!("local command reached UI"));
    for local in [
        "clear", "exit", "echo", "whoami", "keymap", "keyscan", "scheme", "unknown",
    ] {
        let mut peer = Peer::new(call(&[local]).encode().unwrap());
        assert_eq!(peer.run(&never), [Chunk::End(Status::Usage)]);
    }
    let mut stale = call(&["title", "wrong tab"]);
    stale.tab = Some(16);
    let mut peer = Peer::new(stale.encode().unwrap());
    assert_eq!(
        peer.run(&test_dispatcher()),
        [
            Chunk::Err(b"tab unknown\n".into()),
            Chunk::End(Status::Failed)
        ]
    );
}

#[test]
fn scene_only_changes_the_window_for_a_valid_reset_on_the_ui_ticket() {
    for valid in [false, true] {
        let ui = Dispatcher::new(move |dispatch, ticket| {
            let mut shell = shell();
            let changed = dispatch.execute(ticket, &mut shell, Some(17));
            assert_eq!(changed.is_some(), valid);
            assert_eq!(
                shell.take_scene_reset(),
                valid.then(xiu_core::scene::Scene::default)
            );
            assert_eq!(shell.take_scene_reset(), None);
        });
        let mut request = call(&["scene", "reset"]);
        if !valid {
            request.args.push("extra".into());
        }
        let chunks = Peer::new(request.encode().unwrap()).run(&ui);
        if valid {
            assert_eq!(chunks, [Chunk::End(Status::Done)]);
        } else {
            assert_eq!(
                chunks,
                [
                    Chunk::Err(b"usage: scene reset\n".into()),
                    Chunk::End(Status::Usage)
                ]
            );
        }
    }
}

#[test]
fn title_runs_on_a_ticket_exactly_once() {
    let ui = Dispatcher::with_mode(Deployment::Desktop, |dispatch, ticket| {
        let mut shell = shell();
        assert_eq!(
            dispatch.execute(ticket, &mut shell, Some(17)).unwrap().tab,
            Some(17)
        );
        assert_eq!(shell.take_title().as_deref(), Some("demo 修"));
        assert!(dispatch.execute(ticket, &mut shell, Some(17)).is_none());
        assert_eq!(shell.take_title(), None);
    });
    let mut title = call(&["title", "demo 修"]);
    title.tab = Some(17);
    let mut client = Peer::new(title.encode().unwrap());
    assert_eq!(client.run(&ui).last(), Some(&Chunk::End(Status::Done)));
}

#[test]
fn disconnect_cancels_before_a_late_wake() {
    let ui = Dispatcher::new(|_, _| {});
    let reply = ui.submit(call(&["title", "cancelled"]), || true);
    assert_eq!(reply.decision, Decision::Cancelled);
    let mut shell = shell();
    assert!(ui.execute(1, &mut shell, None).is_none());
    assert_eq!(shell.take_title(), None);
    let mut closed = Peer::new(call(&["title", "cancelled"]).encode().unwrap());
    closed.closed = true;
    assert_eq!(
        closed.run(&Dispatcher::with_mode(Deployment::Desktop, |_, _| panic!(
            "closed"
        ))),
        [Chunk::End(Status::Failed)]
    );
}

#[test]
fn invalid_or_oversize_or_late_never_dispatches() {
    let valid = call(&["version"]).encode().unwrap();
    let mut largest = call(&["version"]);
    largest
        .folder
        .resize(largest.folder.len() + wire::CALL_MAX - valid.len(), 0);
    let largest = largest.encode().unwrap();
    assert_eq!(largest.len(), wire::CALL_MAX);
    assert_eq!(
        Peer::new(largest.clone()).run(&test_dispatcher()).last(),
        Some(&Chunk::End(Status::Done))
    );
    let too_big = [
        vec![wire::VERSION, 1],
        ((wire::CALL_MAX - 5) as u32).to_le_bytes().to_vec(),
    ]
    .concat();
    for bad in [
        vec![],
        vec![0],
        vec![wire::VERSION, 1, 0, 0, 0, 0],
        too_big,
        valid[..valid.len() - 1].into(),
        valid.repeat(2),
        [largest, vec![0]].concat(),
    ] {
        let mut peer = Peer::new(bad);
        assert_eq!(
            peer.run(&Dispatcher::new(|_, _| panic!("bad frame"))),
            [Chunk::End(Status::Refused)]
        );
    }
    let mut peer = Peer::new(valid);
    assert_eq!(
        read_call(
            &mut peer,
            Instant::now() - Duration::from_secs(6),
            &AtomicBool::new(false)
        ),
        Err(Decision::Timeout)
    );
}

#[test]
fn eight_successful_opens_per_rolling_minute_and_sixty_four_total() {
    let ui = test_dispatcher();
    let t = Instant::now();
    for _ in 0..8 {
        assert_eq!(
            ui.run(&["open"], 1, t, |_| Status::Failed).status,
            Status::Failed
        );
    }
    for i in 0..8 {
        assert_eq!(
            ui.run(&["tab", "new"], 1, t + Duration::from_secs(i), |_| {
                Status::Done
            })
            .status,
            Status::Done
        );
    }
    let before = t + Duration::from_millis(59999);
    let after = t + Duration::from_secs(60);
    assert_eq!(
        ui.run(&["open"], 1, before, |_| panic!("ninth")).decision,
        Decision::Limit
    );
    assert_eq!(
        ui.run(&["tab", "new"], 64, after, |_| panic!("full"))
            .decision,
        Decision::Limit
    );
    assert_eq!(
        ui.run(&["open"], 63, after, |_| Status::Done).status,
        Status::Done
    );
    assert_eq!(
        ui.run(&["tab", "new"], 1, after, |_| panic!("rolling"))
            .decision,
        Decision::Limit
    );
    assert_eq!(
        ui.run(&["title"], 64, after, |_| Status::Done).status,
        Status::Done
    );
}

#[test]
fn exactly_one_static_record_per_call_including_rejections() {
    // R4 owns the process logger. Capture the actual formatted records here,
    // and pin the one production sink and absence of raw connection diagnostics.
    let implementation = include_str!("mod.rs");
    assert!(implementation.contains(r#"|record| log::info!("{record}")"#));
    for source in [
        implementation,
        include_str!("windows.rs"),
        include_str!("windows/security.rs"),
        include_str!("unix.rs"),
        include_str!("linux_policy.rs"),
    ] {
        assert_eq!(
            source.matches("log::").count(),
            usize::from(source == implementation)
        );
    }
    let dispatch = test_dispatcher();
    let mut remote = Peer::new(call(&["title", "argument-marker"]).encode().unwrap());
    remote.identity = Some(Caller {
        same_session: false,
        ..OWNER
    });
    for (mut peer, expected) in [
        (
            Peer::new(call(&["version"]).encode().unwrap()),
            "id=8 check=Allowed exit=0",
        ),
        (
            Peer::new(call(&["title", "title-marker"]).encode().unwrap()),
            "id=7 check=Allowed exit=0",
        ),
        (remote, "id=7 check=Session exit=4"),
        (
            Peer::new(call(&["scene", "argument-marker"]).encode().unwrap()),
            "id=9 check=Allowed exit=2",
        ),
        (
            Peer::new(call(&["unknown-marker"]).encode().unwrap()),
            "id=0 check=Unknown exit=2",
        ),
        (Peer::new(vec![0]), "id=0 check=Frame exit=4"),
    ] {
        let mut lines = Vec::new();
        serve_logged(&mut peer, &dispatch, &AtomicBool::new(false), |record| {
            lines.push(record.to_string())
        });
        assert_eq!(lines.len(), 1, "{lines:?}");
        let ms = lines[0]
            .strip_prefix(&format!("cli.call {expected} ms="))
            .unwrap();
        assert!(ms.parse::<u128>().is_ok());
    }
}

#[test]
fn shutdown_signals_every_worker_before_join_and_returns_after_all_close() {
    let mut server = Server::default();
    let (tx, rx) = mpsc::channel();
    let (ready, started) = mpsc::channel();
    for i in 0..4 {
        let tx = tx.clone();
        let ready = ready.clone();
        server
            .spawn(move |stop| {
                ready.send(()).unwrap();
                while !stop.load(Ordering::Acquire) {
                    thread::park();
                }
                tx.send(i).unwrap();
            })
            .unwrap();
    }
    for _ in 0..4 {
        started.recv().unwrap();
    }
    drop(server);
    let mut closed = rx.try_iter().collect::<Vec<_>>();
    closed.sort();
    assert_eq!(closed, [0, 1, 2, 3]);
}
