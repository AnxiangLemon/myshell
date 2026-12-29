use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Instant;

use alacritty_terminal::term::TermMode;
use anyhow::Result;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::action::{Action, Choice, Confirm, Editor, Field, List, Menu, Page, TaskList, TaskRow};
use crate::canvas::{Canvas, Wallpaper};
use crate::layout::{Layout, Pt, pt};
use crate::platform::{self, Pick};
use crate::pty::wide;
use crate::shell::Shell;
use crate::storage::{Autosave, Store};
use crate::terminal::{Session, Status, TaskMonitor};
use crate::theme::{Mode, Palette, Theme, parse_hex};
use crate::workspace::{Axis, Id, MAX_FONT, MIN_FONT, Node, Workspace};

mod key;
mod menu;
mod navigation;
mod pointer;
#[cfg(test)]
mod tests;
mod view;
mod wallpaper;

use pointer::Drag;
use view::Scene;

const SAVE: usize = 1;
const TOAST: usize = 2;
const TOOLTIP: usize = 3;
const REPAINT: usize = 4;
const SYNC: usize = 5;
const FOLDER_TIMEOUT: usize = 6;
const RESIZE: usize = 7;
const HIDE_SCROLLBAR: usize = 8;
const TASKS: usize = 9;
const FIND: usize = 10;
const WALLPAPER: usize = 11;
const RESIZE_RELEASE_MS: u32 = 16;
const FRAME_MS: u32 = 15;

pub struct App {
    hwnd: isize,
    store: Autosave,
    ws: Workspace,
    profiles: Vec<Shell>,
    pub pending_profiles: Option<mpsc::Receiver<Vec<Shell>>>,
    sessions: HashMap<Id, Session>,
    tasks: TaskMonitor,
    workers: Vec<std::thread::JoinHandle<()>>,
    errors: HashMap<Id, String>,
    canvas: Canvas,
    wallpaper: Option<Wallpaper>,
    loading_wallpaper: Option<mpsc::Receiver<Result<(String, Wallpaper)>>>,
    pixels: (u32, u32, u32),
    sizing: bool,
    scroll_hint: Option<Id>,
    layout: Layout,
    scene: Scene,
    mouse: Pt,
    tracking_leave: bool,
    hover: Action,
    navigation: navigation::Navigation,
    pub web_target: Option<String>,
    drag: Option<Drag>,
    pressed: Action,
    menu: Option<Menu>,
    editor: Option<Editor>,
    confirm: Option<Confirm>,
    settings: bool,
    page: Page,
    about_focus: Option<Action>,
    held_ui_keys: u8,
    system_light: bool,
    palette: Palette,
    help: bool,
    tooltip: bool,
    toast: Option<String>,
    focused: bool,
    maximized: bool,
    list_scroll: f32,
    reveal: bool,
    wheel: i32,
    minimized: bool,
    pending_output: Vec<Id>,
    fast_repaint: bool,
    next_echo: Option<Instant>,
    high_surrogate: Option<u16>,
    pub picker: Option<Pick>,
    folder: Option<mpsc::Receiver<Option<PathBuf>>>,
    folder_jobs: Arc<()>,
}

impl App {
    pub fn new(
        hwnd: isize,
        store: Store,
        ws: Workspace,
        profiles: Vec<Shell>,
        pixels: (u32, u32, u32),
    ) -> Result<Self> {
        let canvas = Canvas::new(hwnd, pixels, ws.settings.software_rendering)?;
        let system_light = platform::system_light();
        let appearance = &ws.settings.appearance;
        let palette = appearance.palette(appearance.current(system_light));
        let mut app = Self {
            hwnd,
            store: Autosave::new(store),
            ws,
            profiles,
            pending_profiles: None,
            sessions: HashMap::new(),
            tasks: TaskMonitor::default(),
            workers: Vec::new(),
            errors: HashMap::new(),
            canvas,
            wallpaper: None,
            loading_wallpaper: None,
            pixels,
            sizing: false,
            scroll_hint: None,
            layout: Layout::default(),
            scene: Scene::default(),
            mouse: pt(-100., -100.),
            tracking_leave: false,
            hover: Action::None,
            navigation: Default::default(),
            web_target: None,
            drag: None,
            pressed: Action::None,
            menu: None,
            editor: None,
            confirm: None,
            settings: false,
            page: Page::Appearance,
            about_focus: None,
            held_ui_keys: 0,
            system_light,
            palette,
            help: false,
            tooltip: false,
            toast: None,
            focused: false,
            maximized: false,
            list_scroll: 0.,
            reveal: true,
            wheel: 0,
            minimized: false,
            pending_output: Vec::new(),
            fast_repaint: false,
            next_echo: None,
            high_surrogate: None,
            picker: None,
            folder: None,
            folder_jobs: Arc::new(()),
        };
        app.relayout();
        if !app.ws.settings.background_image.is_empty() {
            app.load_wallpaper(PathBuf::from(&app.ws.settings.background_image));
        }
        app.schedule_save();
        Ok(app)
    }

    fn active(&self) -> Id {
        self.ws.current().focus
    }

    fn session(&self) -> Option<&Session> {
        self.sessions.get(&self.active())
    }

    fn group(&self) -> Id {
        self.ws.group_of(self.ws.active)
    }

    fn dir(&self) -> String {
        self.session()
            .and_then(|s| s.temporary_directory.clone())
            .unwrap_or_else(|| self.ws.current().current().directory())
    }

