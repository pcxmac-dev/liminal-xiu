//! Native command host. The event loop owns one Xiu on its UI thread. Workers
//! only see a ticket queue and wake sender, never a Window, Shell or keyboard.
use std::cell::RefCell;
use std::sync::LazyLock;

use super::{ActiveEventLoop, Effect, Front, Keyboard, Shell, UserEvent, Xiu, change_title};
#[cfg(not(target_arch = "wasm32"))]
#[path = "command_server/mod.rs"]
mod command_server;
use command_server::{Dispatcher, Server};
use xiu_command::LocalRegistry;
use xiu_core::shell::{Key, register_keyboard};
use xiu_core::title::tab_window_title;

type Editor = fn(&mut Keyboard, &mut Shell, Key, u64) -> Effect;

fn keyboard() -> &'static LocalRegistry<Editor> {
    static LOCAL: LazyLock<LocalRegistry<Editor>> = LazyLock::new(|| {
        let mut registry = LocalRegistry::default();
        register_keyboard(&mut registry, Keyboard::editor as Editor);
        registry
    });
    &LOCAL
}

pub(super) fn key(kb: &mut Keyboard, shell: &mut Shell, key: Key, now: u64) -> Effect {
    if key == Key::Enter {
        let words: Vec<_> = shell
            .input()
            .0
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        if let Some((run, _)) = keyboard().lookup_handler(&words) {
            return run(kb, shell, key, now);
        }
    }
    // Preserve layout, notices, paste and menu handling for ordinary editor input.
    kb.editor(shell, key, now)
}

#[derive(Default)]
struct Host {
    server: Option<Server>,
    dispatch: Option<Dispatcher>,
    root_title: Option<String>,
    tab_title: Option<TabTitle>,
}

struct TabTitle {
    id: u64,
    program: String,
    requested: String,
}

// Xiu currently has one window per native event loop. Keep the companion on
// that thread. The exiting callback drops all workers before the window goes.
thread_local! {
    static HOST: RefCell<Host> = RefCell::default();
}

pub(super) fn stop() {
    HOST.with(|host| drop(host.take()));
}

pub(super) fn resume(xiu: &mut Xiu, event_loop: &ActiveEventLoop) {
    if xiu.window.is_some() || xiu.exit_code != 0 {
        return;
    }
    xiu.open(event_loop);
    if xiu.window.is_none() || xiu.exit_code != 0 {
        return;
    }
    let events = xiu.events.clone();
    let dispatch = Dispatcher::new(move |_, ticket| events.send(UserEvent::Command { ticket }));
    HOST.with_borrow_mut(|host| match Server::start(dispatch.clone()) {
        Ok(server) => {
            host.server = Some(server);
            host.dispatch = Some(dispatch);
        }
        Err(_) => log::warn!("command server unavailable"),
    });
}

pub(super) fn event(xiu: &mut Xiu, event_loop: &ActiveEventLoop, event: UserEvent) {
    match event {
        UserEvent::PtyOutput { tab } | UserEvent::ChildExited { tab, .. } => {
            if let Some(target) = xiu.tab_wake(tab) {
                xiu.finish_close(event_loop, target);
            }
        }
        UserEvent::Command { ticket } => {
            let tab = xiu.surfaces.tab.as_ref().map(|tab| tab.id);
            if let Some(shell) = &mut xiu.shell
                && let Some(change) = HOST.with_borrow(|host| {
                    host.dispatch
                        .as_ref()
                        .and_then(|d| d.execute(ticket, shell, tab))
                })
            {
                xiu.after(event_loop, Effect::Redraw);
                sync_request(xiu, change.tab);
            }
        }
        UserEvent::Wake => {
            if let Some(window) = &xiu.window {
                window.request_redraw();
            }
        }
        other => log::debug!("unhandled user event: {}", other.kind()),
    }
}

impl Host {
    // R4 refreshes the program title on every read. A command title survives
    // ordinary reads, and expires when the tab goes away or its OSC title changes.
    fn title(
        &mut self,
        front: Front,
        tab: Option<(u64, &str)>,
        request: Option<(Front, String)>,
    ) -> Option<String> {
        if self
            .tab_title
            .as_ref()
            .is_some_and(|t| tab != Some((t.id, t.program.as_str())))
        {
            self.tab_title = None;
        }
        if let Some((target, title)) = request {
            let requested = xiu_term::clean_title(&title);
            if let (Front::Tab, Some((id, program))) = (target, tab) {
                self.tab_title = Some(TabTitle {
                    id,
                    program: program.into(),
                    requested,
                });
            } else {
                self.root_title = Some(requested);
            }
        }
        match front {
            Front::Tab => self.tab_title.as_ref().map(|t| &t.requested),
            Front::Root => self.root_title.as_ref(),
        }
        .map(|text| tab_window_title(Some(text), ""))
    }
}

