use super::*;
use crate::layout::SIDE_FOOTER;
use crate::workspace::{Group, Tab};

const TAB_HEIGHT: f32 = 34.;
const GROUP_HEIGHT: f32 = 30.;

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
        self.hit(rect(0., 0., w, HEADER), A::Caption);
        let logo = rect(15., (HEADER - 22.) / 2., 22., 22.);
        c.rounded(logo, 6., crate::mark::SURFACE);
        c.outline(logo, 6., crate::mark::RIM, c.pixel);
        c.icon(logo, I::Logo, 15., crate::mark::CHEVRON);
        c.strong(rect(45., 0., 86., HEADER), "MyShell", 16, p.fg);
        self.button(
            rect(w - 42., (HEADER - 30.) / 2., 30., 30.),
            I::Sidebar,
            if floating { A::Dismiss } else { A::Sidebar },
        );

        let bar = rect(12., HEADER + 6., w - 24., 32.);
        if let Some(editor) = app.editor.as_ref().filter(|e| e.field == Field::Search) {
            self.hit(bar, A::Text);
            c.rounded(bar, 7., p.bg);
            c.outline(bar, 7., p.accent_on(p.bg), 1.);
            c.icon(bar.at(8., 0., 18., bar.h), I::Search, 16., p.muted);
            self.text_field(bar.at(32., 0., bar.w - 64., bar.h), editor, "搜索会话");
            self.button(bar.at(bar.w - 29., 3., 26., 26.), I::Close, A::Dismiss);
        } else {
            let group = app.group();
            let r = bar.at(0., 0., bar.w - 38., bar.h);
            let main = r.at(0., 0., r.w - 32., r.h);
            let menu = r.at(main.w, 0., 32., r.h);
            let a = self.hit(main, A::New(group));
            let b = self.hit(menu, A::Open(List::Shells(Choice::New(group))));
            let fill = if a || b {
                p.hover()
            } else {
                mix(p.side, p.fg, 5)
            };
            c.rounded(r, 6., fill);
            if b {
                c.rounded(menu.inset(3., 3.), 5., mix(fill, p.fg, 9));
            }
            c.vertical(menu.x, r.y + 8., r.h - 16., mix(fill, p.fg, 13));
            c.icon(main.at(9., 0., 16., r.h), I::Add, 16., p.accent_on(fill));
            c.text(main.at(32., 0., main.w - 34., r.h), "新建终端", 13, p.fg);
            c.icon(menu, I::Down, 14., if b { p.fg } else { p.muted });
            let group = bar.at(bar.w - 32., 0., 32., bar.h);
            let over = self.hit(group, A::Edit(Field::NewGroup));
            c.rounded(
                group,
                6.,
                if over {
                    p.hover()
                } else {
                    mix(p.side, p.fg, 5)
                },
            );
            c.icon(group, I::FolderPlus, 17., if over { p.fg } else { p.muted });
        }

        self.rows();
        let footer = rect(0., l.height - SIDE_FOOTER, w, SIDE_FOOTER);
        c.horizontal(0., footer.y, w, p.border);
        let theme_width = (c.measure(p.short, 13) + 52.).clamp(80., (w - 92.).max(80.));
        let settings = footer.at(10., 7., w - theme_width - 26., 34.);
        if self.hit(settings, A::Settings) {
            c.rounded(settings, 7., p.hover());
        }
        c.icon(
            settings.at(5., 0., 24., settings.h),
            I::Settings,
            19.,
            p.muted,
        );
        c.text(
            settings.at(34., 0., settings.w - 35., settings.h),
            "设置",
            14,
            p.fg,
        );
        let theme = footer.at(w - theme_width - 10., 8., theme_width, 32.);
        let over = self.hit(theme, A::Open(List::Themes(app.palette.light)));
        if over {
            c.rounded(theme, 7., p.hover());
        }
        let marker = pt(theme.x + 15., theme.mid().y);
        c.dot(marker, 5., p.accent);
        c.circle(marker, 5., mix(p.accent, p.fg, 30), c.pixel);
        c.text(theme.at(26., 0., theme.w - 44., 32.), p.short, 13, p.fg);
        c.icon(theme.at(theme.w - 21., 0., 15., 32.), I::Down, 12., p.muted);
        let boundary = rect(w - 3., HEADER, 6., l.height - HEADER);
        let over = !floating && self.hit(boundary, A::ResizeSide);
        c.vertical(
            w - c.pixel,
            0.,
            l.height,
            if over { p.accent_on(p.side) } else { p.border },
        );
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
            let more = r.at(r.w - 58., 2., 26., 26.);
            self.button(more.intersect(list), I::More, A::Open(List::Group(g.id)));
            self.button(
                r.at(r.w - 29., 2., 26., 26.).intersect(list),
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
            c.rounded(r, 6., surface);
        }
        if dragging && over {
            c.fill(r.at(2., -2., r.w - 4., 2.), p.accent_on(surface));
        }
        let title = t.title(index);
        let text = r.at(34., 0., r.w - 66., r.h);
        if selected {
            c.strong(text, &title, 14, p.fg);
        } else {
            c.text(text, &title, 14, p.fg);
        }
        let parts = t.root.panes();
        if parts
            .iter()
            .any(|pane| app.sessions.get(&pane.id).is_some_and(Session::has_task))
        {
            c.dot(pt(r.x + 19., r.mid().y), 3.5, legible(p.ui[2], surface, 3.));
        }
        let marker = pt(r.right() - 16., r.mid().y);
        if over && !dragging {
            self.button(
                r.at(r.w - 30., (r.h - 25.) / 2., 25., 25.).intersect(list),
                I::Close,
                A::CloseTab(t.id),
            );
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
