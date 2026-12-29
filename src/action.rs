use crate::about::ProjectLink;
use crate::icons::Icon;
use crate::input::Text;
use crate::layout::Pt;
use crate::platform::Pick;
use crate::shell::Shell;
use crate::theme::{Color, Contrast, Mode, Role, Theme};
use crate::workspace::{Axis, Id};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Search,
    Find,
    NewGroup,
    MoveNew(Id),
    RenameGroup(Id),
    RenameTab(Id),
    Color(Role),
}

impl Field {
    pub fn dialog(self) -> bool {
        !matches!(self, Self::Search | Self::Find)
    }
}

pub struct Editor {
    pub field: Field,
    pub text: Text,
    pub index: usize,
    pub matched: bool,
    pub find_pending: bool,
}

impl Editor {
    pub fn new(field: Field, value: String) -> Self {
        Self {
            field,
            text: Text::selected(value),
            index: 0,
            matched: true,
            find_pending: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    New(Id),
    Default,
    Replace,
    Split(Axis),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Appearance,
    Ansi,
    Terminal,
    About,
}

impl Page {
    pub const ALL: [Self; 4] = [Self::Appearance, Self::Ansi, Self::Terminal, Self::About];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Shells(Choice),
    Group(Id),
    Tab(Id),
    Move(Id),
    Terminal,
    Font,
    History,
    Background,
    Themes(bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    None,
    Block,
    Caption,
    Minimize,
    Maximize,
    Quit,
    JumpToTask(Id),
    TaskPage(bool),
    Sidebar,
    ResizeSide,
    ResizePane(Id, Axis),
    Scroll(Id),
    Settings,
    Page(Page),
    CopyVersion,
    Project(ProjectLink),
    Help,
    Dismiss,
    CloseMenu,
    Open(List),
    Edit(Field),
    Text,
    Submit,
    NextMatch(bool),
    SelectShell(Choice, usize),
    Theme(Theme),
    Browse(bool),
    Mode(Mode),
    Contrast(Contrast),
    Swatch(Color),
    ResetColors,
    ResetAnsi,
    Font(usize),
    FontSize(i16),
    History(usize),
    Background(usize),
    WallpaperOpacity(i8),
    ClearWallpaper,
    SoftwareRendering(bool),
    Pick(Pick),
    ResetFolder,
    OpenData,
    Activate(Id),
    ToggleGroup(Id),
    Ungroup(Id),
    Move(Id, Id),
    CloseTab(Id),
    New(Id),
    Duplicate(Id),
    Split(Axis),
    ClosePane,
    Focus(Id),
    Restart,
    Copy,
    Paste,
    SelectAll,
    ClearHistory,
    CopyDirectory,
    OpenDirectory,
    OpenLink,
    CopyLink,
    Accept,
    Cancel,
}

impl Action {
    pub fn hint(self) -> Option<&'static str> {
        use Action::*;
        match self {
            Sidebar => Some("切换侧栏    Ctrl+B"),
            New(_) => Some("新建终端    Ctrl+T"),
            Edit(Field::NewGroup) => Some("新建分组    Ctrl+Shift+G"),
            Open(List::Shells(Choice::New(_))) => Some("选择 Shell    Ctrl+Shift+T"),
            Open(List::Terminal) => Some("终端菜单"),
            Open(List::Themes(_)) => Some("切换主题"),
            ResetColors => Some("恢复强调色、终端背景和前景"),
            ResetAnsi => Some("恢复当前主题的 16 个 ANSI 颜色"),
            WallpaperOpacity(_) => Some("调整背景图片不透明度"),
            ClearWallpaper => Some("移除背景图片，保留原文件"),
            Open(List::Group(_)) => Some("分组选项"),
            CloseTab(_) => Some("关闭标签"),
            Settings => Some("设置    Ctrl+,"),
            CopyVersion => Some("复制版本、架构和绘制方式"),
            Project(link) => Some(link.url()),
            Help => Some("快捷键    F1"),
            Edit(Field::Find) => Some("查找终端输出    Ctrl+F"),
            Split(Axis::Right) => Some("向右分屏    Ctrl+Shift+D"),
            Split(Axis::Down) => Some("向下分屏    Ctrl+Shift+E"),
            OpenDirectory => Some("打开当前目录    右键复制路径"),
            CopyDirectory => Some("复制当前目录"),
            NextMatch(true) => Some("下一个    Enter"),
            NextMatch(false) => Some("上一个    Shift+Enter"),
            _ => Option::None,
        }
    }
}

pub struct Entry {
    pub label: String,
    pub icon: Icon,
    pub action: Action,
    pub suffix: &'static str,
    pub selected: bool,
    pub separator: bool,
    pub danger: bool,
}

impl Entry {
    pub fn new(icon: Icon, label: impl Into<String>, action: Action) -> Self {
        Self {
            icon,
            label: label.into(),
            action,
            suffix: "",
            selected: false,
            separator: false,
            danger: false,
        }
    }
    pub fn key(mut self, key: &'static str) -> Self {
        self.suffix = key;
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    pub fn separator(mut self) -> Self {
        self.separator = true;
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

pub struct Menu {
    pub list: List,
    pub items: Vec<Entry>,
    pub anchor: Pt,
    pub index: Option<usize>,
    pub first: usize,
}

pub struct Confirm {
    pub title: String,
    pub description: String,
    pub button: &'static str,
    pub action: Action,
    pub paste: Option<String>,
    pub tasks: Option<TaskList>,
}

pub struct TaskRow {
    pub tab: Id,
    pub pane: Id,
    pub group: String,
    pub title: String,
    pub split: Option<usize>,
    pub shell: Shell,
    pub directory: String,
}

#[derive(Default)]
pub struct TaskList {
    pub rows: Vec<TaskRow>,
    pub selected: usize,
    pub first: usize,
    pub button: Option<Action>,
}

impl TaskList {
    pub const PAGE: usize = 5;

    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.rows.len() - 1);
        self.button = None;
        self.first = self
            .first
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(Self::PAGE));
    }

    pub fn scroll(&mut self, delta: isize) {
        let first = self
            .first
            .saturating_add_signed(delta)
            .min(self.rows.len().saturating_sub(Self::PAGE));
        self.selected = first + (self.selected - self.first);
        self.first = first;
        self.button = None;
    }

    pub fn focused(&self) -> Action {
        self.button
            .unwrap_or(Action::JumpToTask(self.rows[self.selected].pane))
    }
}
