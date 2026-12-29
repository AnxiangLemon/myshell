use std::ptr::null_mut;

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::Side;
use alacritty_terminal::selection::SelectionType;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};

use super::*;
use crate::input::{Mods, mouse_sequence};
use crate::layout::{Divider, PaneRect};
use crate::workspace::{MAX_SIDEBAR_WIDTH, MIN_SIDEBAR_WIDTH};

fn moved(from: Pt, to: Pt) -> bool {
    (to.x - from.x).abs().max((to.y - from.y).abs()) > 4.
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Drag {
    Side,
    Divider(Divider),
    Selection(PaneRect),
    Link(PaneRect, Pt),
    Mouse(PaneRect, usize),
    Scroll(Id, f32),
    Tab(Id, Pt, bool),
}

impl App {
    pub fn hit(&self, point: Pt) -> Action {
        self.scene.hit(point)
    }

    pub fn cursor(&self) {
        let icon = match self.hover {
            Action::ResizeSide | Action::ResizePane(_, Axis::Right) => IDC_SIZEWE,
            Action::ResizePane(_, Axis::Down) => IDC_SIZENS,
            Action::Focus(_) if self.navigation.hover.is_some() => IDC_HAND,
            Action::Focus(_) | Action::Text => IDC_IBEAM,
            Action::None
            | Action::Block
            | Action::Caption
            | Action::Scroll(_)
            | Action::CloseMenu
            | Action::Dismiss => IDC_ARROW,
            _ => IDC_HAND,
        };
        unsafe {
            SetCursor(LoadCursorW(null_mut(), icon));
        }
    }

    pub fn leave(&mut self) {
        // WM_MOUSELEAVE consumes the registration even during capture.
        self.tracking_leave = false;
        if self.drag.is_none() {
            self.mouse = pt(-100., -100.);
            self.hover = Action::None;
            self.navigation.hover = None;
            self.tooltip = false;
            self.invalidate();
        }
    }

    pub fn mouse_move(&mut self, p: Pt, mods: Mods) {
        let old = self.mouse;
        self.mouse = p;
        let hit = self.hit(p);
        if !self.tracking_leave && self.layout.screen().contains(p) {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd as _,
                dwHoverTime: 0,
            };
            self.tracking_leave = unsafe { TrackMouseEvent(&mut track) != 0 };
        }
        // WM_MOUSEMOVE may also be sent when the window changes under a
        // stationary pointer. Only real movement renews the idle timeout.
        if old != p
            && self.drag.is_none()
            && let Action::Scroll(id) = hit
        {
            if self.scroll_hint != Some(id) {
                self.invalidate();
            }
            self.show_scrollbar(id);
        }
        let entered = hit != self.hover;
        if entered {
            self.hover = hit;
            self.tooltip = false;
            if let Action::JumpToTask(id) = hit
                && let Some(tasks) = self.confirm.as_mut().and_then(|c| c.tasks.as_mut())
                && let Some(index) = tasks.rows.iter().position(|row| row.pane == id)
            {
                tasks.select(index);
            }
            if hit.hint().is_some() || matches!(hit, Action::Activate(_)) {
                self.timer(TOOLTIP, 600);
            }
            if let Some(menu) = self.menu.as_mut() {
                menu.index = None;
            }
            self.invalidate();
            self.cursor();
        }
        // Terminal mouse protocols report whole cells. Avoid taking the PTY
        // lock or rescanning a Ctrl-hovered line for every pixel in a cell.
        // Actual output changes still refresh the link during painting.
        let prev = self.navigation.modifiers;
        let same_cell = |area: PaneRect| {
            let (x, y, _) = area.point(old);
            let (col, row, _) = area.point(p);
            (x, y, prev.ctrl, prev.alt, prev.shift) == (col, row, mods.ctrl, mods.alt, mods.shift)
        };
        if self.drag.is_none()
            && let Action::Focus(id) = hit
            && let Some(area) = self.layout.pane(id)
        {
            let changed = entered || !same_cell(area);
            // Padding clamps to the first/last cell, but can't contain links.
            if changed || area.grid.contains(old) != area.grid.contains(p) {
                self.modifiers(mods);
            }
            if changed && !mods.shift {
                self.report_motion(area, None, mods, p);
            }
            return;
        }
        self.modifiers(mods);
        match self.drag {
            Some(Drag::Link(area, from)) => {
                if moved(from, p) {
                    self.navigation.pressed = None;
                    self.navigation.hover = None;
                    self.cursor();
                    if let Some(s) = self.sessions.get(&area.id) {
                        let (x, y, right) = area.point(from);
                        s.select(
                            x,
                            y,
                            if right { Side::Right } else { Side::Left },
                            Some(SelectionType::Simple),
                        );
                        let (x, y, right) = area.point(p);
                        s.select(x, y, if right { Side::Right } else { Side::Left }, None);
                    }
                    self.drag = Some(Drag::Selection(area));
                }
            }
            Some(Drag::Side) => {
                self.ws.settings.sidebar_width = p.x.clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH);
                self.relayout();
            }
            Some(Drag::Divider(divider)) => {
                if let Some(Node::Split { ratio, .. }) =
                    self.ws.current_mut().root.node_mut(divider.id)
                {
                    *ratio = divider.ratio(p);
                    self.relayout();
                }
            }
            Some(Drag::Selection(area)) => {
                // Selection endpoints include the cell half. Outside the pane
                // each move can scroll even if the clamped cell hasn't changed.
                let point = area.point(p);
                if p.y >= area.bounds.y && p.y <= area.bounds.bottom() && point == area.point(old) {
                    return;
                }
                if let Some(s) = self.sessions.get(&area.id) {
                    if p.y < area.bounds.y {
                        s.scroll(Scroll::Delta(1));
                    }
                    if p.y > area.bounds.bottom() {
                        s.scroll(Scroll::Delta(-1));
                    }
                    let (col, row, right) = point;
                    s.select(col, row, if right { Side::Right } else { Side::Left }, None);
                }
            }
            Some(Drag::Mouse(area, button)) => {
                if !same_cell(area) {
                    self.report_motion(area, Some(button), mods, p);
                }
                return;
            }
            Some(Drag::Tab(id, from, started)) => {
                let moving = started || (p.x - from.x).abs() + (p.y - from.y).abs() > 5.;
                self.drag = Some(Drag::Tab(id, from, moving));
                if moving {
                    let list = self.sidebar_list();
                    if p.y < list.y + 12. {
                        self.list_scroll = (self.list_scroll - 12.).max(0.);
                    }
                    if p.y > list.bottom() - 12. {
                        self.list_scroll += 12.;
                    }
                }
            }
            Some(Drag::Scroll(id, grab)) => self.drag_scroll(id, grab, p.y),
            None => return,
        }
        self.invalidate();
    }

    fn report_motion(&self, area: PaneRect, held: Option<usize>, mods: Mods, p: Pt) {
        let Some(s) = self.sessions.get(&area.id) else {
            return;
        };
        let mode = s.mode();
        if mode.contains(TermMode::MOUSE_MOTION)
            || (held.is_some() && mode.contains(TermMode::MOUSE_DRAG))
        {
            let (col, row, _) = area.point(p);
            s.send(mouse_sequence(
                mode,
                32 + held.unwrap_or(3),
                col,
                row,
                false,
                mods,
            ));
        }
    }

    fn release_mouse(&self, area: PaneRect, button: usize, mods: Mods, p: Pt) {
        let Some(s) = self.sessions.get(&area.id) else {
            return;
        };
        let mode = s.mode();
        if mode.intersects(TermMode::MOUSE_MODE) {
            let (col, row, _) = area.point(p);
            s.send(mouse_sequence(mode, button, col, row, true, mods));
        }
    }

    fn drag_scroll(&self, id: Id, grab: f32, y: f32) {
        // Output can keep arriving while the thumb is held.
        if let Some(bar) = self.scene.bars.get(&id)
            && let Some(s) = self.sessions.get(&id)
        {
            s.scroll_to_offset(bar.target(y - grab * bar.thumb.h));
        }
    }

    pub fn mouse_down(&mut self, p: Pt, button: usize, double: bool, mods: Mods) {
        let hit = self.hit(p);
        if self.about_focus.take().is_some() {
            self.invalidate();
        }
        self.mouse = p;
        self.navigation.modifiers = mods;
        self.navigation.pressed = None;
        self.tooltip = false;
        if button == 1 && !matches!(hit, Action::Focus(_)) {
            if let Action::Activate(id) = hit {
                self.act(Action::CloseTab(id));
            }
            return;
        }
        if button == 2 && self.menu.take().is_some() {
            self.navigation.menu = None;
            self.invalidate();
            return;
        }
        if let Action::Focus(id) = hit
            && let Some(area) = self.layout.pane(id)
        {
            if self.active() != id || self.editor.is_some() {
                self.act(Action::Focus(id));
            }
            // Relative links use the directory at mouse-down, even before
            // the next batch of output is painted.
            if mods.ctrl || button == 2 {
                self.consume_output(id);
            }
            let Some(s) = self.sessions.get(&id) else {
                return;
            };
            let mode = s.mode();
            if mode.intersects(TermMode::MOUSE_MODE) && !mods.shift {
                let (col, row, _) = area.point(p);
                s.send(mouse_sequence(mode, button, col, row, false, mods));
                self.drag = Some(Drag::Mouse(area, button));
            } else if button != 1
                && mods.ctrl
                && !mods.alt
                && !double
                && let Some(location) = self.location_at(p, mods)
            {
                if button == 2 {
                    self.follow(location, true);
                    return;
                }
                self.navigation.pressed = Some(location);
                self.drag = Some(Drag::Link(area, p));
            } else if button == 1 {
                self.act(Action::Paste);
                return;
            } else if button == 2 {
                if s.has_selection() {
                    self.act(Action::Copy);
                } else {
                    self.navigation.menu = self.location_at(p, mods);
                    self.menu_at(List::Terminal, p);
                }
                return;
            } else {
                let (col, row, right) = area.point(p);
                let kind = if double {
                    SelectionType::Semantic
                } else if mods.alt {
                    SelectionType::Block
                } else {
                    SelectionType::Simple
                };
                s.select(
                    col,
                    row,
                    if right { Side::Right } else { Side::Left },
                    Some(kind),
                );
                self.drag = Some(Drag::Selection(area));
            }
        } else if button == 2 {
            match hit {
                Action::Activate(id) | Action::CloseTab(id) => self.menu_at(List::Tab(id), p),
                Action::ToggleGroup(id) => self.menu_at(List::Group(id), p),
                Action::OpenDirectory => self.act(Action::CopyDirectory),
                Action::Project(link) => self.copy_text(link.url(), "已复制链接"),
                _ => {}
            }
            return;
        } else {
            match hit {
                Action::Activate(id) if double => {
                    self.act(Action::Edit(Field::RenameTab(id)));
                    return;
                }
                Action::Activate(id) => self.drag = Some(Drag::Tab(id, p, false)),
                Action::ResizeSide => self.drag = Some(Drag::Side),
                Action::ResizePane(id, _) => {
                    self.drag = self
                        .layout
                        .dividers
                        .iter()
                        .find(|d| d.id == id)
                        .copied()
                        .map(Drag::Divider)
                }
                Action::Scroll(id) => {
                    if let Some(&bar) = self.scene.bars.get(&id) {
                        let grab = if bar.thumb.contains(p) {
                            (p.y - bar.thumb.y) / bar.thumb.h
                        } else {
                            0.5
                        };
                        self.drag_scroll(id, grab, p.y);
                        self.drag = Some(Drag::Scroll(id, grab));
                    }
                }
                Action::Text => {
                    if let Some(editor) = &mut self.editor {
                        let text = &mut editor.text;
                        let x = p.x - self.scene.text_origin;
                        if let Ok(nearest) = self.canvas.text_position(&text.value, 14, x) {
                            text.caret = nearest;
                            if !mods.shift {
                                text.anchor = nearest;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        self.pressed = hit;
        unsafe {
            SetCapture(self.hwnd as _);
        }
        self.invalidate();
    }

    pub fn cancel_drag(&mut self) {
        // Losing capture prevents the normal button-up from reaching us.
        if let Some(Drag::Mouse(area, button)) = self.drag {
            self.release_mouse(area, button, self.navigation.modifiers, self.mouse);
        }
        self.navigation.pressed = None;
        self.drag = None;
        self.pressed = Action::None;
        self.invalidate();
    }

    pub fn mouse_up(&mut self, p: Pt, button: usize, mods: Mods) {
        if self.pressed == Action::None && self.drag.is_none() {
            return;
        }
        self.mouse = p;
        self.navigation.modifiers = mods;
        let armed = self.navigation.pressed.take();
        let pressed = std::mem::take(&mut self.pressed);
        let hit = self.hit(p);
        let drag = self.drag.take();
        unsafe {
            ReleaseCapture();
        }
        match drag {
            Some(Drag::Link(area, from)) => {
                self.consume_output(area.id);
                // Re-read on release. Scrolling output or changing panes
                // between down and up must never open a different address.
                if button == 0
                    && mods.ctrl
                    && !mods.alt
                    && pressed == hit
                    && !moved(from, p)
                    && let Some(location) = armed
                    && self.location_at(p, mods).as_ref() == Some(&location)
                {
                    self.follow(location, false);
                }
            }
            Some(Drag::Tab(id, _, true)) => {
                match hit {
                    Action::Activate(other) | Action::CloseTab(other) => {
                        self.ws.move_tab(id, self.ws.group_of(other), Some(other))
                    }
                    Action::ToggleGroup(group)
                    | Action::New(group)
                    | Action::Open(List::Group(group)) => self.ws.move_tab(id, group, None),
                    _ => {}
                }
                self.refresh_workspace();
            }
            Some(Drag::Mouse(area, b)) => self.release_mouse(area, b, mods, p),
            Some(Drag::Side | Drag::Divider(_)) => {
                self.timer(RESIZE, RESIZE_RELEASE_MS);
                self.schedule_save();
            }
            Some(Drag::Scroll(id, _)) => self.show_scrollbar(id),
            Some(Drag::Selection(_)) => {}
            _ if button == 0 && pressed == hit => self.act(hit),
            _ => {}
        }
        self.invalidate();
    }

    pub fn wheel(&mut self, p: Pt, delta: i32, mods: Mods) {
        self.navigation.modifiers = mods;
        self.navigation.pressed = None;
        self.wheel += delta;
        let steps = self.wheel / 120;
        self.wheel %= 120;
        if steps == 0 {
            return;
        }
        if let Some(tasks) = self.confirm.as_mut().and_then(|c| c.tasks.as_mut()) {
            tasks.scroll(-(steps as isize));
            self.hover = Action::None;
        } else if let Some(menu) = self.menu.as_mut() {
            let hovered = self.scene.hit(p);
            let slot = menu
                .items
                .iter()
                .position(|e| e.action == hovered)
                .and_then(|i| i.checked_sub(menu.first));
            let max = menu.items.len().saturating_sub(self.scene.menu_capacity);
            menu.first = (menu.first as i32 - steps).clamp(0, max as i32) as usize;
            menu.index = None;
            // The pointer can be stationary while the theme below it changes.
            self.hover = if matches!(menu.list, List::Themes(_)) {
                slot.and_then(|i| menu.items.get(menu.first + i))
                    .map_or(hovered, |e| e.action)
            } else {
                Action::None
            };
        } else if self.modal() {
            return;
        } else if mods.ctrl {
            self.change_size(steps as i16);
        } else if self.sidebar_list().contains(p)
            || (self.layout.side == 0. && self.sidebar_list().w > 0.)
        {
            self.list_scroll =
                (self.list_scroll - steps as f32 * 76.).clamp(0., self.scene.max_scroll);
        } else if let Some(&area) = self.layout.panes.iter().find(|a| a.bounds.contains(p))
            && let Some(s) = self.sessions.get(&area.id)
        {
            let mode = s.mode();
            if mode.intersects(TermMode::MOUSE_MODE)
                && !mods.shift
                && self.hit(p) != Action::Scroll(area.id)
            {
                let (col, row, _) = area.point(p);
                let button = if steps > 0 { 64 } else { 65 };
                for _ in 0..steps.unsigned_abs() {
                    s.send(mouse_sequence(mode, button, col, row, false, mods));
                }
            } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
                && !mods.shift
            {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_UP};
                let arrow = if steps > 0 { VK_UP } else { VK_DOWN };
                let key = crate::input::key_sequence(arrow, Mods::default(), mode).unwrap();
                s.send(key.repeat(steps.unsigned_abs() as usize * 3));
            } else {
                s.scroll(Scroll::Delta(steps * 3));
                self.show_scrollbar(area.id);
            }
        }
        self.invalidate();
    }
}
