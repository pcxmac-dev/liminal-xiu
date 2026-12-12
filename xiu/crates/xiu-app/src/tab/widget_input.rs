//! The native chrome receives input before the editor, a capture or a program.
use super::*;
use winit::event::{ElementState, MouseButton, TouchPhase};
use xiu_core::controls::{Symbol, Zone};
use xiu_core::menu::{self, Identity, Menu, MenuKey, MenuOutcome, Reserved};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Owner {
    Menu,
    Tab,
    Window,
}

impl Surfaces {
    pub(super) fn draw_chrome(
        &self,
        renderer: &mut Renderer,
        pointer: &mut WidgetPointer,
        now: u64,
        draw: impl FnOnce(&mut Renderer, xiu_render::Widgets<'_>) -> FrameOutcome,
    ) -> FrameOutcome {
        let menu = self.widget();
        let layout = menu.map(|m| renderer.menu_layout(m));
        let tab = self.tab.as_ref().filter(|_| self.front == Front::Tab);
        let widgets = xiu_render::Widgets {
            menu: menu.zip(layout.as_ref()),
            status: tab.and_then(Tab::status),
            flash: tab.is_some_and(|t| t.flashing(now)),
        };
        let outcome = draw(renderer, widgets);
        if outcome == FrameOutcome::Presented {
            pointer.presented(self, layout);
        }
        outcome
    }

    pub(super) fn owner(&self) -> Option<Owner> {
        let tab = self.tab.as_ref();
        if tab.is_some_and(|t| t.widget.is_some() && t.close_target() == Some(CloseTarget::Window))
        {
            Some(Owner::Window)
        } else if self.menu.is_some() {
            Some(Owner::Menu)
        } else if self.front == Front::Tab && tab.is_some_and(|t| t.widget.is_some()) {
            Some(Owner::Tab)
        } else {
            None
        }
    }

    pub(super) fn widget(&self) -> Option<&Menu> {
        match self.owner()? {
            Owner::Menu => self.menu.as_ref(),
            Owner::Tab | Owner::Window => self.tab.as_ref()?.widget.as_ref(),
        }
    }

    pub(super) fn widget_ticket(&self) -> Option<(Owner, u64)> {
        let owner = self.owner()?;
        Some((
            owner,
            match owner {
                Owner::Menu => 0,
                Owner::Window | Owner::Tab => self.tab.as_ref()?.widget_generation,
            },
        ))
    }

    fn widget_mut(&mut self) -> Option<&mut Menu> {
        match self.owner()? {
            Owner::Menu => self.menu.as_mut(),
            Owner::Tab | Owner::Window => self.tab.as_mut()?.widget.as_mut(),
        }
    }

    pub(super) fn widget_route(&self, stroke: &Stroke, ctx: KeyContext) -> Option<TabKey> {
        let owner = self.owner()?;
        // Recognize the host chords even when the underlying grid is hidden or in a scan.
        let host = route_tab_key(
            stroke,
            KeyContext {
                shown: true,
                tab_front: true,
                page: false,
                exclusive: false,
                ..ctx
            },
            || false,
        );
        let trust = owner == Owner::Tab
            && self
                .widget()
                .is_some_and(|w| w.identity == Identity::Reserved(Reserved::Trust));
        Some(match host {
            TabKey::Switch if !ctx.tab_exists => TabKey::Widget,
            TabKey::Toggle | TabKey::Switch | TabKey::Close => host,
            TabKey::Paste if trust => TabKey::Paste,
            _ if trust
                && stroke.mods == ModifiersState::CONTROL
                && stroke.pressed
                && !stroke.repeat
                && (stroke.logical.eq_ignore_ascii_case("c")
                    || (!stroke.logical.is_ascii() && stroke.code == "KeyC")) =>
            {
                TabKey::InterruptPaste
            }
            _ => TabKey::Widget,
        })
    }

    pub(super) fn widget_key(&mut self, key: &Stroke) -> MenuOutcome {
        let nav = match (key.logical.as_str(), key.mods) {
            ("Tab", ModifiersState::SHIFT) => MenuKey::BackTab,
            (name, mods) if mods.is_empty() => match name {
                "ArrowUp" => MenuKey::Up,
                "ArrowDown" => MenuKey::Down,
                "Home" => MenuKey::Home,
                "End" => MenuKey::End,
                "Tab" => MenuKey::Tab,
                "Enter" if !key.repeat => MenuKey::Enter,
                "Escape" if !key.repeat => MenuKey::Escape,
                _ => return MenuOutcome::Stay,
            },
            _ => return MenuOutcome::Stay,
        };
        self.widget_mut()
            .filter(|_| key.pressed)
            .map_or(MenuOutcome::Stay, |w| menu::key(w, nav))
    }
}

#[derive(Default)]
pub(super) struct WidgetPointer {
    pub(super) layout: Option<menu::Layout>,
    pub(super) point: Option<(f64, f64)>,
    drawn: Option<(Owner, u64)>,
    rows: Vec<&'static str>,
    press: Option<(Option<u64>, u64, &'static str)>,
}

impl WidgetPointer {
    /// Keyboard and pointer approvals both require an actual presented frame
    /// for this generation, with the whole operation and both choices visible.
    pub(super) fn shows_keyboard(&self, surfaces: &Surfaces) -> bool {
        let (Some(menu), Some(layout)) = (surfaces.widget(), &self.layout) else {
            return false;
        };
        menu.identity == Identity::Reserved(Reserved::Keyboard)
            && self.drawn == surfaces.widget_ticket()
            && layout.title_text.concat() == menu.title_lines.concat()
            && layout.rows.len() == menu.items.len()
    }

