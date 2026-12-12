//! Xiu-owned commands, their keyboard navigation and their geometry in device pixels.
use crate::grid::CellSize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reserved {
    Root,
    End,
    Trust,
    Keyboard,
    Notice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    Menu,
    Reserved(Reserved),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Window,
    Tab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    SendInput,
    Close,
    ManageSessions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Paste,
    AllowKeyboard,
    Cancel,
    Ok,
    InterruptAndClose,
    CloseNow,
    EndForcibly,
    CloseThem,
    KeepTab,
    Root,
    ToggleText,
    Help,
    CloseWindow,
    Submenu,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: &'static str,
    pub label: String,
    pub glyph: Option<char>,
    pub scope: Scope,
    pub capability: Option<Capability>,
    pub enabled: Result<(), &'static str>,
    pub action: Action,
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    pub fn new(id: &'static str, label: impl Into<String>, scope: Scope, action: Action) -> Self {
        Self {
            id,
            label: label.into(),
            glyph: None,
            scope,
            capability: None,
            enabled: Ok(()),
            action,
            children: Vec::new(),
        }
    }

    pub fn row_label(&self) -> String {
        let mut label = String::new();
        if let Some(glyph) = self.glyph {
            label.push(glyph);
            label.push(' ');
        }
        label.push_str(&self.label);
        if let Err(reason) = self.enabled {
            label.push_str(" · ");
            label.push_str(reason);
        }
        label
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub identity: Identity,
    pub title_lines: Vec<String>,
    pub items: Vec<MenuItem>,
    pub focus: usize,
    pub default: usize,
    parent: Option<Box<Menu>>,
    // First visible command in the Help document (title_lines[0] is its heading).
    help_line: Option<usize>,
}

impl Menu {
    /// Show a child panel. Escape restores the exact parent and its focus.
    pub fn open_child(&mut self, child: Menu) {
        self.parent = Some(Box::new(std::mem::replace(self, child)));
    }

    pub fn new(
        identity: Identity,
        title_lines: Vec<String>,
        items: Vec<MenuItem>,
        default: usize,
    ) -> Self {
        let focus = default.min(items.len().saturating_sub(1));
        Self {
            identity,
            title_lines,
            items,
            default: focus,
            focus,
            parent: None,
            help_line: None,
        }
    }
}

/// The window menu in 1.0. Sessions are local to this window.
pub fn window_menu() -> Menu {
    let item = |id, label, action| MenuItem::new(id, label, Scope::Window, action);
    let disabled = |id, label| {
        let mut row = item(id, label, Action::Submenu);
        row.enabled = Err("comes with tabs and profiles");
        row.capability = Some(Capability::ManageSessions);
        row
    };
    let mut view = item("xiu.view", "View", Action::Submenu);
    view.children
        .push(item("xiu.view.text", "Show/hide text", Action::ToggleText));
    let mut close = item("xiu.close.window", "Close window", Action::CloseWindow);
    close.capability = Some(Capability::Close);
    Menu::new(
        Identity::Menu,
        vec!["Menu".into()],
        vec![
            item("xiu.root", "Root terminal", Action::Root),
            view,
            item("xiu.help", "Help", Action::Help),
            disabled("xiu.sessions", "Sessions & Preferences"),
            disabled("xiu.sessions.new", "New → Shell / WSL / SSH"),
            close,
        ],
        0,
    )
}

/// One command per line, in the same order as the caller's command list.
pub fn help(commands: impl IntoIterator<Item = (&'static str, &'static str)>) -> Menu {
    let mut menu = Menu::new(
        Identity::Reserved(Reserved::Notice),
        vec!["Help".into()],
        vec![MenuItem::new(
            "xiu.help.ok",
            "OK",
            Scope::Window,
            Action::Ok,
        )],
        0,
    );
    menu.title_lines.extend(
        commands
            .into_iter()
            .map(|(name, description)| format!("{name}  {description}")),
    );
    menu.help_line = Some(1);
    menu
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    Home,
    End,
    Tab,
    BackTab,
    Enter,
    Escape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuOutcome {
    Stay,
    Back,
    Activate(Action),
}

/// Shared by Enter and a release on a drawn row. The parent remembers its focus.
pub fn activate(menu: &mut Menu, index: usize) -> MenuOutcome {
    let Some(item) = menu.items.get(index).filter(|i| i.enabled.is_ok()) else {
        return MenuOutcome::Stay;
    };
    menu.focus = index;
    if !item.children.is_empty() {
        let default = item
            .children
            .iter()
            .position(|i| i.enabled.is_ok())
            .unwrap_or(0);
        let child = Menu::new(
            menu.identity,
            vec![item.label.clone()],
            item.children.clone(),
            default,
        );
        menu.open_child(child);
        return MenuOutcome::Stay;
    }
    if item.action == Action::Ok
        && let Some(parent) = menu.parent.take()
    {
        *menu = *parent;
        return MenuOutcome::Stay;
    }
    MenuOutcome::Activate(item.action)
}

pub fn key(menu: &mut Menu, key: MenuKey) -> MenuOutcome {
    if let Some(line) = &mut menu.help_line {
        let last = menu.title_lines.len().saturating_sub(1).max(1);
        match key {
            MenuKey::Up => *line = line.saturating_sub(1).max(1),
            MenuKey::Down => *line = line.saturating_add(1).min(last),
            MenuKey::Home => *line = 1,
            MenuKey::End => *line = last,
            _ => {}
        }
    }
    match key {
        MenuKey::Enter => return activate(menu, menu.focus),
        MenuKey::Escape => {
            if let Some(parent) = menu.parent.take() {
                *menu = *parent;
                return MenuOutcome::Stay;
            }
            return menu
                .items
                .iter()
                .find(|i| {
                    i.enabled.is_ok()
                        && matches!(i.action, Action::Cancel | Action::KeepTab | Action::Ok)
                })
                .map_or(MenuOutcome::Back, |i| MenuOutcome::Activate(i.action));
        }
        _ => {}
    }
    let count = menu.items.len();
    let forwards = matches!(key, MenuKey::Home | MenuKey::Tab | MenuKey::Down);
    for offset in 0..count {
        let index = match key {
            MenuKey::Home => offset,
            MenuKey::End => count - 1 - offset,
            _ if forwards => (menu.focus + 1 + offset) % count,
            _ => (menu.focus + count - 1 - offset) % count,
        };
        if menu.items[index].enabled.is_ok() {
            menu.focus = index;
            break;
        }
    }
    MenuOutcome::Stay
}

/// Rectangles are half open, as are the GPU's scissors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn contains(self, (x, y): (f64, f64)) -> bool {
        x >= self.x as f64
            && x < (self.x + self.width) as f64
            && y >= self.y as f64
            && y < (self.y + self.height) as f64
    }
}

