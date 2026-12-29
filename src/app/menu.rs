use super::*;
use crate::action::Entry;
use crate::icons::Icon;
use crate::workspace::{BACKGROUND_MIB, FONTS, HISTORY_LINES};

pub(super) fn background_label(mib: usize) -> String {
    if mib == 0 {
        "沿用每个终端的行数".into()
    } else {
        format!("{mib} MiB")
    }
}

impl Shell {
    pub fn icon(&self) -> Icon {
        match self {
            Self::Pwsh | Self::PowerShell51 => Icon::PowerShell,
            Self::Cmd => Icon::Terminal,
            Self::GitBash => Icon::Bash,
            Self::Wsl(_) => Icon::Linux,
        }
    }
}

impl App {
    pub(super) fn open_menu(&mut self, list: List) {
        let trigger = if matches!(list, List::Themes(_)) {
            List::Themes(self.palette.light)
        } else {
            list
        };
        let pos = self
            .scene
            .locate(Action::Open(trigger))
            .map(|r| pt(r.x, r.bottom() + 4.))
            .unwrap_or_else(|| {
                if self.mouse.x >= 0. {
                    self.mouse
                } else {
                    pt(20., 95.)
                }
            });
        self.menu_at(list, pos);
    }

    pub(super) fn menu_at(&mut self, list: List, anchor: Pt) {
        use {Action as A, Icon as I};
        let g = self.group();
        let mut items = match list {
            List::Shells(choice) => {
                if let Some(scan) = &self.pending_profiles
                    && let Ok(profiles) = scan.try_recv()
                {
                    self.profiles = profiles;
                    self.pending_profiles = None;
                }
                let mut items = self
                    .profiles
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let current = if matches!(choice, Choice::Replace | Choice::Split(_)) {
                            &self.ws.current().current().shell
                        } else {
                            &self.ws.settings.shell
                        };
                        Entry::new(s.icon(), s.label(), A::SelectShell(choice, i))
                            .selected(current == s)
                    })
                    .collect::<Vec<_>>();
                if let Choice::New(group) = choice {
                    items.push(
                        Entry::new(I::Folder, "在目录中打开…", A::Pick(Pick::TabFolder(group)))
                            .separator(),
                    );
                    items.push(Entry::new(
                        I::Settings,
                        "默认 Shell 与目录",
                        A::Page(Page::Terminal),
                    ));
                }
                items
            }
            List::Group(id) => {
                let mut items = vec![
                    Entry::new(I::Add, "新建终端", A::New(id)),
                    Entry::new(
                        I::Terminal,
                        "选择 Shell",
                        A::Open(List::Shells(Choice::New(id))),
                    )
                    .key("›"),
                    Entry::new(I::Search, "搜索会话", A::Edit(Field::Search)).key("Ctrl+P"),
                    Entry::new(I::Rename, "重命名分组", A::Edit(Field::RenameGroup(id)))
                        .separator(),
                ];
                if self.ws.groups.len() > 1 {
                    items.push(Entry::new(I::Trash, "取消分组，保留标签", A::Ungroup(id)));
                }
                items
            }
            List::Tab(id) => vec![
                Entry::new(I::Rename, "重命名", A::Edit(Field::RenameTab(id))).key("F2"),
                Entry::new(I::Copy, "在同一目录新建", A::Duplicate(id)).key("Ctrl+Shift+N"),
                Entry::new(I::Move, "移动到分组", A::Open(List::Move(id))).key("›"),
                Entry::new(I::Close, "关闭标签", A::CloseTab(id))
                    .danger()
                    .separator(),
            ],
            List::Move(id) => {
                let mut items = self
                    .ws
                    .groups
                    .iter()
                    .map(|group| {
                        Entry::new(I::Folder, &group.name, A::Move(id, group.id))
                            .selected(group.id == self.ws.group_of(id))
                    })
                    .collect::<Vec<_>>();
                items.push(
                    Entry::new(I::FolderPlus, "新建分组…", A::Edit(Field::MoveNew(id))).separator(),
                );
                items
            }
            List::Terminal => vec![
                Entry::new(I::Copy, "复制", A::Copy).key("Ctrl+Shift+C"),
                Entry::new(I::Paste, "粘贴", A::Paste).key("Ctrl+V"),
                Entry::new(I::Check, "全选", A::SelectAll).key("Ctrl+Shift+A"),
                Entry::new(I::Clear, "清除滚动历史", A::ClearHistory),
                Entry::new(I::Copy, "复制当前目录", A::CopyDirectory).separator(),
                Entry::new(I::Folder, "在目录中打开…", A::Pick(Pick::TabFolder(g))),
                Entry::new(
                    I::Terminal,
                    "新建终端",
                    A::Open(List::Shells(Choice::New(g))),
                )
                .key("›")
                .separator(),
                Entry::new(
                    I::SplitRight,
                    "向右分屏",
                    A::Open(List::Shells(Choice::Split(Axis::Right))),
                )
                .key("›"),
                Entry::new(
                    I::SplitDown,
                    "向下分屏",
                    A::Open(List::Shells(Choice::Split(Axis::Down))),
                )
                .key("›"),
                Entry::new(
                    I::Terminal,
                    "切换当前 Shell",
                    A::Open(List::Shells(Choice::Replace)),
                )
                .key("›"),
                Entry::new(I::Refresh, "重新启动 Shell", A::Restart),
                Entry::new(I::Close, "关闭当前分屏", A::ClosePane)
                    .key("Ctrl+Shift+W")
                    .danger(),
                Entry::new(I::Settings, "设置", A::Settings)
                    .key("Ctrl+,")
                    .separator(),
            ],
            List::Font => FONTS
                .iter()
                .enumerate()
                .filter(|(i, _)| self.canvas.font_available(*i))
                .map(|(i, f)| {
                    Entry::new(I::Terminal, *f, A::Font(i)).selected(i == self.canvas.font_index())
                })
                .collect(),
            List::History => HISTORY_LINES
                .iter()
                .map(|&n| {
                    Entry::new(I::Terminal, format!("{n} 行"), A::History(n))
                        .selected(n == self.ws.settings.history_lines)
                })
                .collect(),
            List::Background => BACKGROUND_MIB
                .iter()
                .map(|&n| {
                    Entry::new(I::Terminal, background_label(n), A::Background(n))
                        .selected(n == self.ws.settings.background_mib)
                })
                .collect(),
            List::Themes(light) => {
                let selected = self.ws.settings.appearance.for_light(light);
                selected
                    .choices()
                    .map(|t| {
                        Entry::new(I::Palette, t.palette().name, A::Theme(t))
                            .selected(t == selected)
                    })
                    .collect()
            }
        };
        if list == List::Terminal
            && let Some(location) = &self.navigation.menu
        {
            use crate::links::Target;
            let (open, copy, icon) = match location.link.target {
                Target::Web(_) => (Some("打开链接"), "复制链接", I::External),
                Target::Socket(_) => (None, "复制 WebSocket 地址", I::Copy),
                Target::Path(_) => (Some("在资源管理器中定位"), "复制路径", I::Folder),
            };
            items[0].separator = true;
            items.insert(0, Entry::new(I::Copy, copy, A::CopyLink).key("Ctrl+右键"));
            if let Some(label) = open {
                items.insert(0, Entry::new(icon, label, A::OpenLink).key("Ctrl+单击"));
            }
        }
        let index = if matches!(list, List::Themes(_)) {
            items.iter().position(|e| e.selected)
        } else {
            None
        };
        let first = index
            .map_or(0, |i| i.saturating_sub(3))
            .min(items.len().saturating_sub(self.theme_menu_rows()));
        self.menu = Some(Menu {
            list,
            items,
            anchor,
            index,
            first,
        });
        self.tooltip = false;
        self.invalidate();
    }

    pub(super) fn theme_menu_rows(&self) -> usize {
        (((self.layout.height - 92.) / 36.).floor() as usize).clamp(1, 10)
    }
}
