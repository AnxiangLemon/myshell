use std::borrow::Cow;
use std::collections::HashMap;

use super::*;
use crate::action::Action as A;
use crate::grid_view::{self, ScrollBar, ScrollVisibility};
use crate::icons::Icon as I;
use crate::layout::{FOOTER, HEADER, RESIZE_BORDER, Rect, WINDOW_BUTTONS, rect};
use crate::theme::{Color, Palette, legible, mix};

mod overlays;
mod settings;
mod sidebar;

#[derive(Default)]
pub(super) struct Scene {
    hits: Vec<(Rect, A)>,
    pub bars: HashMap<Id, ScrollBar>,
    pub caret: Option<(Pt, f32)>,
    pub syncing: bool,
    pub list_scroll: f32,
    pub max_scroll: f32,
    pub text_origin: f32,
    pub menu_capacity: usize,
}

impl Scene {
    pub fn hit(&self, point: Pt) -> A {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(point))
            .map_or(A::None, |(_, a)| *a)
    }

    pub fn locate(&self, action: A) -> Option<Rect> {
        self.hits
            .iter()
            .rev()
            .find(|(_, a)| *a == action)
            .map(|(r, _)| *r)
    }
}

struct View<'a> {
    app: &'a App,
    c: &'a Canvas,
    p: Palette,
    scene: Scene,
}

pub(super) fn render(app: &App, canvas: &Canvas, p: Palette) -> Scene {
    let mut view = View {
        app,
        c: canvas,
        p,
        scene: Scene::default(),
    };
    view.terminals();
    view.header();
    view.sidebar();
    view.overlays();
    view.scene
}