#[derive(Clone, Copy)]
pub enum Anchor {
    Center,
    Below { x: u32, y: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub panel: Rect,
    pub title: Vec<Rect>,
    pub title_text: Vec<String>,
    pub rows: Vec<Rect>,
    pub row_text: Vec<Vec<String>>,
    pub first_item: usize,
    pub focus: Rect,
}

fn ellipsis(mut line: String, columns: usize, width: &impl Fn(char) -> usize) -> String {
    let mut used: usize = line.chars().map(width).sum();
    while used + width('…') > columns {
        let Some(c) = line.pop() else { return line };
        used -= width(c);
    }
    line.push('…');
    line
}

/// Keep a disabled command and its explanation together. Prefer word breaks,
/// splitting a single long word only when no whole word fits.
fn wrap_row(mut text: &str, columns: usize, width: &impl Fn(char) -> usize) -> Vec<String> {
    let mut lines = Vec::new();
    while !text.is_empty() {
        let mut used = 0;
        let end = text.char_indices().find_map(|(i, c)| {
            used += width(c);
            (used > columns).then_some(i)
        });
        let Some(end) = end else {
            lines.push(text.into());
            break;
        };
        if end == 0 {
            // No complete glyph fits the viewport.
            break;
        }
        let split = if text.as_bytes()[end] == b' ' {
            end
        } else {
            text[..end].rfind(' ').filter(|i| *i > 0).unwrap_or(end)
        };
        let (line, rest) = text.split_at(split);
        lines.push(line.into());
        text = rest.trim_start_matches(' ');
    }
    lines
}

/// Wrap ordinary titles, reserving only one row for the paste preview. Read only
/// the visible prefix, even when a program name or clipboard line is very long.
fn title_lines(
    menu: &Menu,
    columns: usize,
    limit: usize,
    width: &impl Fn(char) -> usize,
) -> Vec<String> {
    let mut out = Vec::new();
    if columns == 0 || limit == 0 {
        return out;
    }
    if let Some(start) = menu.help_line {
        for line in menu
            .title_lines
            .iter()
            .take(1)
            .chain(menu.title_lines.iter().skip(start))
            .take(limit)
        {
            let mut used = 0;
            let mut clipped = false;
            let shown = line
                .chars()
                .take_while(|c| {
                    used += width(*c);
                    clipped = used > columns;
                    !clipped
                })
                .collect();
            out.push(if clipped {
                ellipsis(shown, columns, width)
            } else {
                shown
            });
        }
        return out;
    }
    'titles: for (index, text) in menu.title_lines.iter().enumerate() {
        if out.len() == limit {
            let last = out.pop().unwrap();
            out.push(ellipsis(last, columns, width));
            break;
        }
        let preview = index == 1 && menu.identity == Identity::Reserved(Reserved::Trust);
        let mut line = String::new();
        let mut used = 0;
        for c in text.chars() {
            let span = width(c);
            if used + span > columns {
                if preview || out.len() + 1 == limit || span > columns {
                    out.push(ellipsis(line, columns, width));
                    continue 'titles;
                }
                out.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push(c);
            used += span;
        }
        out.push(line);
    }
    out
}

/// `width` is the terminal renderer’s per-scalar column measure. Passing it in
/// keeps xiu-core independent of the emulator and its platform width policies.
pub fn layout(
    menu: &Menu,
    viewport: (u32, u32),
    cell: CellSize,
    scale: f64,
    anchor: Anchor,
    width: impl Fn(char) -> usize,
) -> Layout {
    let (vw, vh) = viewport;
    let cw = cell.width.max(1);
    let ch = cell.height.max(1);
    let row_h = ch.max((24.0 * scale).ceil() as u32).max(1);
    let pad = cw.min(vw / 8);
    let mark = if matches!(menu.identity, Identity::Reserved(_)) {
        2 * cw
    } else {
        0
    };
    let text_cap = (vw.saturating_sub(2 * pad + mark) / cw).min(72) as usize;
    let row_labels: Vec<_> = menu.items.iter().map(MenuItem::row_label).collect();
    let content_cols = menu
        .title_lines
        .iter()
        .chain(&row_labels)
        .map(|s| {
            s.chars()
                .scan(0, |cols, c| {
                    if *cols >= text_cap {
                        return None;
                    }
                    *cols += width(c);
                    Some(*cols)
                })
                .last()
                .unwrap_or(0)
        })
        .max()
        .unwrap_or(0)
        .max(12)
        .min(text_cap);
    let panel_w = (content_cols as u32 * cw + 2 * pad + mark).min(vw);
    let columns = (panel_w.saturating_sub(2 * pad) / cw) as usize;
    let all_text: Vec<_> = menu
        .items
        .iter()
        .zip(row_labels)
        .map(|(item, label)| {
            if item.enabled.is_err() {
                wrap_row(&label, columns, &width)
            } else {
                vec![label]
            }
        })
        .collect();
    let heights: Vec<_> = all_text
        .iter()
        .map(|lines| row_h.max(ch * lines.len() as u32))
        .collect();
    let tallest = heights.iter().copied().max().unwrap_or(row_h);
    // Leave space for one wrapped explanation beside the enabled focus row.
    // At the smallest heights the Menu target already identifies the panel.
    let minimum = row_h + if tallest > row_h { tallest } else { ch };
    let desired_rows: u32 = heights.iter().sum();
    let vpad = (ch / 2).min(vh.saturating_sub(minimum) / 2);
    let room = vh.saturating_sub(2 * vpad);
    let title_limit = if menu.help_line.is_some() {
        (room.saturating_sub(row_h) / ch) as usize
    } else if room >= row_h + ch && (tallest == row_h || room >= minimum + ch) {
        ((room.saturating_sub(desired_rows) / ch).clamp(1, 4)) as usize
    } else {
        0
    };
    let title_text = title_lines(menu, content_cols, title_limit, &width);
    let title_h = ch * title_text.len() as u32;
    let row_room = room.saturating_sub(title_h);
    let mut first_item = menu.focus.min(heights.len().saturating_sub(1));
    let mut past = first_item;
    let mut used = 0;
    for &h in &heights[first_item..] {
        if used + h > row_room && past > first_item {
            break;
        }
        used += h.min(row_room);
        past += 1;
    }
    while first_item > 0 && used + heights[first_item - 1] <= row_room {
        first_item -= 1;
        used += heights[first_item];
    }
    let panel_h = 2 * vpad + title_h + used;
    let (x, y) = match anchor {
        Anchor::Center => ((vw - panel_w) / 2, (vh - panel_h) / 2),
        Anchor::Below { x, y } => (x.min(vw - panel_w), y.min(vh - panel_h)),
    };
    let panel = Rect {
        x,
        y,
        width: panel_w,
        height: panel_h,
    };
    let title = (0..title_text.len())
        .map(|i| Rect {
            x: (x + pad + mark).min(x + panel_w),
            y: y + vpad + i as u32 * ch,
            width: panel_w.saturating_sub(2 * pad + mark),
            height: ch,
        })
        .collect();
    let rows: Vec<_> = heights[first_item..past]
        .iter()
        .scan(y + vpad + title_h, |y, h| {
            let rect = Rect {
                x,
                y: *y,
                width: panel_w,
                height: row_room.min(*h),
            };
            *y += rect.height;
            Some(rect)
        })
        .collect();
    let focus = rows
        .get(menu.focus.saturating_sub(first_item))
        .copied()
        .unwrap_or_default();
    Layout {
        panel,
        title,
        title_text,
        rows,
        row_text: all_text
            .into_iter()
            .skip(first_item)
            .take(past - first_item)
            .collect(),
        first_item,
        focus,
    }
}

pub fn hit(layout: &Layout, point: (f64, f64)) -> Option<usize> {
    layout
        .rows
        .iter()
        .position(|r| r.contains(point))
        .map(|i| layout.first_item + i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::question;

    #[test]
    fn both_disabled_explanations_fit_their_rows_in_a_twenty_by_six_menu() {
        let mut m = window_menu();
        let cell = CellSize {
            width: 9,
            height: 16,
        };
        let mut seen = [false; 2];
        for _ in 0..4 {
            let g = layout(
                &m,
                (180, 96),
                cell,
                1.,
                Anchor::Below { x: 94, y: 29 },
                |_| 1,
            );
            for (i, row) in g.rows.iter().enumerate() {
                let n = g.first_item + i;
                if m.items[n].enabled.is_err() {
                    let cols = (row.width - 2 * cell.width) / cell.width;
                    let lines = row.height / cell.height;
                    assert!(
                        cols * lines >= m.items[n].row_label().chars().count() as u32,
                        "disabled row {n} cannot display its reason"
                    );
                    let labels = &g.row_text[i];
                    assert!(labels.iter().all(|s| s.chars().count() <= cols as usize));
                    assert!(labels.len() <= lines as usize);
                    assert_eq!(labels.join(" "), m.items[n].row_label());
                    assert_eq!(
                        hit(&g, (row.x as f64, (row.y + row.height - 1) as f64)),
                        Some(n)
                    );
                    assert_eq!(activate(&mut m, n), MenuOutcome::Stay);
                    seen[n - 3] = true;
                }
            }
            key(&mut m, MenuKey::Down);
            assert!(m.items[m.focus].enabled.is_ok());
        }
        assert_eq!(seen, [true, true]);
    }

    #[test]
    fn window_menu_commands_and_disabled_reasons_belong_to_the_window() {
        let mut m = window_menu();
        assert_eq!(
            m.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            [
                "xiu.root",
                "xiu.view",
                "xiu.help",
                "xiu.sessions",
                "xiu.sessions.new",
                "xiu.close.window"
            ]
        );
        assert!(m.items.iter().all(|i| i.scope == Scope::Window));
        for i in [3, 4] {
            assert_eq!(m.items[i].enabled, Err("comes with tabs and profiles"));
            assert!(
                m.items[i]
                    .row_label()
                    .ends_with("comes with tabs and profiles")
            );
            assert_eq!(activate(&mut m, i), MenuOutcome::Stay);
            assert_eq!(m.focus, 0);
        }
        assert_eq!(activate(&mut m, 1), MenuOutcome::Stay);
        assert_eq!(
            key(&mut m, MenuKey::Enter),
            MenuOutcome::Activate(Action::ToggleText)
        );
        assert_eq!(key(&mut m, MenuKey::Escape), MenuOutcome::Stay);
        assert_eq!(m.items[m.focus].id, "xiu.view");
        assert_eq!(
            activate(&mut m, 5),
            MenuOutcome::Activate(Action::CloseWindow)
        );
        assert_eq!(activate(&mut m, 2), MenuOutcome::Activate(Action::Help));
        m.open_child(help([("help", "list commands")]));
        assert_eq!(key(&mut m, MenuKey::Enter), MenuOutcome::Stay);
        assert_eq!(m.items[m.focus].id, "xiu.help");
    }

    #[test]
    fn pointer_and_keyboard_share_enabled_actions_and_restore_submenu_focus() {
        let item = |id| MenuItem::new(id, id, Scope::Window, Action::Help);
        let mut disabled = item("xiu.sessions");
        disabled.enabled = Err("comes with tabs and profiles");
        let mut child = item("xiu.view");
        child.children = vec![item("xiu.view.text")];
        let mut menu = Menu::new(
            Identity::Menu,
            vec!["Menu".into()],
            vec![item("xiu.root"), disabled, child],
            0,
        );
        assert!(
            menu.items[1]
                .row_label()
                .contains("comes with tabs and profiles")
        );
        assert_eq!(activate(&mut menu, 1), MenuOutcome::Stay);
        assert_eq!(menu.focus, 0);
        for (k, f) in [
            (MenuKey::Down, 2),
            (MenuKey::Tab, 0),
            (MenuKey::BackTab, 2),
            (MenuKey::Up, 0),
            (MenuKey::End, 2),
            (MenuKey::Home, 0),
        ] {
            assert_eq!(key(&mut menu, k), MenuOutcome::Stay);
            assert_eq!(menu.focus, f);
        }
        assert_eq!(activate(&mut menu, 2), MenuOutcome::Stay);
        assert_eq!(menu.items[menu.focus].id, "xiu.view.text");
        assert_eq!(key(&mut menu, MenuKey::Escape), MenuOutcome::Stay);
        assert_eq!(menu.items[menu.focus].id, "xiu.view");
        assert_eq!(key(&mut menu, MenuKey::Escape), MenuOutcome::Back);
    }

    #[test]
    fn drawn_rows_are_inside_the_viewport_and_each_pixel_hits_its_item() {
        let mut menu = question::close(
            "a very long job name ".repeat(30),
            &[Action::InterruptAndClose, Action::CloseNow, Action::Cancel],
            Action::Cancel,
        );
        for scale in [1., 1.5, 2.] {
            let cell = CellSize {
                width: (9. * scale) as u32,
                height: (16. * scale) as u32,
            };
            for viewport in [(900, 600), (20 * cell.width, 6 * cell.height)] {
                for anchor in [
                    Anchor::Center,
                    Anchor::Below {
                        x: viewport.0 - 1,
                        y: viewport.1 - 1,
                    },
                ] {
                    for focus in 0..menu.items.len() {
                        menu.focus = focus;
                        let g = layout(&menu, viewport, cell, scale, anchor, |_| 1);
                        assert!(
                            g.panel.x + g.panel.width <= viewport.0
                                && g.panel.y + g.panel.height <= viewport.1
                        );
                        assert!(g.title.len() <= 4);
                        assert!(g.title_text.last().unwrap().ends_with('…'));
                        assert_eq!(g.focus, g.rows[menu.focus - g.first_item]);
                        for (i, r) in g.rows.iter().enumerate() {
                            assert!(r.height >= (24. * scale) as u32);
                            assert_eq!(hit(&g, (r.x as f64, r.y as f64)), Some(g.first_item + i));
                            assert_eq!(
                                hit(
                                    &g,
                                    ((r.x + r.width - 1) as f64, (r.y + r.height - 1) as f64)
                                ),
                                Some(g.first_item + i)
                            );
                            assert_eq!(hit(&g, ((r.x + r.width) as f64, r.y as f64)), None);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn paste_preview_fits_one_row_and_uses_the_supplied_column_measure() {
        let menu = question::paste(&"界".repeat(200), 2);
        let g = layout(
            &menu,
            (240, 200),
            CellSize {
                width: 10,
                height: 16,
            },
            1.,
            Anchor::Center,
            |c| if c == '界' { 2 } else { 1 },
        );
        assert_eq!(g.title.len(), 2);
        assert!(g.title_text[1].ends_with('…'));
        let columns: usize = g.title_text[1]
            .chars()
            .map(|c| if c == '界' { 2 } else { 1 })
            .sum();
        assert!(columns * 10 <= g.title[1].width as usize);
    }
}