    fn title(&self) {
        let title = self.ws.window_title();
        unsafe {
            SetWindowTextW(self.hwnd as _, wide(title).as_ptr());
        }
    }

    fn timer(&self, id: usize, millis: u32) {
        unsafe {
            SetTimer(self.hwnd as _, id, millis, None);
        }
    }

    fn schedule_save(&mut self) {
        if self.store.request() {
            self.timer(SAVE, 280);
        }
    }

    fn show_scrollbar(&mut self, id: Id) {
        self.scroll_hint = Some(id);
        self.timer(HIDE_SCROLLBAR, 1100);
    }

    pub fn invalidate(&self) {
        if !self.minimized {
            unsafe {
                InvalidateRect(self.hwnd as _, std::ptr::null(), 0);
            }
        }
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some(text.into());
        self.timer(TOAST, 3600);
        self.invalidate();
    }

    pub fn on_timer(&mut self, id: usize) {
        unsafe {
            KillTimer(self.hwnd as _, id);
        }
        match id {
            SAVE => {
                match self.store.poll(&self.ws) {
                    Ok(true) => self.toast("工作区暂未保存，正在自动重试"),
                    Ok(false) => {}
                    Err(e) => self.toast(format!("保存失败 · {e}")),
                }
                if let Some(delay) = self.store.poll_after_ms() {
                    self.timer(SAVE, delay);
                }
                return;
            }
            TOAST => self.toast = None,
            WALLPAPER => self.poll_wallpaper(),
            FIND => {
                if self
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.field == Field::Find && e.find_pending)
                {
                    self.find(false, false);
                } else {
                    return;
                }
            }
            RESIZE => self.sync_sessions(),
            HIDE_SCROLLBAR => self.scroll_hint = None,
            TASKS => {
                if !self.minimized && self.tasks.refresh(self.sessions.values()) {
                    self.timer(TASKS, 1000);
                }
                return;
            }
            TOOLTIP => {
                self.tooltip =
                    self.menu.is_none() && self.drag.is_none() && self.pressed == Action::None
            }
            REPAINT => {
                let mut ids = std::mem::take(&mut self.pending_output);
                let mut repaint = false;
                for id in ids.drain(..) {
                    repaint |= self.consume_output(id);
                }
                self.pending_output = ids;
                self.fast_repaint = false;
                if !repaint {
                    return;
                }
            }
            FOLDER_TIMEOUT if self.folder.take().is_some() => {
                self.toast("打开目录超时，请重试或右键复制路径");
            }
            SYNC => {}
            _ => return,
        }
        self.invalidate();
    }

    /// A stale completion after a timeout must not consume a newer request.
    pub fn take_folder(&mut self) -> Option<Option<PathBuf>> {
        let target = match self.folder.as_ref()?.try_recv() {
            Ok(dir) => dir,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        unsafe {
            KillTimer(self.hwnd as _, FOLDER_TIMEOUT);
        }
        self.folder = None;
        Some(target)
    }

    pub fn save(&mut self) -> Result<()> {
        // A prompt might have been delivered just before WM_CLOSE.
        let ids: Vec<_> = self.sessions.keys().copied().collect();
        for id in ids {
            self.consume_output(id);
        }
        let result = self.store.save(&self.ws);
        if let Some(delay) = self.store.poll_after_ms() {
            self.timer(SAVE, delay);
        }
        result
    }

    /// Called after the HWND has been destroyed and the message loop has ended.
    /// Signal every PTY before waiting, including those still starting. Workers
    /// from recently closed tabs may also still be draining their output pipe.
    pub fn shutdown(mut self) {
        use std::os::windows::io::AsRawHandle;
        use std::time::{Duration, Instant};

        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        self.sessions.clear();
        drop(self.store);
        // Share one grace period across all panes. A stalled network drive
        // during launch must not prevent Windows from ending the app.
        let deadline = Instant::now() + Duration::from_secs(2);
        for worker in self.workers {
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as u32;
            if remaining == 0 {
                break;
            }
            // SAFETY: the join handle owns this thread handle for the full wait.
            unsafe {
                WaitForSingleObject(worker.as_raw_handle(), remaining);
            }
        }
    }

    pub fn remember_window(&mut self) {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if unsafe { GetWindowPlacement(self.hwnd as _, &mut placement) } == 0 {
            return;
        }
        let r = placement.rcNormalPosition;
        let width = r.right - r.left;
        let height = r.bottom - r.top;
        if width < 300 || height < 200 {
            return;
        }
        self.ws.window = Some(crate::workspace::Window {
            left: r.left,
            top: r.top,
            width,
            height,
            maximized: self.maximized,
        });
        self.schedule_save();
    }

    pub fn minimize(&mut self) {
        self.minimized = true;
        // Release spare storage without resizing the PTY or reflowing text.
        for session in self.sessions.values() {
            session.release_spare_rows();
        }
        let _ = self.canvas.resize(1, 1, self.pixels.2);
    }

    pub fn resize(&mut self, width: u32, height: u32, dpi: u32, maximized: bool) {
        if width == 0 || height == 0 {
            return;
        }
        if self.minimized {
            self.timer(TASKS, 80);
        }
        self.minimized = false;
        self.maximized = maximized;
        // The IME window is positioned in device pixels even when the caret
        // stays at the same logical coordinates on the new display.
        if dpi != self.pixels.2 {
            self.scene.caret = None;
        }
        self.pixels = (width, height, dpi);
        if self.canvas.resize(width, height, dpi).is_err()
            && let Ok(canvas) =
                Canvas::new(self.hwnd, self.pixels, self.ws.settings.software_rendering)
        {
            self.restore_canvas(canvas);
        }
        self.relayout();
        self.invalidate();
    }

    pub fn set_sizing(&mut self, sizing: bool) {
        self.sizing = sizing;
        if !sizing {
            // Let any remaining output from the old viewport reach the
            // reader before changing the grid, without blocking Win32.
            self.timer(RESIZE, RESIZE_RELEASE_MS);
        }
    }

    pub fn scale(&self) -> f32 {
        self.layout.scale
    }

    pub fn dark(&self) -> bool {
        !self.palette.light
    }

    fn current_theme(&self) -> Theme {
        self.ws.settings.appearance.current(self.system_light)
    }

    /// Preview only within the renderer. Hovering must never change saved
    /// preferences, notify applications or send an OSC response in a new color.
    fn display_palette(&self) -> Palette {
        if let Some(menu) = &self.menu
            && matches!(menu.list, List::Themes(_))
        {
            let action = menu
                .index
                .and_then(|i| menu.items.get(i))
                .map_or(self.hover, |v| v.action);
            if let Action::Theme(theme) = action
                && menu.items.iter().any(|e| e.action == action)
            {
                return self.ws.settings.appearance.palette(theme);
            }
        }
        if let Some(e) = &self.editor
            && let Field::Color(role) = e.field
            && let Some(value) = parse_hex(&e.text.value)
        {
            let theme = self.current_theme();
            let mut preview = self.ws.settings.appearance.clone();
            preview.customize(theme, role, Some(value));
            return preview.palette(theme);
        }
        self.palette
    }

    pub fn system_changed(&mut self, light: bool) {
        if self.system_light == light {
            return;
        }
        self.system_light = light;
        if self.ws.settings.appearance.mode() == Mode::System {
            if self
                .editor
                .as_ref()
                .is_some_and(|e| matches!(e.field, Field::Color(_)))
            {
                self.editor = None;
            }
            self.menu = None;
            self.apply_appearance(false);
        }
    }

    fn apply_appearance(&mut self, save: bool) {
        let dark = self.dark();
        self.palette = self.ws.settings.appearance.palette(self.current_theme());
        for session in self.sessions.values() {
            session.set_palette(self.palette);
        }
        if self.dark() != dark {
            crate::window::set_dark_mode(self.hwnd, self.dark());
        }
        if save {
            self.schedule_save();
        }
        self.invalidate();
    }

    fn relayout(&mut self) {
        let (w, h, dpi) = self.pixels;
        let scale = dpi as f32 / 96.;
        self.canvas
            .set_font(self.ws.settings.font, self.ws.settings.font_size);
        let old_side = self.layout.side;
        self.layout = Layout::new(
            &self.ws,
            w as f32 / scale,
            h as f32 / scale,
            scale,
            self.canvas.font_width,
        );
        // A shared background can move under a pane whose own bounds stay fixed.
        if self.wallpaper.is_some() && old_side != self.layout.side {
            self.clear_pane_images();
        }
        // ConPTY can still be sending an old viewport repaint when a drag
        // shrinks the grid again. Update the layout immediately, but reflow
        // the live sessions only on a brief pause or on release.
        if self.sizing || matches!(self.drag, Some(Drag::Side | Drag::Divider(_))) {
            self.timer(RESIZE, 60);
        } else {
            self.sync_sessions();
        }
    }

    fn sync_sessions(&mut self) {
        let palette = self.palette;
        // This loop is deliberately restricted to visible leaves. Restoring or
        // listing 100 other tabs must not start 100 shell processes.
        for area in &self.layout.panes {
            if let Some(session) = self.sessions.get_mut(&area.id) {
                // A hidden pane may have a smaller scrollback allowance.
                // Restore it before narrowing, when one line can become many.
                if self.ws.settings.background_mib != 0 && session.size != area.size {
                    session.set_history_limit(self.ws.settings.history_lines);
                }
                session.resize(area.size);
                session.unread = false;
            } else if !self.errors.contains_key(&area.id)
                && let Some(pane) = self.ws.current().root.find(area.id)
            {
                match Session::start(self.hwnd, pane, area.size, palette) {
                    Ok((s, worker)) => {
                        if self.ws.settings.history_lines != crate::workspace::DEFAULT_HISTORY {
                            s.set_history_limit(self.ws.settings.history_lines);
                        }
                        self.workers.retain(|w| !w.is_finished());
                        self.workers.push(worker);
                        self.sessions.insert(area.id, s);
                    }
                    Err(err) => {
                        self.errors.insert(area.id, err.to_string());
                    }
                }
            }
        }
        // A pane can become visible while its only wakeup is still batched.
        if !self.fast_repaint
            && self
                .pending_output
                .iter()
                .any(|&id| self.layout.pane(id).is_some())
        {
            self.schedule_output(true);
        }
    }

    fn apply_history_limits(&self) {
        let settings = &self.ws.settings;
        let hidden = self
            .sessions
            .keys()
            .filter(|id| self.layout.pane(**id).is_none())
            .count();
        let share = (settings.background_mib * 1024 * 1024).checked_div(hidden);
        for (&id, session) in &self.sessions {
            let budget = share.filter(|&n| n > 0 && self.layout.pane(id).is_none());
            session.set_history_limit(session.history_budget(settings.history_lines, budget));
        }
    }

    fn refresh_workspace(&mut self) {
        let existing: HashSet<_> = self
            .ws
            .tabs()
            .flat_map(|t| t.root.panes())
            .map(|p| p.id)
            .collect();
        self.sessions.retain(|id, _| existing.contains(id));
        self.errors.retain(|id, _| existing.contains(id));
        // The old layout still identifies the panes we just left.
        for pane in &self.layout.panes {
            if self.ws.current().root.find(pane.id).is_none()
                && let Some(session) = self.sessions.get(&pane.id)
            {
                session.release_spare_rows();
            }
        }
        self.reveal = true;
        self.relayout();
        if self.ws.settings.background_mib != 0 {
            self.apply_history_limits();
        }
        self.title();
        self.schedule_save();
        self.invalidate();
    }

    pub fn output(&mut self, id: Id) {
        if !self.sessions.contains_key(&id) {
            return;
        }
        let visible = self.layout.pane(id).is_some();
        // Echo the first keystroke after an idle period without waiting for
        // a Windows timer tick. A running foreground batch retains its deadline.
        if visible
            && !self.minimized
            && !self.fast_repaint
            && self.next_echo.is_none_or(|due| Instant::now() >= due)
        {
            if self.consume_output(id) {
                self.invalidate();
            }
            return;
        }
        // Signal::pending stays set until we consume the batch. Keep parsing
        // hidden panes at full speed but wake the UI less often for their logs.
        self.schedule_output(visible);
        // Explicit cwd/close checks can consume a signal ahead of its timer.
        if !self.pending_output.contains(&id) {
            self.pending_output.push(id);
        }
    }

    fn schedule_output(&mut self, visible: bool) {
        // Promote a slow batch once. Restarting a fast timer on every arrival
        // could postpone the foreground indefinitely under continuous load.
        if visible && !self.minimized && !self.fast_repaint {
            self.fast_repaint = true;
            self.timer(REPAINT, FRAME_MS);
        } else if self.pending_output.is_empty() {
            self.timer(REPAINT, 200);
        }
    }

    fn consume_output(&mut self, id: Id) -> bool {
        let Some(session) = self.sessions.get_mut(&id) else {
            return false;
        };
        let changes = session.take_changes();
        let visible = self.layout.pane(id).is_some();
        // ConPTY can deliver the newline and the new prompt separately.
        // After an idle frame, allow one more immediate read. Only actual
        // visible output counts, never the local notification for Enter.
        if visible && !self.minimized && changes.output {
            let now = Instant::now();
            let frame = std::time::Duration::from_millis(FRAME_MS.into());
            let idle = !self.fast_repaint && self.next_echo.is_none_or(|due| now >= due + frame);
            self.next_echo = Some(if idle { now } else { now + frame });
        }
        let mut repaint = visible || changes.status.is_some() || changes.bell;
        if !visible && changes.output && !session.unread {
            session.unread = true;
            repaint = true;
        }
        if changes.task_changed {
            // Hidden tabs can already be unread and return to the same directory.
            repaint = true;
            if !self.minimized {
                self.timer(TASKS, 80);
            }
        }
        if let Some(cwd) = changes.cwd {
            let mut changed = false;
            for t in self.ws.tabs_mut() {
                if let Some(Node::Leaf(p)) = t.root.node_mut(id) {
                    if p.cwd != cwd {
                        p.cwd = cwd;
                        changed = true;
                    }
                    break;
                }
            }
            if changed {
                self.schedule_save();
                if self.active() == id {
                    self.title();
                }
                repaint = true;
            }
        }
        if let Some(msg) = changes.warning {
            self.toast(msg);
        }
        if changes.input_full {
            self.toast("终端输入积压，本次输入未发送，请稍后重试");
        }
        repaint
    }

    pub fn print_client(&self, dc: usize) -> windows::core::Result<()> {
        let (w, h, dpi) = self.pixels;
        let mut canvas = Canvas::for_print(dc, w, h, dpi)?;
        canvas.set_font(self.ws.settings.font, self.ws.settings.font_size);
        canvas.set_wallpaper(self.wallpaper.as_ref())?;
        let p = self.display_palette();
        canvas.begin(p.bg);
        view::render(self, &canvas, p);
        canvas.end()
    }

    pub fn paint(&mut self) {
        if self.minimized {
            return;
        }
        let p = self.display_palette();
        if self.navigation.modifiers.ctrl || self.navigation.hover.is_some() {
            self.refresh_link();
        }
        self.canvas.begin(p.bg);
        let scene = view::render(self, &self.canvas, p);
        if self.canvas.end().is_err() {
            if let Ok(canvas) =
                Canvas::new(self.hwnd, self.pixels, self.ws.settings.software_rendering)
            {
                self.restore_canvas(canvas);
                self.relayout();
                self.invalidate();
            }
            return;
        }
        if scene.syncing {
            self.timer(SYNC, 160);
        }
        // A resize or a clear can move or remove the track under the pointer.
        if matches!(self.hover, Action::Scroll(_)) && scene.hit(self.mouse) != self.hover {
            self.hover = Action::None;
        }
        // Show a hint when output first overflows or a pane changes size.
        // Continuous logging must not restart the hide timer every frame.
        if let Some((&id, _)) = scene.bars.iter().find(|(id, bar)| {
            self.scene
                .bars
                .get(id)
                .is_none_or(|old| old.track != bar.track)
        }) {
            self.show_scrollbar(id);
            self.invalidate();
        }
        if self.focused
            && scene.caret != self.scene.caret
            && let Some((at, h)) = scene.caret
        {
            platform::position_ime(self.hwnd, at, self.scale(), h);
        }
        self.list_scroll = scene.list_scroll;
        self.reveal = false;
        self.scene = scene;
    }

    pub fn focus(&mut self, focused: bool) {
        self.focused = focused;
        if focused {
            self.scene.caret = None;
        } else {
            self.tooltip = false;
            self.menu = None;
            self.high_surrogate = None;
            self.navigation = Default::default();
        }
        self.report_focus(self.active(), focused);
        self.invalidate();
    }

    fn report_focus(&self, id: Id, focused: bool) {
        if let Some(s) = self.sessions.get(&id)
            && s.mode().contains(TermMode::FOCUS_IN_OUT)
        {
            s.send(if focused { "\x1b[I" } else { "\x1b[O" });
        }
    }

    fn clear_layers(&mut self) {
        self.navigation.menu = None;
        self.confirm = None;
        self.menu = None;
        self.editor = None;
        self.settings = false;
        self.about_focus = None;
        self.help = false;
        self.tooltip = false;
    }

    fn dismiss(&mut self) {
        self.navigation.menu = None;
        if self.confirm.take().is_some()
            || self.menu.take().is_some()
            || self.editor.take().is_some()
        {
            self.list_scroll = 0.;
            self.reveal = true;
        } else if self.help {
            self.help = false;
        } else {
            self.settings = false;
            self.about_focus = None;
        }
        self.invalidate();
    }

    fn modal(&self) -> bool {
        self.confirm.is_some()
            || self.settings
            || self.help
            || self.editor.as_ref().is_some_and(|e| e.field.dialog())
    }

    fn rendering_label(&self) -> &'static str {
        if Canvas::software_forced() {
            "软件绘制（环境变量）"
        } else if self.ws.settings.software_rendering {
            "软件绘制"
        } else {
            "自动绘制"
        }
    }

    fn new_tab(&mut self, group: Id, shell: Shell, cwd: String) {
        if !self.ws.groups.iter().any(|g| g.id == group) {
            return;
        }
        self.clear_layers();
        self.ws.add_tab(group, shell, cwd);
    }

    pub fn picked(&mut self, kind: Pick, path: PathBuf) {
        match kind {
            Pick::Wallpaper => {
                self.load_wallpaper(path);
                return;
            }
            Pick::DefaultFolder => self.ws.settings.directory = path.to_string_lossy().into_owned(),
            Pick::TabFolder(group) => self.new_tab(
                group,
                self.ws.settings.shell.clone(),
                path.to_string_lossy().into_owned(),
            ),
        }
        self.refresh_workspace();
    }

    /// Searching from a collapsed workspace slides the list over the terminal.
    /// The pane width and saved visibility stay unchanged while filtering.
    fn sidebar_list(&self) -> crate::layout::Rect {
        let mut list = self.layout.list();
        if list.w == 0.
            && self
                .editor
                .as_ref()
                .is_some_and(|e| e.field == Field::Search)
        {
            list.w = Layout::sidebar_width(&self.ws, self.layout.width);
        }
        list
    }

    fn edit(&mut self, field: Field) {
        if let Field::Color(role) = field {
            self.editor = Some(Editor::new(
                field,
                format!("#{:06X}", self.palette.value(role)),
            ));
            return;
        }
        self.clear_layers();
        let text = match field {
            Field::Search => {
                self.list_scroll = 0.;
                String::new()
            }
            Field::RenameTab(id) => self.ws.tab_title(id).unwrap_or_default(),
            Field::RenameGroup(id) => self
                .ws
                .groups
                .iter()
                .find(|g| g.id == id)
                .map_or_else(String::new, |g| g.name.clone()),
            _ => String::new(),
        };
        self.editor = Some(Editor::new(field, text));
    }

    fn submit(&mut self) {
        let Some(edit) = self.editor.take() else {
            return;
        };
        let value = edit.text.value.trim().to_owned();
        match edit.field {
            Field::Color(role) => {
                let Some(color) = parse_hex(&value) else {
                    self.editor = Some(edit);
                    return;
                };
                let theme = self.current_theme();
                self.ws
                    .settings
                    .appearance
                    .customize(theme, role, Some(color));
                self.apply_appearance(true);
            }
            Field::Search => {
                if let Some(id) = self.filtered(&value).get(edit.index) {
                    self.ws.activate(*id);
                } else {
                    self.editor = Some(edit);
                }
            }
            Field::Find => {
                self.editor = Some(edit);
                self.find(true, true);
            }
            Field::RenameTab(id) => {
                if let Some(t) = self.ws.tabs_mut().find(|t| t.id == id) {
                    t.name = value;
                }
            }
            Field::NewGroup | Field::MoveNew(_) | Field::RenameGroup(_) if value.is_empty() => {
                self.editor = Some(edit);
                self.toast("请输入分组名称");
            }
            Field::NewGroup => {
                let group = self.ws.add_group(value);
                self.new_tab(
                    group,
                    self.ws.settings.shell.clone(),
                    self.ws.settings.directory.clone(),
                );
            }
            Field::MoveNew(id) => {
                let group = self.ws.add_group(value);
                self.ws.move_tab(id, group, None);
            }
            Field::RenameGroup(id) => {
                if let Some(g) = self.ws.groups.iter_mut().find(|g| g.id == id) {
                    g.name = value;
                }
            }
        }
    }

    fn filtered(&self, value: &str) -> Vec<Id> {
        let needle = value.trim().to_lowercase();
        self.ws
            .groups
            .iter()
            .flat_map(|g| {
                let all = g.name.to_lowercase().contains(&needle);
                let needle = &needle;
                g.tabs
                    .iter()
                    .enumerate()
                    .filter(move |(index, t)| all || t.matches(needle, *index))
                    .map(|(_, t)| t.id)
            })
            .collect()
    }

    fn find(&mut self, forward: bool, repeat: bool) {
        let id = self.active();
        if let Some(edit) = &mut self.editor
            && edit.field == Field::Find
            && let Some(s) = self.sessions.get(&id)
        {
            unsafe {
                KillTimer(self.hwnd as _, FIND);
            }
            let new_query = std::mem::take(&mut edit.find_pending);
            edit.matched = s.find(&edit.text.value, forward, repeat && !new_query);
            if edit.matched {
                self.show_scrollbar(id);
            }
        }
    }

    fn change_size(&mut self, delta: i16) {
        let old = self.ws.settings.font_size;
        self.ws.settings.font_size = if delta == 0 {
            15
        } else {
            old.saturating_add_signed(delta).clamp(MIN_FONT, MAX_FONT)
        };
        if !self.settings {
            self.toast(format!("字号  {}", self.ws.settings.font_size));
        }
        self.relayout();
        self.schedule_save();
        self.invalidate();
    }

    fn restart(&mut self, shell: Option<Shell>) {
        let id = self.active();
        self.sessions.remove(&id);
        self.errors.remove(&id);
        let directory = self.ws.settings.directory.clone();
        if let Some(shell) = shell
            && let Some(Node::Leaf(p)) = self.ws.current_mut().root.node_mut(id)
        {
            p.cwd = p.shell.directory_for(&shell, &p.cwd, &directory);
            p.shell = shell;
        }
    }

    pub fn confirm_quit(&mut self) -> bool {
        // Include background tabs, without starting any restored, unopened panes.
        let busy = Session::busy_panes(self.sessions.values());
        if busy.is_empty() {
            return false;
        }
        // The confirmation is a snapshot. Include prompts still waiting
        // for a background paint so the directory identifies the right job.
        for &id in &busy {
            self.consume_output(id);
        }
        // Keep the sidebar's order and the split tree's leaf order. Do not
        // re-scan processes or move targets under the pointer during paint.
        let mut tasks = TaskList::default();
        for group in &self.ws.groups {
            for (index, tab) in group.tabs.iter().enumerate() {
                let panes = tab.root.panes();
                for (i, pane) in panes.iter().enumerate() {
                    if !busy.contains(&pane.id) {
                        continue;
                    }
                    tasks.rows.push(TaskRow {
                        tab: tab.id,
                        pane: pane.id,
                        group: group.name.clone(),
                        title: tab.title(index),
                        split: (panes.len() > 1).then_some(i + 1),
                        shell: pane.shell.clone(),
                        directory: self.sessions[&pane.id]
                            .temporary_directory
                            .clone()
                            .unwrap_or_else(|| pane.directory()),
                    });
                }
            }
        }
        if tasks.rows.is_empty() {
            return false;
        }
        self.menu = None;
        self.tooltip = false;
        self.confirm = Some(Confirm {
            title: format!("还有 {} 个终端在运行任务", tasks.rows.len()),
            description: "退出会关闭所有终端，可能会中断这些任务。".into(),
            button: "仍然退出",
            action: Action::Quit,
            paste: None,
            tasks: Some(tasks),
        });
        self.invalidate();
        true
    }

    fn confirm_close(&self, action: Action) -> Option<Confirm> {
        let live = |id: &Id| self.sessions.get(id).is_some_and(|s| !s.ended());
        let (title, verb) = match action {
            Action::CloseTab(id) if self.ws.tab(id)?.root.panes().iter().any(|p| live(&p.id)) => {
                (format!("关闭「{}」？", self.ws.tab_title(id)?), "关闭标签")
            }
            Action::ClosePane if live(&self.active()) => ("关闭当前分屏？".into(), "关闭"),
            Action::Restart if live(&self.active()) => ("重新启动当前 Shell？".into(), "重新启动"),
            Action::SelectShell(Choice::Replace, _) if live(&self.active()) => {
                ("切换当前 Shell？".into(), "切换")
            }
            _ => return None,
        };
        let description = if matches!(action, Action::CloseTab(_)) {
            "此标签中正在运行的进程将结束。"
        } else {
            "当前分屏中正在运行的进程将结束。"
        };
        Some(Confirm {
            title,
            description: description.into(),
            button: verb,
            action,
            paste: None,
            tasks: None,
        })
    }

    fn act(&mut self, action: Action) {
        if !matches!(action, Action::OpenLink | Action::CopyLink) {
            self.navigation.menu = None;
        }
        self.tooltip = false;
        self.menu = None;
        if let Some(ask) = self.confirm_close(action) {
            self.confirm = Some(ask);
        } else {
            self.perform(action);
        }
        self.invalidate();
    }

    fn perform(&mut self, action: Action) {
        let old = self.active();
        use Action as A;
        // A shell may have reported a new directory since the last paint.
        // Read just the pane we are about to reuse, even if its WM_OUTPUT
        // message is still queued behind the user's action.
        match action {
            A::Duplicate(tab) => {
                if let Some(tab) = self.ws.tab(tab) {
                    self.consume_output(tab.focus);
                }
            }
            A::OpenDirectory
            | A::CopyDirectory
            | A::Restart
            | A::Split(_)
            | A::SelectShell(Choice::Replace | Choice::Split(_), _) => {
                self.consume_output(old);
            }
            _ => {}
        }
        match action {
            A::None
            | A::Block
            | A::Caption
            | A::ResizeSide
            | A::ResizePane(..)
            | A::Scroll(_)
            | A::Text
            | A::CloseMenu => return,
            A::Quit | A::Maximize | A::Minimize => {
                let command = match action {
                    A::Quit => SC_CLOSE,
                    A::Minimize => SC_MINIMIZE,
                    _ if self.maximized => SC_RESTORE,
                    _ => SC_MAXIMIZE,
                };
                unsafe {
                    PostMessageW(self.hwnd as _, WM_SYSCOMMAND, command as usize, 0);
                }
                return;
            }
            A::Cancel | A::Dismiss => {
                self.dismiss();
                return;
            }
            A::TaskPage(next) => {
                if let Some(tasks) = self.confirm.as_mut().and_then(|c| c.tasks.as_mut()) {
                    let page = TaskList::PAGE as isize;
                    tasks.scroll(if next { page } else { -page });
                }
                return;
            }
            A::JumpToTask(id) => {
                let Some(target) = self
                    .confirm
                    .as_ref()
                    .and_then(|c| c.tasks.as_ref())
                    .and_then(|tasks| tasks.rows.iter().find(|row| row.pane == id))
                else {
                    return;
                };
                let tab = target.tab;
                self.clear_layers();
                if self.ws.tab(tab).is_none_or(|t| t.root.find(id).is_none()) {
                    self.toast("该终端已关闭");
                    return;
                }
                self.ws.activate(tab);
                self.ws.current_mut().focus = id;
                if let Some(session) = self.sessions.get(&id) {
                    session.scroll(alacritty_terminal::grid::Scroll::Bottom);
                }
            }
            A::Accept => {
                if let Some(confirm) = self.confirm.take() {
                    if let Some(data) = confirm.paste {
                        if let Some(s) = self.session() {
                            s.paste(&data);
                        }
                    } else if confirm.action == A::Quit {
                        // Finish closing outside the App borrow, without another prompt.
                        unsafe {
                            PostMessageW(self.hwnd as _, platform::WM_QUIT_CONFIRMED, 0, 0);
                        }
                    } else {
                        self.perform(confirm.action);
                    }
                }
                return;
            }
            A::Sidebar => {
                self.editor = None;
                self.ws.settings.sidebar = !self.ws.settings.sidebar;
            }
            A::Settings => {
                let show = !self.settings;
                self.clear_layers();
                self.settings = show;
                self.page = Page::Appearance;
                return;
            }
            A::Page(page) => {
                if !self.settings {
                    self.clear_layers();
                    self.settings = true;
                }
                self.page = page;
                self.about_focus = None;
                return;
            }
            A::Project(link) => {
                self.open_web(link.url().into());
                return;
            }
            A::CopyVersion => {
                let info = crate::about::version_info(self.rendering_label());
                self.copy_text(&info, "已复制版本信息");
                return;
            }
            A::Browse(light) => {
                self.open_menu(List::Themes(light));
                return;
            }
            A::Help => {
                self.help = !self.help;
                return;
            }
            A::Open(list) => {
                self.open_menu(list);
                return;
            }
            A::Edit(field) => {
                self.edit(field);
                return;
            }
            A::NextMatch(forward) => {
                self.find(forward, true);
                return;
            }
            A::Submit => self.submit(),
            A::SelectShell(choice, index) => {
                let Some(shell) = self.profiles.get(index).cloned() else {
                    return;
                };
                match choice {
                    Choice::Default => self.ws.settings.shell = shell,
                    Choice::Replace => self.restart(Some(shell)),
                    Choice::New(group) => {
                        self.new_tab(group, shell, self.ws.settings.directory.clone())
                    }
                    Choice::Split(axis) => self.split(axis, Some(shell)),
                }
            }
            A::Theme(theme) => {
                let a = &mut self.ws.settings.appearance;
                if a.mode() == Mode::System && theme.light() != self.system_light {
                    a.set_mode(if theme.light() {
                        Mode::Light
                    } else {
                        Mode::Dark
                    });
                }
                a.choose(theme);
                self.apply_appearance(true);
                return;
            }
            A::Mode(mode) => {
                self.ws.settings.appearance.set_mode(mode);
                self.apply_appearance(true);
                return;
            }
            A::Contrast(contrast) => {
                self.ws.settings.appearance.contrast = contrast;
                self.apply_appearance(true);
                return;
            }
            A::Swatch(color) => {
                if let Some(edit) = &mut self.editor
                    && matches!(edit.field, Field::Color(_))
                {
                    edit.text = crate::input::Text::selected(format!("#{color:06X}"));
                }
                return;
            }
            A::ResetColors => {
                let theme = self.current_theme();
                self.ws.settings.appearance.reset(theme);
                self.apply_appearance(true);
                return;
            }
            A::ResetAnsi => {
                let theme = self.current_theme();
                self.ws.settings.appearance.reset_ansi(theme);
                self.apply_appearance(true);
                return;
            }
            A::Font(font) => self.ws.settings.font = font,
            A::WallpaperOpacity(delta) => {
                self.change_wallpaper_opacity(delta);
                return;
            }
            A::ClearWallpaper => {
                self.clear_wallpaper();
                return;
            }
            A::SoftwareRendering(software) => {
                if software == self.ws.settings.software_rendering || Canvas::software_forced() {
                    return;
                }
                // Keep the current target and setting intact if creation fails.
                let Ok(mut canvas) = Canvas::new(self.hwnd, self.pixels, software) else {
                    self.toast("无法切换绘制方式，已保留原设置");
                    return;
                };
                canvas.set_font(self.ws.settings.font, self.ws.settings.font_size);
                if canvas.set_wallpaper(self.wallpaper.as_ref()).is_err() {
                    self.toast("无法加载背景图片，已保留原绘制方式");
                    return;
                }
                self.canvas = canvas;
                self.ws.settings.software_rendering = software;
                self.schedule_save();
                return;
            }
            A::History(_) | A::Background(_) => {
                match action {
                    A::History(n) => self.ws.settings.history_lines = n,
                    A::Background(n) => self.ws.settings.background_mib = n,
                    _ => unreachable!(),
                }
                self.apply_history_limits();
                self.schedule_save();
                self.invalidate();
                return;
            }
            A::FontSize(delta) => {
                self.change_size(delta);
                return;
            }
            A::ResetFolder => self.ws.settings.directory.clear(),
            A::Pick(pick) => {
                self.picker = Some(pick);
                unsafe {
                    PostMessageW(self.hwnd as _, platform::WM_PICK, 0, 0);
                }
                return;
            }
            A::OpenData => {
                self.reveal_folder(self.store.root.clone());
                return;
            }
            A::Activate(id) => {
                self.clear_layers();
                self.ws.activate(id);
            }
            A::ToggleGroup(id) => {
                if let Some(g) = self.ws.groups.iter_mut().find(|g| g.id == id) {
                    g.collapsed = !g.collapsed;
                }
                self.schedule_save();
                return;
            }
            A::Ungroup(id) => self.ws.ungroup(id),
            A::Move(id, group) => self.ws.move_tab(id, group, None),
            A::CloseTab(id) => {
                self.clear_layers();
                self.ws.close_tab(id);
            }
            A::New(group) => self.new_tab(
                group,
                self.ws.settings.shell.clone(),
                self.ws.settings.directory.clone(),
            ),
            A::Duplicate(id) => {
                if let Some(t) = self.ws.tab(id) {
                    let p = t.current().clone();
                    self.new_tab(self.ws.group_of(id), p.shell, p.cwd);
                }
            }
            A::Split(axis) => self.split(axis, None),
            A::ClosePane => {
                self.clear_layers();
                self.ws.close_pane();
            }
            A::Focus(id) => {
                if self.ws.current().root.find(id).is_some() {
                    self.editor = None;
                    self.ws.current_mut().focus = id;
                }
            }
            A::Restart => self.restart(None),
            A::Copy => {
                if let Some(session) = self.session()
                    && let Some(value) = session.selected()
                {
                    if platform::copy(self.hwnd, &value) {
                        session.deselect();
                        self.toast("已复制");
                    } else {
                        self.toast("剪贴板暂不可用");
                    }
                }
                return;
            }
            A::Paste => {
                if let Some(text) = platform::paste(self.hwnd)
                    && let Some(s) = self.session()
                {
                    if text.contains(['\r', '\n']) && !s.mode().contains(TermMode::BRACKETED_PASTE)
                    {
                        self.confirm = Some(Confirm {
                            title: "粘贴多行文本？".to_owned(),
                            description: "当前程序可能会立即执行其中的命令。".to_owned(),
                            button: "粘贴",
                            action: A::Paste,
                            paste: Some(text),
                            tasks: None,
                        });
                    } else {
                        s.paste(&text);
                    }
                }
                return;
            }
            A::SelectAll => {
                if let Some(s) = self.session() {
                    s.select_all();
                }
                return;
            }
            A::ClearHistory => {
                if let Some(s) = self.session() {
                    s.clear_history();
                }
                return;
            }
            A::CopyDirectory => {
                self.copy_text(&self.dir(), "已复制当前目录");
                return;
            }
            A::OpenDirectory => {
                let shell = self.ws.current().current().shell.clone();
                let cwd = self.dir();
                self.request_path(move || shell.explorer_directory(&cwd));
                return;
            }
            A::OpenLink | A::CopyLink => {
                if let Some(location) = self.navigation.menu.take() {
                    self.follow(location, action == A::CopyLink);
                }
                return;
            }
        }
        if old != self.active() {
            self.report_focus(old, false);
            self.report_focus(self.active(), true);
        }
        self.refresh_workspace();
    }

    fn split(&mut self, axis: Axis, shell: Option<Shell>) {
        self.clear_layers();
        if let Some(area) = self.layout.pane(self.active())
            && ((axis == Axis::Right && area.bounds.w < 310.)
                || (axis == Axis::Down && area.bounds.h < 185.))
        {
            self.toast("空间不足，请先放大窗口");
        } else if !self.ws.split(axis, shell) {
            self.toast("每个标签最多 16 个分屏");
        }
    }
}
