use super::*;
use crate::layout::SIDE_FOOTER;
use crate::workspace::{Group, Tab};

const TAB_HEIGHT: f32 = 30.;
const GROUP_HEIGHT: f32 = 26.;

impl View<'_> {
    pub(super) fn sidebar(&mut self) {
        let (app, c, p, l) = (self.app, self.c, self.p, &self.app.layout);
        let w = app.sidebar_list().w;
        if w == 0. {
            return;
        }
        let floating = l.side == 0.;
        if floating {
            let content = rect(w, HEADER, l.width - w, l.height - HEADER - FOOTER);
            self.hit(content, A::Dismiss);
            c.translucent(content, 0., 0, if p.light { 0.12 } else { 0.32 });
            self.hit(rect(0., 0., w, l.height), A::Block);
        }
        c.fill(rect(0., 0., w, l.height), p.side);
        self.sidebar_header(w, floating);
        self.rows();
        self.sidebar_footer(rect(0., l.height - SIDE_FOOTER, w, SIDE_FOOTER));
        let boundary = rect(w - 3., HEADER, 6., l.height - HEADER);
        let over = !floating && self.hit(boundary, A::ResizeSide);
        c.vertical(
            w - c.pixel,
            0.,
            l.height,
            if over { p.accent_on(p.side) } else { p.border },
        );
    }

    fn sidebar_header(&mut self, w: f32, floating: bool) {
        let (app, c, p) = (self.app, self.c, self.p);
        self.hit(rect(0., 0., w, HEADER), A::Caption);
        let bar = rect(8., (HEADER - 26.) / 2., w - 46., 26.);
        self.button(
            rect(w - 34., bar.y, 26., bar.h),
            I::Sidebar,
            if floating { A::Dismiss } else { A::Sidebar },
        );

        if let Some(editor) = app.editor.as_ref().filter(|e| e.field == Field::Search) {
            self.hit(bar, A::Text);
            c.rounded(bar, 5., p.bg);
            c.outline(bar, 5., p.accent_on(p.bg), 1.);
            c.icon(bar.at(6., 0., 16., bar.h), I::Search, 15., p.muted);
            let end = if floating { 6. } else { 26. };
            self.text_field(
                bar.at(26., 0., bar.w - 26. - end, bar.h),
                editor,
                "搜索会话",
            );
            if !floating {
                self.button(bar.at(bar.w - 24., 2., 22., 22.), I::Close, A::Dismiss);
            }
        } else {
            let group = app.group();
            // Leave a draggable gap before the sidebar toggle on wider sidebars.
            let r = bar.at(0., 0., (bar.w - 34.).min(116.), bar.h);
            let main = r.at(0., 0., r.w - 24., r.h);
            let menu = r.at(main.w, 0., 24., r.h);
            let a = self.hit(main, A::New(group));
            let b = self.hit(menu, A::Open(List::Shells(Choice::New(group))));
            let fill = if a || b {
                p.hover()
            } else {
                mix(p.side, p.fg, 5)
            };
            c.rounded(r, 5., fill);
            if b {
                c.rounded(menu.inset(2., 2.), 4., mix(fill, p.fg, 9));
            }
            c.vertical(menu.x, r.y + 6., r.h - 12., mix(fill, p.fg, 13));
            let label = main.center(70., r.h);
            c.icon(label.at(0., 0., 16., r.h), I::Add, 15., p.accent_on(fill));
            c.text(label.at(19., 0., 51., r.h), "新建终端", 12, p.fg);
            c.icon(menu, I::Down, 14., if b { p.fg } else { p.muted });
            let group = bar.at(r.w + 4., 0., 26., bar.h);
            let over = self.hit(group, A::Edit(Field::NewGroup));
            c.rounded(
                group,
                5.,
                if over {
                    p.hover()
                } else {
                    mix(p.side, p.fg, 5)
                },
            );
            c.icon(group, I::FolderPlus, 17., if over { p.fg } else { p.muted });
        }
    }

    fn sidebar_footer(&mut self, footer: Rect) {
        let (c, p) = (self.c, self.p);
        c.horizontal(footer.x, footer.y, footer.w, p.border);
        let bar = footer.inset(8., 2.);
        let settings = bar.at(0., 0., 64., bar.h);
        if self.hit(settings, A::Settings) {
            c.rounded(settings, 4., p.hover());
        }
        c.icon(settings.at(5., 0., 16., bar.h), I::Settings, 14., p.muted);
        c.text(settings.at(26., 0., 32., bar.h), "设置", 12, p.fg);
        let width = (c.measure(p.short, 12) + 42.).min(bar.w - settings.w - 4.);
        let theme = bar.at(bar.w - width, 0., width, bar.h);
        let over = self.hit(theme, A::Open(List::Themes(self.app.palette.light)));
        if over {
            c.rounded(theme, 4., p.hover());
        }
        let marker = pt(theme.x + 10., theme.mid().y);
        c.dot(marker, 4., p.accent);
        c.circle(marker, 4., mix(p.accent, p.fg, 30), c.pixel);
        c.text(theme.at(19., 0., width - 39., bar.h), p.short, 12, p.fg);
        c.icon(theme.at(width - 18., 0., 14., bar.h), I::Down, 12., p.muted);
    }

    fn rows(&mut self) {
        enum Row<'a> {
            Header(&'a Group),
            Tab(&'a Tab, usize),
        }
        let (app, c, p) = (self.app, self.c, self.p);
        let list = app.sidebar_list();
        let search = app.editor.as_ref().filter(|e| e.field == Field::Search);
        let matches = search.map(|e| app.filtered(&e.text.value));
        let selected = search
            .and_then(|e| matches.as_ref()?.get(e.index))
            .copied()
            .unwrap_or(app.ws.active);
        let matches = matches.map(|ids| ids.into_iter().collect::<HashSet<_>>());
        let mut entries = Vec::new();
        let mut height = 0.;
        let mut reveal = None;
        for group in &app.ws.groups {
            let mut tabs = group
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| matches.as_ref().is_none_or(|ids| ids.contains(&t.id)))
                .peekable();
            if search.is_some() && tabs.peek().is_none() {
                continue;
            }
            entries.push((height, Row::Header(group)));
            height += GROUP_HEIGHT;
            if !group.collapsed || search.is_some() {
                for (index, t) in tabs {
                    if t.id == selected {
                        reveal = Some(height);
                    }
                    entries.push((height, Row::Tab(t, index)));
                    height += TAB_HEIGHT;
                }
            }
            height += 6.;
        }
        let max = (height - list.h).max(0.);
        let mut scroll = app.list_scroll.clamp(0., max);
        if app.reveal
            && let Some(y) = reveal
        {
            scroll = scroll.min(y).max(y + TAB_HEIGHT - list.h).clamp(0., max);
        }
        self.scene.list_scroll = scroll;
        self.scene.max_scroll = max;
        c.clip(list);
        if entries.is_empty() {
            c.center(
                list.at(0., 18., list.w, 30.),
                "未找到匹配的会话",
                13,
                p.muted,
            );
        }
        for (offset, entry) in entries {
            let y = list.y + offset - scroll;
            if y > list.bottom() || y + TAB_HEIGHT < list.y {
                continue;
            }
            match entry {
                Row::Header(g) => {
                    self.group_row(g, rect(9., y, list.w - 18., GROUP_HEIGHT), search.is_some())
                }
                Row::Tab(t, index) => self.tab_row(
                    t,
                    index,
                    rect(12., y + 1., list.w - 24., TAB_HEIGHT - 2.),
                    t.id == selected,
                ),
            }
        }
        if max > 0. {
            let h = (list.h * list.h / height).max(28.);
            c.rounded(
                rect(list.w - 5., list.y + scroll / max * (list.h - h), 3., h),
                1.5,
                mix(p.side, p.muted, 55),
            );
        }
        c.unclip();
    }

    fn group_row(&mut self, g: &Group, r: Rect, search: bool) {
        let (c, p, app) = (self.c, self.p, self.app);
        let list = app.sidebar_list();
        let over = r.contains(app.mouse) && !app.modal() && app.menu.is_none();
        self.hit(r.intersect(list), A::ToggleGroup(g.id));
        if over {
            c.rounded(r.inset(1., 2.), 6., p.hover());
        }
        if matches!(app.drag, Some(Drag::Tab(_, _, true))) && over {
            c.outline(r, 6., p.accent_on(p.side), c.pixel);
        }
        let icon = if g.collapsed && !search {
            I::Next
        } else {
            I::Down
        };
        c.icon(r.at(3., 0., 19., r.h), icon, 13., p.muted);
        let reserved = if over { 60. } else { 10. };
        c.strong(
            r.at(25., 0., r.w - reserved - 25., r.h),
            &g.name,
            13,
            p.muted,
        );
        if over {
            let more = r.at(r.w - 54., 1., 24., 24.);
            self.button(more.intersect(list), I::More, A::Open(List::Group(g.id)));
            self.button(
                r.at(r.w - 27., 1., 24., 24.).intersect(list),
                I::Add,
                A::New(g.id),
            );
        }
    }

    fn tab_row(&mut self, t: &Tab, index: usize, r: Rect, selected: bool) {
        let (app, c, p) = (self.app, self.c, self.p);
        let list = app.sidebar_list();
        let over = r.contains(app.mouse) && !app.modal() && app.menu.is_none();
        self.hit(r.intersect(list), A::Activate(t.id));
        let dragging = matches!(app.drag, Some(Drag::Tab(_, _, true)));
        let surface = if selected {
            p.active()
        } else if over {
            p.hover()
        } else {
            p.side
        };
        if selected || over {
            c.rounded(r, 5., surface);
        }
        if selected {
            c.rounded(r.at(1.5, 6., 2.5, r.h - 12.), 1.25, p.accent_on(surface));
        }
        if dragging && over {
            c.fill(r.at(2., -2., r.w - 4., 2.), p.accent_on(surface));
        }
        let shell = &t.current().shell;
        let tint = match shell {
            Shell::Pwsh | Shell::PowerShell51 => p.ui[4],
            Shell::Wsl(_) => p.ui[2],
            Shell::GitBash => p.ui[3],
            Shell::Cmd => p.muted,
        };
        c.icon(
            r.at(8., 0., 18., r.h),
            shell.icon(),
            15.,
            legible(tint, surface, 3.5),
        );
        let parts = t.root.panes();
        let badge = if parts.len() > 1 { 22. } else { 0. };
        let title = t.title(index);
        let text = r.at(32., 0., r.w - 32. - 28. - badge, r.h);
        if selected {
            c.strong(text, &title, 13, p.fg);
        } else {
            c.text(text, &title, 13, mix(p.fg, p.muted, 22));
        }
        if over && !dragging {
            self.button(
                r.at(r.w - 25., 2., 24., 24.).intersect(list),
                I::Close,
                A::CloseTab(t.id),
            );
            return;
        }
        if parts.len() > 1 {
            c.monospace(
                r.at(r.w - 22. - badge, 0., badge, r.h),
                &format!("{}×", parts.len()),
                11,
                p.muted,
            );
        }
        let marker = pt(r.right() - 13., r.mid().y);
        if parts
            .iter()
            .any(|pane| app.sessions.get(&pane.id).is_some_and(Session::has_task))
        {
            c.dot(marker, 3., legible(p.ui[2], surface, 3.));
        } else if parts.iter().any(|p| {
            app.sessions.get(&p.id).is_some_and(|s| s.status.ended())
                || app.errors.contains_key(&p.id)
        }) {
            c.dot(marker, 3., legible(p.ui[1], surface, 3.));
        } else if parts
            .iter()
            .any(|p| app.sessions.get(&p.id).is_some_and(|s| s.unread))
        {
            c.dot(marker, 3., p.accent_on(surface));
        }
    }
}