    pub(super) fn presented(&mut self, surfaces: &Surfaces, layout: Option<menu::Layout>) {
        self.layout = layout;
        self.drawn = surfaces.widget_ticket();
        self.rows.clear();
        if let Some(menu) = surfaces.widget() {
            self.rows.extend(menu.items.iter().map(|i| i.id));
        }
    }

    /// Use the layout of the last presented frame. A drag across rows never
    /// accepts either answer; a release after a model change must match its ID.
    pub(super) fn event(
        &mut self,
        surfaces: &mut Surfaces,
        controls: &Layout,
        event: &WindowEvent,
    ) -> Option<MenuOutcome> {
        let (begin, end, finger, point) = match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.point = Some((position.x, position.y));
                return None;
            }
            WindowEvent::CursorLeft { .. } => {
                self.point = None;
                self.press = None;
                return None;
            }
            WindowEvent::Touch(touch) if touch.phase == TouchPhase::Cancelled => {
                self.press = None;
                return surfaces.owner().map(|_| MenuOutcome::Stay);
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => (
                *state == ElementState::Pressed,
                *state == ElementState::Released,
                None,
                self.point,
            ),
            WindowEvent::Touch(touch) => (
                touch.phase == TouchPhase::Started,
                touch.phase == TouchPhase::Ended,
                Some(touch.id),
                Some((touch.location.x, touch.location.y)),
            ),
            _ => return None,
        };
        let ticket @ (owner, generation) = surfaces.widget_ticket()?;
        let row = point.and_then(|p| menu::hit(self.layout.as_ref()?, p));
        let menu = surfaces.widget_mut()?;
        let id = row
            .filter(|_| self.drawn == Some(ticket))
            .and_then(|i| {
                menu.items
                    .get(i)
                    .filter(|item| Some(&item.id) == self.rows.get(i))
            })
            .map(|item| item.id);
        if begin {
            self.press = id.map(|id| (finger, generation, id));
        }
        if row.is_none()
            && point.is_some_and(|(x, y)| {
                matches!(
                    controls.zone(x, y),
                    Zone::Symbol(Symbol::Cross | Symbol::Circle)
                )
            })
        {
            return None;
        }
        if end {
            let pressed = self.press.take();
            if let (Some(i), Some(id)) = (row, id)
                && pressed == Some((finger, generation, id))
            {
                return Some(menu::activate(menu, i));
            }
            if owner == Owner::Menu
                && row.is_none()
                && pressed.is_none()
                && point.is_some_and(|p| self.layout.as_ref().is_some_and(|l| !l.panel.contains(p)))
            {
                return Some(MenuOutcome::Back);
            }
        }
        Some(MenuOutcome::Stay)
    }
}
