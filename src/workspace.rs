//! Only serializable user intent belongs here. A stored pane is not a process.
use std::collections::HashSet;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::shell::Shell;
use crate::theme::Appearance;

pub type Id = u32;
pub const MAX_DEPTH: u8 = 16;
pub const MAX_PANES: usize = 16;
pub const DEFAULT_HISTORY: usize = 5000;
pub const HISTORY_LINES: &[usize] = &[500, 1000, 2500, DEFAULT_HISTORY, 10000, 20000];
pub const BACKGROUND_MIB: &[usize] = &[0, 32, 64, 128, 256, 512];
pub const MIN_FONT: u16 = 10;
pub const MAX_FONT: u16 = 32;
// Font indices are persisted in the workspace. Only append new families.
pub const FONTS: [&str; 3] = ["Cascadia Mono", "Consolas", "Cascadia Code"];
pub const MIN_SIDEBAR_WIDTH: f32 = 180.;
pub const MAX_SIDEBAR_WIDTH: f32 = 420.;
pub const MIN_OPACITY: u8 = 5;
pub const MAX_OPACITY: u8 = 30;

/// Step in visual order without collecting all items. With no current item,
/// start at the nearest end. Otherwise wrap when stepping past the last item.
pub(crate) fn cycle<T: Copy + Eq>(
    mut items: impl DoubleEndedIterator<Item = T>,
    current: Option<T>,
    backwards: bool,
) -> Option<T> {
    let mut next = || {
        if backwards {
            items.next_back()
        } else {
            items.next()
        }
    };
    let first = next()?;
    let Some(current) = current else {
        return Some(first);
    };
    let mut item = first;
    while item != current {
        let Some(other) = next() else {
            return Some(first);
        };
        item = other;
    }
    next().or(Some(first))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub settings: Settings,
    pub groups: Vec<Group>,
    pub active: Id,
    pub window: Option<Window>,
    #[serde(skip)]
    next: Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(flatten)]
    pub appearance: Appearance,
    pub shell: Shell,
    /// Empty means the user profile. Only used for new, independent sessions.
    pub directory: String,
    pub font_size: u16,
    pub font: usize,
    pub sidebar: bool,
    pub sidebar_width: f32,
    /// Local path only. Decoded pixels never enter workspace snapshots.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub background_image: String,
    pub background_opacity: u8,
    pub history_lines: usize,
    /// Combined scrollback cell budget for hidden panes. Zero preserves history.
    pub background_mib: usize,
    pub software_rendering: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            shell: Shell::default(),
            directory: String::new(),
            font_size: 15,
            font: 0,
            sidebar: true,
            sidebar_width: 216.,
            background_image: String::new(),
            background_opacity: 10,
            history_lines: DEFAULT_HISTORY,
            background_mib: 0,
            // Keep idle workspaces small even after extended redraws. Heavy
            // output can opt into the system's accelerated renderer.
            software_rendering: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: Id,
    pub name: String,
    pub collapsed: bool,
    pub tabs: Vec<Tab>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: Id,
    pub name: String,
    pub root: Node,
    pub focus: Id,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Leaf(Pane),
    Split {
        id: Id,
        axis: Axis,
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    Right,
    Down,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pane {
    pub id: Id,
    pub shell: Shell,
    pub cwd: String,
}

impl Pane {
    pub fn directory(&self) -> String {
        if !self.cwd.is_empty() {
            self.cwd.clone()
        } else if matches!(self.shell, Shell::Wsl(_)) {
            "~".into()
        } else {
            crate::shell::home()
        }
    }
}

impl Node {
    pub fn id(&self) -> Id {
        match self {
            Self::Leaf(p) => p.id,
            Self::Split { id, .. } => *id,
        }
    }

    pub fn first(&self) -> &Pane {
        match self {
            Self::Leaf(p) => p,
            Self::Split { first, .. } => first.first(),
        }
    }

    pub fn panes(&self) -> Vec<&Pane> {
        fn walk<'a>(node: &'a Node, out: &mut Vec<&'a Pane>) {
            match node {
                Node::Leaf(p) => out.push(p),
                Node::Split { first, second, .. } => {
                    walk(first, out);
                    walk(second, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(self, &mut out);
        out
    }

    pub fn find(&self, id: Id) -> Option<&Pane> {
        match self {
            Self::Leaf(p) => (p.id == id).then_some(p),
            Self::Split { first, second, .. } => first.find(id).or_else(|| second.find(id)),
        }
    }

    pub fn node_mut(&mut self, id: Id) -> Option<&mut Self> {
        if self.id() == id {
            return Some(self);
        }
        match self {
            Self::Leaf(_) => None,
            Self::Split { first, second, .. } => first.node_mut(id).or_else(|| second.node_mut(id)),
        }
    }

    /// Collapse the parent into the surviving sibling. Preserve all deeper splits.
    fn remove_pane(&mut self, id: Id) -> Option<Id> {
        let Self::Split { first, second, .. } = self else {
            return None;
        };
        if first.id() == id || second.id() == id {
            let survivor = if first.id() == id { second } else { first };
            *self = (**survivor).clone();
            return Some(self.first().id);
        }
        first.remove_pane(id).or_else(|| second.remove_pane(id))
    }

    fn validate(&self, ids: &mut HashSet<Id>, depth: u8) -> Result<()> {
        ensure!(
            depth <= MAX_DEPTH && ids.insert(self.id()),
            "Invalid split tree"
        );
        match self {
            Self::Leaf(p) => {
                ensure!(
                    p.cwd.len() <= 32768 && !p.cwd.contains('\0'),
                    "Invalid working directory"
                );
                p.shell.validate()?;
            }
            Self::Split {
                first,
                second,
                ratio,
                ..
            } => {
                ensure!((0.05..=0.95).contains(ratio), "Invalid split ratio");
                first.validate(ids, depth + 1)?;
                second.validate(ids, depth + 1)?;
            }
        }
        Ok(())
    }
}

impl Tab {
    pub fn current(&self) -> &Pane {
        self.root
            .find(self.focus)
            .unwrap_or_else(|| self.root.first())
    }

    pub fn title(&self, index: usize) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let p = self.current();
        let dir = p.cwd.trim_end_matches(['\\', '/']);
        if dir.is_empty() || dir == "~" || dir.eq_ignore_ascii_case(&crate::shell::home()) {
            format!("终端 {}", index + 1)
        } else {
            dir.rsplit(['\\', '/']).next().unwrap_or(dir).to_owned()
        }
    }

    pub fn matches(&self, filter: &str, index: usize) -> bool {
        self.title(index).to_lowercase().contains(filter)
            || self.root.panes().iter().any(|p| {
                p.cwd.to_lowercase().contains(filter)
                    || p.shell.label().to_lowercase().contains(filter)
            })
    }
}

impl Workspace {
    pub fn from_profiles(profiles: &[Shell]) -> Self {
        let mut ws = Self::new(profiles.first().cloned().unwrap_or_default());
        let active = ws.active;
        let group = ws.groups[0].id;
        for profile in profiles.iter().skip(1) {
            ws.add_tab(group, profile.clone(), String::new());
        }
        ws.active = active;
        ws
    }

    pub fn new(shell: Shell) -> Self {
        let mut state = Self {
            settings: Settings {
                shell: shell.clone(),
                ..Settings::default()
            },
            groups: Vec::new(),
            active: 0,
            window: None,
            next: 1,
        };
        let group = state.add_group("本地终端".into());
        state.add_tab(group, shell, String::new());
        state
    }

    pub fn validate(&mut self) -> Result<()> {
        let mut ids = HashSet::new();
        self.settings.shell.validate()?;
        self.settings.font = self.settings.font.min(FONTS.len() - 1);
        self.settings.font_size = self.settings.font_size.clamp(MIN_FONT, MAX_FONT);
        self.settings.sidebar_width = self
            .settings
            .sidebar_width
            .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH);
        self.settings.background_opacity = self
            .settings
            .background_opacity
            .clamp(MIN_OPACITY, MAX_OPACITY);
        if !HISTORY_LINES.contains(&self.settings.history_lines) {
            self.settings.history_lines = DEFAULT_HISTORY;
        }
        if !BACKGROUND_MIB.contains(&self.settings.background_mib) {
            self.settings.background_mib = 0;
        }
        ensure!(
            !self.settings.directory.contains('\0'),
            "Invalid default directory"
        );
        for g in &self.groups {
            ensure!(ids.insert(g.id), "Duplicate group");
            for t in &g.tabs {
                ensure!(ids.insert(t.id), "Duplicate tab");
                t.root.validate(&mut ids, 0)?;
                ensure!(t.root.find(t.focus).is_some(), "Invalid focus");
                ensure!(t.root.panes().len() <= MAX_PANES, "Too many panes");
            }
        }
        ensure!(
            self.tab(self.active).is_some() && !ids.contains(&0),
            "Invalid workspace"
        );
        let max = ids.into_iter().max().unwrap_or_default();
        ensure!(max < Id::MAX / 2, "Invalid ID");
        self.next = max + 1;
        Ok(())
    }

    fn alloc(&mut self) -> Id {
        let id = self.next;
        self.next += 1;
        id
    }

    pub fn tabs(&self) -> impl DoubleEndedIterator<Item = &Tab> {
        self.groups.iter().flat_map(|g| &g.tabs)
    }

    pub fn tabs_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.groups.iter_mut().flat_map(|g| &mut g.tabs)
    }

    pub fn tab(&self, id: Id) -> Option<&Tab> {
        self.tabs().find(|t| t.id == id)
    }

    pub fn tab_title(&self, id: Id) -> Option<String> {
        self.groups
            .iter()
            .flat_map(|g| g.tabs.iter().enumerate())
            .find(|(_, tab)| tab.id == id)
            .map(|(index, tab)| tab.title(index))
    }

    pub fn window_title(&self) -> String {
        format!(
            "{}  ·  MyShell",
            self.tab_title(self.active)
                .expect("workspace has an active tab")
        )
    }

    // Validated on load. Mutations keep at least one tab alive.
    pub fn current(&self) -> &Tab {
        self.tab(self.active).expect("workspace has an active tab")
    }

    pub fn current_mut(&mut self) -> &mut Tab {
        let active = self.active;
        self.tabs_mut()
            .find(|t| t.id == active)
            .expect("workspace has an active tab")
    }

    pub fn group_of(&self, tab: Id) -> Id {
        self.groups
            .iter()
            .find(|g| g.tabs.iter().any(|t| t.id == tab))
            .map_or(0, |g| g.id)
    }

    pub fn add_group(&mut self, name: String) -> Id {
        let id = self.alloc();
        self.groups.push(Group {
            id,
            name,
            collapsed: false,
            tabs: Vec::new(),
        });
        id
    }

    pub fn add_tab(&mut self, group: Id, shell: Shell, cwd: String) -> Id {
        let id = self.alloc();
        let focus = self.alloc();
        let g = self
            .groups
            .iter_mut()
            .find(|g| g.id == group)
            .expect("target group exists");
        g.collapsed = false;
        g.tabs.push(Tab {
            id,
            focus,
            name: String::new(),
            root: Node::Leaf(Pane {
                id: focus,
                shell,
                cwd,
            }),
        });
        self.active = id;
        id
    }

    pub fn activate(&mut self, tab: Id) {
        if let Some(g) = self
            .groups
            .iter_mut()
            .find(|g| g.tabs.iter().any(|t| t.id == tab))
        {
            g.collapsed = false;
            self.active = tab;
        }
    }

    pub fn adjacent_tab(&self, backwards: bool) -> Option<Id> {
        cycle(self.tabs().map(|t| t.id), Some(self.active), backwards)
    }

    pub fn move_tab(&mut self, tab: Id, target: Id, before: Option<Id>) {
        if before == Some(tab) || !self.groups.iter().any(|g| g.id == target) {
            return;
        }
        let Some(t) = self.take_tab(tab) else { return };
        let g = self.groups.iter_mut().find(|g| g.id == target).unwrap();
        let idx = g
            .tabs
            .iter()
            .position(|item| Some(item.id) == before)
            .unwrap_or(g.tabs.len());
        g.tabs.insert(idx, t);
        g.collapsed = false;
    }

    fn take_tab(&mut self, tab: Id) -> Option<Tab> {
        self.groups.iter_mut().find_map(|g| {
            let idx = g.tabs.iter().position(|t| t.id == tab)?;
            Some(g.tabs.remove(idx))
        })
    }

    /// Removing a group never terminates any shell.
    pub fn ungroup(&mut self, group: Id) {
        if self.groups.len() == 1 {
            return;
        }
        if let Some(index) = self.groups.iter().position(|g| g.id == group) {
            let source = self.groups.remove(index);
            self.groups[0].tabs.extend(source.tabs);
            self.groups[0].collapsed = false;
        }
    }

    pub fn split(&mut self, axis: Axis, shell: Option<Shell>) -> bool {
        if self.current().root.panes().len() >= MAX_PANES {
            return false;
        }
        let id = self.alloc();
        let mut pane = self.current().current().clone();
        let original = pane.id;
        pane.id = self.alloc();
        if let Some(shell) = shell {
            pane.cwd = pane
                .shell
                .directory_for(&shell, &pane.cwd, &self.settings.directory);
            pane.shell = shell;
        }
        let tab = self.current_mut();
        tab.focus = pane.id;
        let node = tab.root.node_mut(original).unwrap();
        *node = Node::Split {
            id,
            axis,
            ratio: 0.5,
            first: Box::new(node.clone()),
            second: Box::new(Node::Leaf(pane)),
        };
        true
    }

    pub fn close_pane(&mut self) {
        let tab = self.current_mut();
        if let Some(next) = tab.root.remove_pane(tab.focus) {
            tab.focus = next;
        } else {
            self.close_tab(self.active);
        }
    }

    pub fn close_tab(&mut self, tab: Id) {
        let group = self.group_of(tab);
        if group == 0 {
            return;
        }
        if self.active == tab
            && let Some(next) = self.adjacent_tab(false)
        {
            self.activate(next);
        }
        self.take_tab(tab);
        if self.active == tab {
            self.add_tab(
                group,
                self.settings.shell.clone(),
                self.settings.directory.clone(),
            );
        }
    }
}

#[cfg(test)]
#[path = "workspace_tests.rs"]
mod tests;
