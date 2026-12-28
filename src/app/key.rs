use alacritty_terminal::grid::Scroll;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

use super::*;
use crate::about::ProjectLink;
use crate::input::{Mods, application_key, key_sequence};
use crate::workspace::cycle;

impl App {
    pub fn key_down(&mut self, key: u16, mods: Mods, repeat: bool) -> bool {
        // A dialog may disappear on the first key press. Keep its repeats
        // from submitting a pending shell command or opening the same link twice.
        let bit = match key {
            VK_RETURN => 1,
            VK_SPACE => 2,
            VK_ESCAPE => 4,
            VK_C => 8,
            _ => return self.key(key, mods),
        };
        if repeat && self.held_ui_keys & bit != 0 {
            return true;
        }
        self.held_ui_keys &= !bit;
        let ui_action = match key {
            VK_C if !mods.ctrl => false,
            VK_SPACE | VK_C => self.settings && self.editor.is_none() && !mods.alt,
            _ => self.modal() || self.editor.is_some() || self.menu.is_some(),
        };
        if ui_action {
            self.held_ui_keys |= bit;
            if repeat {
                return true;
            }
        }
        self.key(key, mods)
    }

    // Handled before TranslateMessage so a shortcut cannot leak a second WM_CHAR
    // (especially Ctrl+C, Alt combinations and Enter) into the child shell.
    pub(super) fn key(&mut self, key: u16, mods: Mods) -> bool {
        use Action as A;
        let Mods { ctrl, shift, alt } = mods;
        if (alt && matches!(key, VK_SPACE | VK_F4)) || key == VK_PROCESSKEY {
            return false;
        }
        if key == VK_ESCAPE && (self.modal() || self.editor.is_some() || self.menu.is_some()) {
            self.dismiss();
            return true;
        }
        if let Some(tasks) = self.confirm.as_mut().and_then(|c| c.tasks.as_mut()) {
            match key {
                VK_UP => tasks.select(tasks.selected.saturating_sub(1)),
                VK_DOWN => tasks.select(tasks.selected + 1),
                VK_HOME => tasks.select(0),
                VK_END => tasks.select(tasks.rows.len() - 1),
                VK_PRIOR => tasks.select(tasks.selected.saturating_sub(TaskList::PAGE)),
                VK_NEXT => tasks.select(tasks.selected + TaskList::PAGE),
                VK_TAB => {
                    tasks.button = match (tasks.button, shift) {
                        (None, false) | (Some(A::Accept), true) => Some(A::Cancel),
                        (None, true) | (Some(A::Cancel), false) => Some(A::Accept),
                        _ => None,
                    };
                }
                VK_RETURN => {
                    let action = tasks.focused();
                    self.act(action);
                }
                _ => {}
            }
            self.invalidate();
            return true;
        }
        if self.confirm.is_some() {
            if key == VK_RETURN {
                self.act(A::Accept);
            }
            return true;
        }
        if let Some(menu) = &mut self.menu {
            let count = menu.items.len();
            let focused = menu
                .index
                .or_else(|| menu.items.iter().position(|e| e.action == self.hover));
            match key {
                VK_LEFT | VK_RIGHT if matches!(menu.list, List::Themes(_)) => {
                    self.act(A::Browse(key == VK_RIGHT));
                }
                VK_UP | VK_DOWN | VK_HOME | VK_END | VK_TAB => {
                    let backwards = key == VK_UP || (key == VK_TAB && shift);
                    let i = match (key, focused, backwards) {
                        (VK_HOME, ..) => 0,
                        (VK_END, ..) => count - 1,
                        (_, Some(i), true) => (i + count - 1) % count,
                        (_, Some(i), false) => (i + 1) % count,
                        (_, None, true) => count - 1,
                        _ => 0,
                    };
                    menu.index = Some(i);
                    let capacity = self.scene.menu_capacity.max(1);
                    menu.first = menu.first.min(i).max((i + 1).saturating_sub(capacity));
                }
                VK_RETURN | VK_RIGHT => {
                    let index = focused
                        .or_else(|| menu.items.iter().position(|e| e.selected))
                        .unwrap_or(0);
                    let action = menu.items[index].action;
                    self.act(action);
                }
                VK_LEFT => self.dismiss(),
                _ => {}
            }
            self.invalidate();
            return true;
        }
        if self.editor.is_some() {
            return self.edit_key(key, mods);
        }
        let modal = self.modal();
        let mode = if modal {
            TermMode::empty()
        } else {
            self.session()
                .map(Session::mode)
                .unwrap_or_else(TermMode::empty)
        };
        if !modal
            && application_key(key, mods, mode)
            && let Some(bytes) = key_sequence(key, mods, mode)
            && let Some(session) = self.session()
        {
            session.type_input(bytes);
            return true;
        }
        if key == VK_F1 {
            self.act(A::Help);
            return true;
        }
        if ctrl && key == VK_OEM_COMMA {
            self.act(A::Settings);
            return true;
        }
        if ctrl
            && matches!(
                key,
                VK_OEM_PLUS | VK_ADD | VK_OEM_MINUS | VK_SUBTRACT | VK_0
            )
        {
            let delta = match key {
                VK_0 => 0,
                VK_OEM_PLUS | VK_ADD => 1,
                _ => -1,
            };
            self.change_size(delta);
            return true;
        }
        if modal {
            if self.settings && !self.help && !alt {
                self.settings_key(key, ctrl, shift);
            }
            return true;
        }
        let group = self.group();
        let binding = match key {
            VK_F2 => A::Edit(Field::RenameTab(self.ws.active)),
            VK_T if ctrl && shift => A::Open(List::Shells(Choice::New(group))),
            VK_T if ctrl => A::New(group),
            VK_N if ctrl && shift => A::Duplicate(self.ws.active),
            VK_G if ctrl && shift => A::Edit(Field::NewGroup),
            VK_D if ctrl && shift => A::Split(Axis::Right),
            VK_E if ctrl && shift => A::Split(Axis::Down),
            VK_W if ctrl && shift => A::ClosePane,
            VK_A if ctrl && shift => A::SelectAll,
            VK_B if ctrl => A::Sidebar,
            VK_P if ctrl => A::Edit(Field::Search),
            VK_F if ctrl => A::Edit(Field::Find),
            VK_C if ctrl && (shift || self.session().is_some_and(Session::has_selection)) => {
                A::Copy
            }
            VK_INSERT if ctrl => A::Copy,
            VK_V if ctrl => A::Paste,
            VK_INSERT if shift => A::Paste,
            VK_TAB if ctrl => self.ws.adjacent_tab(shift).map_or(A::Block, A::Activate),
            VK_1..=VK_9 if ctrl => {
                let tab = self.ws.tabs().nth((key - VK_1) as usize);
                tab.map_or(A::Block, |t| A::Activate(t.id))
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if alt && shift => self.next_pane(key),
            VK_PRIOR | VK_NEXT | VK_HOME | VK_END if shift && !ctrl && !alt => {
                if let Some(s) = self.session() {
                    s.scroll(match key {
                        VK_PRIOR => Scroll::PageUp,
                        VK_NEXT => Scroll::PageDown,
                        VK_HOME => Scroll::Top,
                        _ => Scroll::Bottom,
                    });
                    self.show_scrollbar(self.active());
                }
                self.invalidate();
                return true;
            }
            VK_RETURN if self.session().is_none_or(Session::ended) => A::Restart,
            _ => A::None,
        };
        if binding != A::None {
            self.act(binding);
            return true;
        }
        if let Some(s) = self.session()
            && let Some(data) = key_sequence(key, mods, mode)
        {
            s.type_input(data);
            return true;
        }
        false
    }

    fn settings_key(&mut self, key: u16, ctrl: bool, shift: bool) {
        use Action as A;
        if (key == VK_TAB && ctrl) || (!ctrl && matches!(key, VK_LEFT | VK_RIGHT)) {
            let previous = key == VK_LEFT || (key == VK_TAB && shift);
            if let Some(page) = cycle(Page::ALL.into_iter(), Some(self.page), previous) {
                self.act(A::Page(page));
            }
            return;
        }
        if self.page != Page::About {
            return;
        }
        match key {
            VK_TAB | VK_UP | VK_DOWN if !ctrl => {
                let items = std::iter::once(A::CopyVersion)
                    .chain(ProjectLink::ALL.map(A::Project))
                    .chain([A::Dismiss]);
                let previous = key == VK_UP || (key == VK_TAB && shift);
                self.about_focus = cycle(items, self.about_focus, previous);
                self.tooltip = false;
                self.invalidate();
            }
            VK_RETURN | VK_SPACE if !ctrl => {
                if let Some(action) = self.about_focus {
                    self.act(action);
                }
            }
            VK_C if ctrl => match self.about_focus {
                Some(A::Project(link)) => self.copy_text(link.url(), "已复制链接"),
                _ => self.act(A::CopyVersion),
            },
            _ => {}
        }
    }

    fn next_pane(&self, key: u16) -> Action {
        let Some(current) = self.layout.pane(self.active()) else {
            return Action::Block;
        };
        let origin = current.bounds.mid();
        let best = self
            .layout
            .panes
            .iter()
            .filter_map(|pane| {
                let center = pane.bounds.mid();
                let (dx, dy) = (center.x - origin.x, center.y - origin.y);
                let (along, across) = match key {
                    VK_LEFT => (-dx, dy),
                    VK_RIGHT => (dx, dy),
                    VK_UP => (-dy, dx),
                    _ => (dy, dx),
                };
                if along <= 1. {
                    return None;
                }
                Some((pane.id, along + 2. * across.abs()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        best.map_or(Action::Block, |(id, _)| Action::Focus(id))
    }

    fn edit_key(&mut self, key: u16, mods: Mods) -> bool {
        let field = self.editor.as_ref().unwrap().field;
        if matches!(key, VK_UP | VK_DOWN) && field == Field::Search {
            let editor = self.editor.as_ref().unwrap();
            let count = self.filtered(&editor.text.value).len();
            if count > 0 {
                let i = editor.index;
                self.editor.as_mut().unwrap().index = if key == VK_UP {
                    (i + count - 1) % count
                } else {
                    (i + 1) % count
                };
                self.reveal = true;
                self.invalidate();
            }
            return true;
        }
        if key == VK_RETURN || key == VK_F3 {
            if field == Field::Find {
                self.act(Action::NextMatch(!mods.shift));
            } else if key == VK_RETURN {
                self.act(Action::Submit);
            }
            return true;
        }
        let editor = self.editor.as_mut().unwrap();
        let text = &mut editor.text;
        let mut changed = false;
        if mods.ctrl {
            match key {
                VK_A => {
                    text.anchor = 0;
                    text.caret = text.value.len();
                }
                VK_C | VK_X => {
                    if platform::copy(self.hwnd, &text.value[text.range()]) && key == VK_X {
                        text.replace("");
                        changed = true;
                    }
                }
                VK_V => {
                    if let Some(data) = platform::paste(self.hwnd) {
                        text.replace(&data);
                        changed = true;
                    }
                }
                _ => {}
            }
        } else if text.navigate(key, mods.shift) {
            changed = matches!(key, VK_DELETE | VK_BACK);
        } else {
            return key == VK_TAB;
        }
        if changed {
            self.edited();
        }
        self.invalidate();
        true
    }

    fn edited(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.index = 0;
            match editor.field {
                Field::Find if !editor.text.value.is_empty() => {
                    editor.find_pending = true;
                    editor.matched = true;
                    self.timer(FIND, 70);
                }
                Field::Find => self.find(false, false),
                Field::Search => self.list_scroll = 0.,
                _ => {}
            }
        }
    }

    pub fn character(&mut self, unit: u16, alt: bool) {
        if (0xd800..=0xdbff).contains(&unit) {
            self.high_surrogate = Some(unit);
            return;
        }
        let high = self.high_surrogate.take();
        let ch = if let Some(hi) = high
            && (0xdc00..=0xdfff).contains(&unit)
        {
            char::decode_utf16([hi, unit]).next().and_then(|ch| ch.ok())
        } else {
            char::from_u32(unit as u32)
        };
        let Some(ch) = ch.filter(|c| !c.is_control()) else {
            return;
        };
        if self.menu.is_some() || self.confirm.is_some() {
            return;
        }
        let mut buf = [0; 4];
        let text = ch.encode_utf8(&mut buf);
        if let Some(editor) = self.editor.as_mut() {
            editor.text.replace(text);
            self.edited();
            self.invalidate();
        } else if !self.modal()
            && let Some(s) = self.session()
        {
            if alt {
                s.type_input(format!("\x1b{ch}"));
            } else {
                s.type_input(text.as_bytes());
            }
        }
    }

    pub fn drop_files(&mut self, paths: Vec<String>) {
        if self.modal() || self.editor.is_some() || self.menu.is_some() {
            return;
        }
        let shell = &self.ws.current().current().shell;
        let text = paths
            .into_iter()
            .map(|mut path| match shell {
                Shell::PowerShell51 | Shell::Pwsh => format!("'{}'", path.replace('\'', "''")),
                Shell::Cmd => format!("\"{path}\""),
                Shell::GitBash | Shell::Wsl(_) => {
                    path = path.replace('\\', "/");
                    if path.as_bytes().get(1) == Some(&b':')
                        && path.as_bytes()[0].is_ascii_alphabetic()
                    {
                        let base = if matches!(shell, Shell::Wsl(_)) {
                            "/mnt"
                        } else {
                            ""
                        };
                        path = format!("{base}/{}{}", path[..1].to_ascii_lowercase(), &path[2..]);
                    }
                    format!("'{}'", path.replace('\'', "'\\''"))
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(s) = self.session() {
            s.paste(&text);
        }
    }
}
