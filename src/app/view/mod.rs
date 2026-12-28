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
        c.horizontal(side, HEADER - c.pixel, area.w, mix(p.bg, p.border, 74));
        let controls = w - WINDOW_BUTTONS;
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
            let r = rect(controls + i as f32 * 45., 0., 45., HEADER - c.pixel);
            let over = self.hit(r, action);
            if over {
                c.fill(
                    r,
                    if action == A::Quit {
                        0xcd3544
                    } else {
                        p.hover()
                    },
                );
            }
            c.icon(
                r,
                icon,
                14.,
                if action == A::Quit && over {
                    0xffffff
                } else {
                    p.fg
                },
            );
        }
        if side == 0. {
            self.button(
                rect(9., (HEADER - 30.) / 2., 30., 30.),
                I::Sidebar,
                A::Sidebar,
            );
        }
        // The entire title remains a draggable part of the caption.
        let title = area.inset(WINDOW_BUTTONS + 12., 0.);
        if title.w >= 80.
            && let Some(name) = self.app.ws.tab_title(self.app.ws.active)
        {
            c.center(title, &name, 13, p.muted);
        }
    }

    fn terminals(&mut self) {
        let (c, p, app) = (self.c, self.p, self.app);
        let l = &app.layout;
        let focus = app.active();
        let multiple = l.panes.len() > 1;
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
            if multiple && active {
                c.fill(area.at(0., 0., area.w, 2.), p.accent_on(p.paper));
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
        let left = app.sidebar_list().w;
        let r = rect(left, l.height - FOOTER, l.width - left, FOOTER);
        c.fill(r, p.bg);
        c.horizontal(r.x, r.y, r.w, p.border);
        if let Some(location) = &app.navigation.hover {
            self.link_status(r, &location.link.target);
            return;
        }
        let cwd = app.dir();
        let (label, measured) = tail(c, &cwd, (r.w - 52.).max(0.), 14);
        let width = (measured + 34.).min(r.w - 20.);
        if width > 34. {
            let path = r.at(10., 1., width, r.h - 2.);
            let over = self.hit(
                path.intersect(r.at(0., 0., r.w, r.h - RESIZE_BORDER)),
                A::OpenDirectory,
            );
            if over {
                c.rounded(path, 5., p.hover());
            }
            let ink = if over {
                p.accent_on(p.hover())
            } else {
                p.muted
            };
            c.icon(path.at(4., 0., 17., path.h), I::Folder, 16., ink);
            c.text(path.at(26., 0., width - 28., path.h), &label, 14, ink);
        }
    }

    // In-place feedback leaves adjacent lines and other panes unobscured.
    fn link_status(&self, r: Rect, target: &crate::links::Target) {
        use crate::links::Target;
        let (c, p) = (self.c, self.p);
        let (icon, action) = match target {
            Target::Web(_) => (I::External, "Ctrl + 左键打开网页"),
            Target::Path(_) => (I::Folder, "Ctrl + 左键定位路径"),
            Target::Socket(_) => (I::Copy, "Ctrl + 左键复制 WebSocket 地址"),
        };
        let hint = if r.w >= 520. && !matches!(target, Target::Socket(_)) {
            format!("{action}     ·     Ctrl + 右键复制")
        } else {
            action.to_owned()
        };
        let width = c.measure(&hint, 12);
        let reserved = if r.w - width >= 220. {
            c.right(
                r.at(r.w - width - 22., 0., width + 5., r.h),
                &hint,
                12,
                p.muted,
            );
            width + 22.
        } else {
            0.
        };
        c.icon(r.at(12., 0., 18., r.h), icon, 15., p.accent_on(p.bg));
        let label = r.at(36., 0., r.w - reserved - 50., r.h);
        // Keep the filename visible on narrow panes. For URLs the scheme
        // and host at the beginning are the important part.
        let text = match target {
            Target::Path(path) => tail(c, path, label.w, 12).0,
            _ => Cow::Borrowed(target.text()),
        };
        c.text(label, &text, 12, p.fg);
    }
}

fn tail<'a>(c: &Canvas, s: &'a str, width: f32, size: u16) -> (Cow<'a, str>, f32) {
    let measured = c.measure(s, size);
    if measured <= width {
        return (Cow::Borrowed(s), measured);
    }
    let mut lo = 0;
    let mut hi = s.len();
    let available = width - c.measure("…", size);
    while lo < hi {
        let mid = s.floor_char_boundary((hi + lo) / 2);
        if c.measure(&s[mid..], size) > available {
            lo = s.ceil_char_boundary(mid + 1);
        } else {
            hi = mid;
        }
    }
    let label = format!("…{}", &s[lo..]);
    let measured = c.measure(&label, size);
    (Cow::Owned(label), measured)
}
