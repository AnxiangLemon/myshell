//! Ctrl-hover feedback, click arming and dispatch. Each match belongs to one
//! pane, including the shell and working directory at the time of the click.
use super::*;
use crate::input::Mods;
use crate::links::{Link, Target};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Located {
    pub id: Id,
    pub link: Link,
    shell: Shell,
    cwd: String,
}

#[derive(Default)]
pub(super) struct Navigation {
    pub modifiers: Mods,
    pub hover: Option<Located>,
    pub pressed: Option<Located>,
    pub menu: Option<Located>,
}

impl App {
    pub(super) fn location_at(&self, p: Pt, mods: Mods) -> Option<Located> {
        let Action::Focus(id) = self.hit(p) else {
            return None;
        };
        let area = self.layout.pane(id)?;
        if !area.grid.contains(p) {
            return None;
        }
        let session = self.sessions.get(&id)?;
        if !mods.shift && session.mode().intersects(TermMode::MOUSE_MODE) {
            return None;
        }
        let (col, row, _) = area.point(p);
        let link = session.link(col, row)?;
        let pane = self.ws.current().root.find(id)?;
        let cwd = session
            .temporary_directory
            .clone()
            .unwrap_or_else(|| pane.directory());
        Some(Located {
            id,
            link,
            cwd,
            shell: pane.shell.clone(),
        })
    }

    pub fn modifiers(&mut self, mods: Mods) {
        self.navigation.modifiers = mods;
        if !mods.ctrl || mods.alt {
            self.navigation.pressed = None;
        }
        self.refresh_link();
    }

    pub(super) fn refresh_link(&mut self) {
        let mods = self.navigation.modifiers;
        let hover = if mods.ctrl
            && !mods.alt
            && self.menu.is_none()
            && !self.modal()
            && self.editor.is_none()
            && matches!(self.drag, None | Some(Drag::Link(..)))
        {
            self.location_at(self.mouse, mods)
        } else {
            None
        };
        if hover != self.navigation.hover {
            self.tooltip = false;
            self.navigation.hover = hover;
            self.cursor();
            self.invalidate();
        }
    }

    pub(super) fn open_web(&mut self, url: String) {
        // Let the window procedure call ShellExecute outside the UI borrow.
        self.web_target = Some(url);
        if unsafe { PostMessageW(self.hwnd as _, platform::WM_WEB, 0, 0) } == 0 {
            self.web_target = None;
            self.toast("暂时无法打开浏览器");
        }
    }

    pub(super) fn copy_text(&mut self, text: &str, message: &str) {
        self.toast(if platform::copy(self.hwnd, text) {
            message
        } else {
            "无法写入剪贴板"
        });
    }

    pub(super) fn follow(&mut self, location: Located, copy: bool) {
        let target = location.link.target;
        self.tooltip = false;
        match target {
            Target::Web(url) if !copy => self.open_web(url),
            Target::Path(path) if !copy => {
                let resolve = move |value: &str| location.shell.explorer_link(&location.cwd, value);
                // ConPTY may have padded the last column before a wide glyph.
                // A real space is indistinguishable. Prefer the literal name and
                // check the alternative on the same worker, never during hover.
                let wrapped = location.link.wrapped_path;
                self.request_path(move || {
                    resolve(&path).or_else(|| wrapped.as_deref().and_then(resolve))
                });
            }
            target => {
                let message = match target {
                    Target::Web(_) => "已复制链接",
                    Target::Socket(_) => "已复制 WebSocket 地址",
                    Target::Path(_) => "已复制路径",
                };
                self.copy_text(target.text(), message);
            }
        }
    }

    // A Windows filesystem request can remain blocked after our UI timeout.
    // Leave room for one retry without letting repeated clicks leak workers.
    fn folder_slot(&mut self) -> Option<Arc<()>> {
        // The app owns one reference, each outstanding operation one more.
        if Arc::strong_count(&self.folder_jobs) >= 3 {
            self.toast("目录访问仍在等待系统响应，请稍后重试");
            return None;
        }
        Some(self.folder_jobs.clone())
    }

    pub fn reveal_folder(&mut self, path: PathBuf) {
        let Some(slot) = self.folder_slot() else {
            return;
        };
        let hwnd = self.hwnd;
        if std::thread::Builder::new()
            .name("explorer".into())
            .spawn(move || {
                let _slot = slot;
                if !platform::reveal(hwnd, &path) {
                    unsafe {
                        PostMessageW(hwnd as _, platform::WM_REVEAL_FAILED, 0, 0);
                    }
                }
            })
            .is_err()
        {
            self.toast("暂时无法打开资源管理器");
        }
    }

    pub(super) fn request_path(
        &mut self,
        resolve: impl FnOnce() -> Option<PathBuf> + Send + 'static,
    ) {
        if self.folder.is_some() {
            self.toast("正在定位上一个路径，请稍后再试");
            return;
        }
        let Some(slot) = self.folder_slot() else {
            return;
        };
        // A WSL share or a disconnected drive can take time to answer.
        let hwnd = self.hwnd;
        let (tx, rx) = mpsc::channel();
        match std::thread::Builder::new()
            .name("resolve-folder".into())
            .spawn(move || {
                let path = resolve();
                // Allow the UI to start Explorer even if a previous request
                // timed out and this worker hasn't returned from PostMessage.
                drop(slot);
                if tx.send(path).is_ok() {
                    unsafe {
                        PostMessageW(hwnd as _, platform::WM_FOLDER, 0, 0);
                    }
                }
            }) {
            Ok(_) => {
                self.folder = Some(rx);
                self.timer(FOLDER_TIMEOUT, 12_000);
            }
            Err(_) => self.toast("暂时无法打开资源管理器"),
        }
    }
}