pub(super) fn sync(xiu: &mut Xiu) {
    sync_request(xiu, None);
}

fn sync_request<P: Clone + Send + Sync + 'static>(xiu: &mut Xiu<P>, target: Option<u64>) {
    if let Some(scene) = xiu.shell.as_mut().and_then(Shell::take_scene_reset) {
        xiu.reset_scene(scene);
    }
    let Some(window) = &xiu.window else { return };
    let tab = xiu.surfaces.tab.as_ref();
    let target = match target {
        Some(0) => Front::Root,
        Some(_) => Front::Tab,
        None => xiu.surfaces.front,
    };
    let request = xiu
        .shell
        .as_mut()
        .and_then(Shell::take_title)
        .map(|s| (target, s));
    let title = HOST.with_borrow_mut(|host| {
        #[cfg(target_os = "linux")]
        if let Some(dispatch) = &host.dispatch {
            dispatch.set_tab_pid(tab.filter(|t| !t.ended()).map(|t| t.session.pid()));
        }
        host.title(
            xiu.surfaces.front,
            tab.map(|t| (t.id, t.title.as_str())),
            request,
        )
    });
    if let Some(title) = title {
        change_title(&mut xiu.last_title, title, |title| window.set_title(title));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_core::shell::{Platform, ShellInfo, help_lines};

    fn root_shell() -> Shell {
        let mut shell = Shell::new(ShellInfo {
            version: "1".into(),
            renderer: "gpu".into(),
            adapter: String::new(),
            account: "owner".into(),
            platform: Platform::Native,
        });
        shell.set_overlay(true);
        shell
    }

    #[test]
    fn keyboard_registrations_use_the_real_editor_and_finish_help() {
        let mut kb = Keyboard::default();
        let mut shell = root_shell();
        let keyboard_lines: Vec<_> = keyboard()
            .help()
            .map(|h| xiu_command::format_help(&h))
            .collect();
        assert_eq!(keyboard_lines.len(), 2);
        assert!(help_lines(Platform::Native).ends_with(&keyboard_lines));
        for line in ["keymap set german", "keyscan"] {
            key(&mut kb, &mut shell, Key::Text(line.into()), 0);
            assert_eq!(key(&mut kb, &mut shell, Key::Enter, 1), Effect::Redraw);
        }
        assert_eq!(kb.saved(), xiu_term::layout::Layout::German);
        assert!(kb.exclusive(2));
    }

    #[test]
    fn typed_scene_reset_clears_a_drag_once_on_the_owning_window() {
        use xiu_core::scene::{Chord, Input, Scene};
        use xiu_core::state::open_store;
        use xiu_core::wake::WakeSender;

        let mut xiu = Xiu::new(
            WakeSender::new((), |_, _| true),
            open_store(None),
            vec![],
            false,
        );
        let mut shell = root_shell();
        for event in [Input::LeftDown((30., 40.)), Input::Move((50., 70.))] {
            assert!(xiu.scene.input(event, Chord::Ctrl, false));
        }
        assert_ne!(xiu.scene, Scene::default());
        key(
            &mut xiu.keyboard,
            &mut shell,
            Key::Text("scene reset".into()),
            0,
        );
        assert_eq!(
            key(&mut xiu.keyboard, &mut shell, Key::Enter, 1),
            Effect::Redraw
        );
        xiu.shell = Some(shell);
        sync_request(&mut xiu, None);
        assert_eq!(xiu.scene, Scene::default());
        assert!(xiu.motion.refresh);
        assert!(xiu.scene.input(Input::Wheel(-1.), Chord::Ctrl, false));
        sync_request(&mut xiu, None);
        assert_ne!(xiu.scene, Scene::default());
    }

    #[test]
    fn a_requested_title_survives_reads_until_the_program_changes_it() {
        let mut host = Host::default();
        let old = Some((9, "old"));
        let title = host
            .title(Front::Tab, old, Some((Front::Tab, "demo".into())))
            .unwrap();
        assert!(title.ends_with("demo"));
        assert_eq!(host.title(Front::Tab, old, None), Some(title));
        let root = host
            .title(Front::Root, old, Some((Front::Root, "root".into())))
            .unwrap();
        assert!(root.ends_with("root"));
        assert_eq!(host.title(Front::Tab, Some((9, "new")), None), None);
        assert_eq!(
            host.title(Front::Root, old, Some((Front::Tab, "hidden".into()))),
            Some(root.clone())
        );
        assert!(
            host.title(Front::Tab, old, None)
                .unwrap()
                .ends_with("hidden")
        );
        assert_eq!(host.title(Front::Root, None, None), Some(root));
    }
}