impl View<'_> {
    fn hit(&mut self, r: Rect, action: A) -> bool {
        if r.w <= 0. || r.h <= 0. {
            return false;
        }
        self.scene.hits.push((r, action));
        self.app.hover == action && r.contains(self.app.mouse)
    }

    fn button(&mut self, r: Rect, icon: I, action: A) {
        let over = self.hit(r, action);
        if over {
            self.c.rounded(r, 6., self.p.hover());
        }
        self.c
            .icon(r, icon, 18., if over { self.p.fg } else { self.p.muted });
    }

    fn labeled(&mut self, r: Rect, label: &str, action: A, primary: bool) {
        let over = self.hit(r, action);
        let color = if primary { self.p.accent } else { self.p.panel };
        let fill = if over {
            mix(color, self.p.fg, 9)
        } else {
            color
        };
        self.c.rounded(r, 6., fill);
        if !primary {
            self.c.outline(r, 6., self.p.border, self.c.pixel);
        }
        self.c.center(
            r,
            label,
            13,
            if primary && !over {
                self.p.on_accent()
            } else if primary {
                legible(self.p.bg, fill, 4.5)
            } else {
                self.p.fg
            },
        );
    }

    fn header(&mut self) {
        let (c, p, l) = (self.c, self.p, &self.app.layout);
        let (side, w) = (self.app.sidebar_list().w, l.width);
        let area = rect(side, 0., w - side, HEADER);
        self.hit(area, A::Caption);
        c.fill(area, p.bg);
        let controls = w - WINDOW_BUTTONS;
        let button_width = WINDOW_BUTTONS / 3.;
        for (i, (icon, action)) in [
            (I::Minus, A::Minimize),
            (
                if self.app.maximized {
                    I::Restore
                } else {
                    I::Maximize
                },
                A::Maximize,
            ),
            (I::Close, A::Quit),
        ]
        .into_iter()
        .enumerate()
        {
            let r = rect(controls + i as f32 * button_width, 0., button_width, HEADER);
            let over = self.hit(r, action);
            if over {
                c.fill(
                    r,
                    if action == A::Quit {
                        0xc42b1c
                    } else {
                        p.hover()
                    },
                );
            }
            c.icon(
                r,
                icon,
                20.,
                if action == A::Quit && over {
                    0xffffff
                } else if over {
                    p.fg
                } else {
                    p.muted
                },
            );
        }
        if side == 0. {
            self.button(
                rect(9., (HEADER - 28.) / 2., 30., 28.),
                I::Sidebar,
                A::Sidebar,
            );
        }
        // The entire title remains a draggable part of the caption.
        let title = area.inset(WINDOW_BUTTONS + 12., 0.);
        if title.w >= 80.
            && let Some(name) = self.app.ws.tab_title(self.app.ws.active)
        {
            let width = c.measure_mono(&name, 12).ceil().min(title.w);
            c.monospace(
                title.center(width, title.h),
                &name,
                12,
                mix(p.bg, p.muted, 78),
            );
        }
    }

    fn terminals(&mut self) {
        let (c, p, app) = (self.c, self.p, self.app);
        let l = &app.layout;
        let focus = app.active();
        let multiple = l.panes.len() > 1;
        if c.has_wallpaper() {
            let body = rect(l.side, HEADER, l.width - l.side, l.height - HEADER - FOOTER);
            c.fill(body, p.paper);
            c.draw_wallpaper(body, f32::from(app.ws.settings.background_opacity) / 100.);
        }
        if let Some(cache) = &c.panes {
            cache
                .borrow_mut()
                .retain(|id, _| l.pane(*id).is_some() && app.sessions.contains_key(id));
        }
        for &pane in &l.panes {
            let area = pane.bounds;
            let active = pane.id == focus;
            self.hit(area, A::Focus(pane.id));
            let session = app.sessions.get(&pane.id);
            if let Some(s) = session {
                let frame = s.frame();
                self.scene.syncing |= frame.syncing;
                let focused = active
                    && app.focused
                    && app.menu.is_none()
                    && !app.modal()
                    && app.editor.is_none();
                let hint = app.scroll_hint == Some(pane.id);
                let dragging = matches!(app.drag, Some(Drag::Scroll(id, _)) if id == pane.id);
                let grid = grid_view::draw(
                    c,
                    p,
                    pane,
                    frame,
                    focused,
                    if dragging || (hint && app.hover == A::Scroll(pane.id)) {
                        ScrollVisibility::Hovered
                    } else if hint {
                        ScrollVisibility::Hint
                    } else {
                        ScrollVisibility::Hidden
                    },
                    app.navigation
                        .hover
                        .as_ref()
                        .filter(|h| h.id == pane.id)
                        .map(|h| &h.link),
                );
                if active {
                    self.scene.caret = grid.caret.map(|pos| (pos, pane.cell.y));
                }
                if let Some(bar) = grid.scroll {
                    self.scene.bars.insert(pane.id, bar);
                    self.hit(bar.track, A::Scroll(pane.id));
                }
            }
            // Composite after the pane bitmap so changing focus never bakes
            // the shade into cached terminal content.
            if multiple && !active {
                let (shade, opacity) = if p.light { (0, 0.045) } else { (p.side, 0.22) };
                c.translucent(area, 0., shade, opacity);
            }
            let error = session
                .and_then(|s| match &s.status {
                    Status::Failed(msg) => Some(msg.clone()),
                    Status::Exited(code) => Some(format!("Shell 已退出 · {code}")),
                    _ => None,
                })
                .or_else(|| app.errors.get(&pane.id).cloned());
            if let Some(error) = error {
                c.clip(area);
                let r = area.at(9., area.h - 54., area.w - 18., 45.);
                c.rounded(r, 7., p.panel);
                c.outline(r, 7., p.border, c.pixel);
                if active && r.w > 200. {
                    c.text(r.at(12., 0., r.w - 101., 45.), &error, 13, p.fg);
                    self.labeled(r.at(r.w - 84., 7., 77., 31.), "重新启动", A::Restart, true);
                } else {
                    c.center(r.inset(8., 0.), &error, 12, p.muted);
                }
                c.unclip();
            }
        }
        for d in &l.dividers {
            let hover = self.hit(d.line, A::ResizePane(d.id, d.axis));
            let tint = if hover {
                p.accent_on(p.paper)
            } else {
                p.border
            };
            let m = d.line.mid();
            match d.axis {
                Axis::Right => c.vertical(m.x, d.line.y, d.line.h, tint),
                Axis::Down => c.horizontal(d.line.x, m.y, d.line.w, tint),
            }
        }
        self.footer();
    }

    fn footer(&mut self) {
        let (c, p, app) = (self.c, self.p, self.app);
        let l = &app.layout;
        let left = app.sidebar_list().w;
        let r = rect(left, l.height - FOOTER, l.width - left, FOOTER);
        c.fill(r, p.side);
        c.horizontal(r.x, r.y, r.w, p.border);
        if let Some(location) = &app.navigation.hover {
            self.link_status(r, &location.link.target);
            return;
        }
        let r = r.inset(12., 0.);
        let Some(index) = l.panes.iter().position(|pane| pane.id == app.active()) else {
            return;
        };
        let size = l.panes[index].size;
        let mut grid = format!("{}×{}", size.cols, size.rows);
        if l.panes.len() > 1 {
            grid = format!("{}/{} · {grid}", index + 1, l.panes.len());
        }
        let measure = |s: &str| c.measure_mono(s, 12);
        let width = measure(&grid).ceil();
        let status = r.at(r.w - width, 0., width, r.h);
        c.monospace(status, &grid, 12, mix(p.side, p.muted, 78));

        // Keep room for the path even with a very long WSL distribution name.
        let shell: Cow<'_, str> = match &app.ws.current().current().shell {
            Shell::Pwsh => "pwsh".into(),
            Shell::PowerShell51 => "powershell".into(),
            Shell::Cmd => "cmd".into(),
            Shell::GitBash => "bash".into(),
            Shell::Wsl(name) if name.is_empty() => "wsl".into(),
            Shell::Wsl(name) => {
                let (name, _) = fit_tail(name, (r.w - width) / 2. - measure("wsl:"), measure);
                format!("wsl:{name}").into()
            }
        };
        let shell_width = measure(&shell).ceil();
        c.monospace(
            r.at(0., 0., shell_width, r.h),
            &shell,
            12,
            p.accent_on(p.side),
        );
        let separator = r.at(shell_width + 8., 0., measure("·").ceil(), r.h);
        c.monospace(separator, "·", 12, p.muted);

        let x = separator.right() + 4.;
        let available = status.x - x - 12.;
        let cwd = app.dir();
        let (label, measured) = fit_tail(&cwd, available - 8., measure);
        let path = rect(x, r.y + 2., (measured.ceil() + 8.).min(available), r.h - 4.);
        let over = self.hit(
            path.intersect(r.at(0., 0., r.w, r.h - RESIZE_BORDER)),
            A::OpenDirectory,
        );
        if over {
            c.rounded(path, 4., p.hover());
        }
        c.monospace(
            path.inset(4., 0.),
            &label,
            12,
            if over { p.fg } else { p.muted },
        );
    }

    // In-place feedback leaves adjacent lines and other panes unobscured.
    fn link_status(&self, r: Rect, target: &crate::links::Target) {
        use crate::links::Target;
        let (c, p) = (self.c, self.p);
        let (icon, hint) = match target {
            Target::Web(_) => (I::External, "Ctrl+左键打开网页 · Ctrl+右键复制"),
            Target::Path(_) => (I::Folder, "Ctrl+左键定位路径 · Ctrl+右键复制"),
            Target::Socket(_) => (I::Copy, "Ctrl+左键复制 WebSocket 地址"),
        };
        let width = c.measure_mono(hint, 12).ceil();
        let reserved = if r.w - width >= 160. {
            c.monospace(r.at(r.w - width - 12., 0., width, r.h), hint, 12, p.muted);
            width + 12.
        } else {
            0.
        };
        c.icon(r.at(12., 0., 18., r.h), icon, 15., p.accent_on(p.side));
        let label = r.at(36., 0., r.w - reserved - 50., r.h);
        // Keep the filename visible on narrow panes. For URLs the scheme
        // and host at the beginning are the important part.
        let text = match target {
            Target::Path(path) => fit_tail(path, label.w, |s| c.measure_mono(s, 12)).0,
            _ => Cow::Borrowed(target.text()),
        };
        c.monospace(label, &text, 12, p.fg);
    }
}

fn tail<'a>(c: &Canvas, s: &'a str, width: f32, size: u16) -> (Cow<'a, str>, f32) {
    fit_tail(s, width, |s| c.measure(s, size))
}

fn fit_tail(s: &str, width: f32, measure: impl Fn(&str) -> f32) -> (Cow<'_, str>, f32) {
    let measured = measure(s);
    if measured <= width {
        return (Cow::Borrowed(s), measured);
    }
    let mut lo = 0;
    let mut hi = s.len();
    let available = width - measure("…");
    while lo < hi {
        let mid = s.floor_char_boundary((hi + lo) / 2);
        if measure(&s[mid..]) > available {
            lo = s.ceil_char_boundary(mid + 1);
        } else {
            hi = mid;
        }
    }
    let label = format!("…{}", &s[lo..]);
    let measured = measure(&label);
    (Cow::Owned(label), measured)
}
