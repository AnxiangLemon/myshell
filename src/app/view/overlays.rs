use super::*;

impl View<'_> {
    pub(super) fn overlays(&mut self) {
        let app = self.app;
        if app.settings {
            self.settings();
        }
        if app.help {
            self.help();
        }
        if let Some(editor) = &app.editor {
            if editor.field == Field::Find {
                self.find(editor);
            } else if let Field::Color(role) = editor.field {
                self.color_editor(editor, role);
            } else if editor.field.dialog() {
                self.editor(editor);
            }
        }
        if let Some(menu) = &app.menu {
            self.menu(menu);
        }
        if let Some(confirm) = &app.confirm {
            self.confirm(confirm);
        }
        if let Some(msg) = app.toast.as_ref() {
            let screen = app.layout.screen();
            let w = (self.c.measure(msg, 13) + 34.).min(screen.w - 32.);
            let r = rect((screen.w - w) / 2., screen.h - 76., w, 35.);
            self.panel(r, 8.);
            self.c.center(r.inset(12., 0.), msg, 13, self.p.fg);
        } else if app.tooltip
            && let A::Activate(id) = app.hover
            && self.scene.hit(app.mouse) == app.hover
            && let Some(tab) = app.ws.tab(id)
        {
            let panes = tab.root.panes();
            let running: Vec<_> = panes
                .iter()
                .enumerate()
                .filter_map(|(i, pane)| {
                    app.sessions
                        .get(&pane.id)
                        .is_some_and(Session::has_task)
                        .then_some(i)
                })
                .collect();
            let pane = running.first().map_or_else(|| tab.current(), |&i| panes[i]);
            let state = match app.sessions.get(&pane.id).map(|s| &s.status) {
                Some(Status::Running) if app.sessions[&pane.id].temporary_directory.is_some() => {
                    "临时使用主目录"
                }
                Some(Status::Running) => "空闲",
                Some(Status::Starting) => "启动中",
                Some(Status::Exited(_)) => "已退出",
                Some(Status::Failed(_)) => "启动失败",
                None if app.errors.contains_key(&pane.id) => "启动失败",
                None => "切换时启动",
            };
            let state = if running.is_empty() {
                state.to_owned()
            } else if panes.len() == 1 {
                "任务运行中".to_owned()
            } else {
                let numbers = running
                    .iter()
                    .map(|i| (i + 1).to_string())
                    .collect::<Vec<_>>();
                format!("分屏 {} 有任务运行", numbers.join("、"))
            };
            let title = format!("{}  ·  {state}", app.ws.tab_title(id).unwrap_or_default());
            let x = app.sidebar_list().w + 6.;
            let directory = app
                .sessions
                .get(&pane.id)
                .and_then(|s| s.temporary_directory.clone())
                .unwrap_or_else(|| pane.directory());
            let (path, measured) = tail(self.c, &directory, app.layout.width - x - 36., 13);
            let width = measured.max(self.c.measure(&title, 12)) + 28.;
            let y = (app.mouse.y - 29.).clamp(6., (app.layout.height - 66.).max(6.));
            let r = rect(x, y, width.min(app.layout.width - x - 8.), 58.);
            self.panel(r, 7.);
            self.c
                .text(r.at(13., 6., r.w - 26., 21.), &title, 12, self.p.muted);
            self.c
                .text(r.at(13., 27., r.w - 26., 23.), &path, 13, self.p.fg);
        } else if app.tooltip
            && let Some(hint) = app.hover.hint()
            && self.scene.hit(app.mouse) == app.hover
        {
            let w = self.c.measure(hint, 12) + 22.;
            let x = app.mouse.x.min(app.layout.width - w - 6.).max(6.);
            let y = if app.mouse.y > app.layout.height - 54. {
                app.mouse.y - 38.
            } else {
                app.mouse.y + 20.
            };
            let r = rect(x, y, w, 29.);
            self.panel(r, 6.);
            self.c.center(r, hint, 12, self.p.fg);
        }
    }

    pub(super) fn panel(&self, r: Rect, radius: f32) {
        for i in 1..=8 {
            let dx = i as f32;
            self.c.translucent(
                rect(r.x - dx, r.y - dx + 3., r.w + dx * 2., r.h + dx * 2.),
                radius + dx,
                0,
                if self.p.light { 0.014 } else { 0.035 },
            );
        }
        self.c.rounded(r, radius, self.p.panel);
        self.c.outline(
            r,
            radius,
            mix(self.p.border, self.p.muted, 18),
            self.c.pixel,
        );
    }

    pub(super) fn modal(&mut self, width: f32, height: f32, title: &str) -> Rect {
        let screen = self.app.layout.screen();
        self.hit(screen, A::Dismiss);
        self.c
            .translucent(screen, 0., 0, if self.p.light { 0.22 } else { 0.48 });
        let r = screen.center(width, height);
        self.panel(r, 14.);
        self.hit(r, A::Block);
        self.c
            .strong(r.at(24., 9., r.w - 80., 38.), title, 18, self.p.fg);
        self.button(r.at(r.w - 46., 13., 30., 30.), I::Close, A::Dismiss);
        r
    }

    pub(super) fn link(&mut self, r: Rect, icon: I, label: &str, action: A) {
        let over = self.hit(r, action);
        if over {
            self.c.rounded(r, 6., self.p.hover());
        }
        self.c.icon(
            r.at(6., 0., 22., r.h),
            icon,
            16.,
            if over {
                self.p.accent_on(self.p.hover())
            } else {
                self.p.muted
            },
        );
        self.c
            .text(r.at(32., 0., r.w - 35., r.h), label, 13, self.p.fg);
    }

    pub(super) fn dropdown(&mut self, r: Rect, label: &str, action: A) {
        let over = self.hit(r, action);
        let (c, p) = (self.c, self.p);
        c.rounded(r, 6., p.bg);
        c.outline(
            r,
            6.,
            if over { p.accent_on(p.bg) } else { p.border },
            c.pixel,
        );
        c.text(r.at(12., 0., r.w - 45., r.h), label, 13, p.fg);
        c.icon(r.at(r.w - 29., 0., 20., r.h), I::Down, 14., p.muted);
    }

    fn help(&mut self) {
        let r = self.modal(534., 456., "快捷键");
        let labels = [
            ("新建终端", "Ctrl+T"),
            ("选择 Shell 新建", "Ctrl+Shift+T"),
            ("在同一目录新建", "Ctrl+Shift+N"),
            ("新建分组", "Ctrl+Shift+G"),
            ("搜索会话", "Ctrl+P"),
            ("查找终端输出", "Ctrl+F"),
            ("最早输出", "Shift+Home"),
            ("最新输出", "Shift+End"),
            ("向右分屏", "Ctrl+Shift+D"),
            ("向下分屏", "Ctrl+Shift+E"),
            ("切换分屏", "Alt+Shift+方向键"),
            ("关闭分屏", "Ctrl+Shift+W"),
            ("下个标签", "Ctrl+Tab"),
            ("切换标签", "Ctrl+1…9"),
            ("打开网址或路径", "Ctrl+左键"),
            ("复制网址或路径", "Ctrl+右键"),
            ("复制选区", "Ctrl+Shift+C"),
            ("粘贴", "Ctrl+V"),
            ("重命名标签", "F2"),
            ("切换侧栏", "Ctrl+B"),
            ("调整字号", "Ctrl+ / Ctrl−"),
            ("还原字号", "Ctrl+0"),
            ("设置", "Ctrl+,"),
            ("快捷键", "F1"),
        ];
        for (i, (label, key)) in labels.into_iter().enumerate() {
            let slot = r.at(
                22. + 252. * (i % 2) as f32,
                56. + 32. * (i / 2) as f32,
                234.,
                31.,
            );
            self.c.text(slot, label, 13, self.p.fg);
            self.c.right(slot, key, 12, self.p.accent_on(self.p.panel));
            self.c
                .horizontal(slot.x, slot.bottom(), slot.w, self.p.border);
        }
    }

    fn menu(&mut self, menu: &Menu) {
        if let List::Themes(light) = menu.list {
            self.theme_menu(menu, light);
            return;
        }
        let (app, c, p) = (self.app, self.c, self.p);
        let screen = app.layout.screen();
        let capacity = (((screen.h - 28.) / 40.).floor() as usize).max(1);
        self.scene.menu_capacity = capacity;
        let entries = menu
            .items
            .iter()
            .enumerate()
            .skip(menu.first)
            .take(capacity)
            .collect::<Vec<_>>();
        let height = 12.
            + entries
                .iter()
                .map(|(_, e)| if e.separator { 40. } else { 33. })
                .sum::<f32>();
        let width = if entries.iter().any(|(_, e)| !e.suffix.is_empty()) {
            252.
        } else {
            218.
        };
        let x = menu.anchor.x.clamp(7., (screen.w - width - 7.).max(7.));
        let below = menu.anchor.y;
        let y = if below + height > screen.h - 8. {
            (below - height - 40.).max(7.)
        } else {
            below.max(7.)
        };
        let r = rect(x, y, width, height);
        self.hit(screen, A::CloseMenu);
        self.panel(r, 9.);
        self.hit(r, A::Block);
        let mut offset = 6.;
        for (i, e) in entries {
            if e.separator {
                c.horizontal(x + 10., y + offset + 3., width - 20., p.border);
                offset += 7.;
            }
            let slot = r.at(6., offset, width - 12., 33.);
            let over = self.hit(slot, e.action);
            let is_hover = menu.index.map_or(over, |index| i == index);
            let surface = if !is_hover {
                p.panel
            } else if e.danger {
                mix(p.panel, p.ui[1], 15)
            } else {
                mix(p.panel, p.fg, 8)
            };
            if is_hover {
                c.rounded(slot, 5., surface);
            }
            let ink = if e.danger {
                legible(p.ui[1], surface, 4.5)
            } else if e.selected {
                p.accent_on(surface)
            } else {
                p.fg
            };
            c.icon(
                slot.at(5., 0., 22., slot.h),
                e.icon,
                16.,
                if e.danger || e.selected { ink } else { p.muted },
            );
            let suffix_width = if e.suffix.is_empty() {
                26.
            } else {
                c.measure(e.suffix, 12) + 12.
            };
            c.text(
                slot.at(35., 0., slot.w - 41. - suffix_width, slot.h),
                &e.label,
                13,
                ink,
            );
            if e.selected {
                c.icon(slot.at(slot.w - 26., 0., 21., slot.h), I::Check, 14., ink);
            } else if !e.suffix.is_empty() {
                c.right(
                    slot.inset(11., 0.),
                    e.suffix,
                    12,
                    legible(p.muted, surface, 4.5),
                );
            }
            offset += 33.;
        }
        if capacity < menu.items.len() {
            let fraction = capacity as f32 / menu.items.len() as f32;
            let y = menu.first as f32 / menu.items.len() as f32;
            c.rounded(
                r.at(
                    width - 5.,
                    5. + y * (height - 10.),
                    2.,
                    fraction * (height - 10.),
                ),
                1.,
                p.muted,
            );
        }
    }

    fn confirm(&mut self, confirm: &Confirm) {
        let r = if let Some(tasks) = &confirm.tasks {
            let height = 58. * tasks.rows.len().min(TaskList::PAGE) as f32;
            let r = self.modal(512., 154. + height, &confirm.title);
            self.c.text(
                r.at(24., 43., r.w - 48., 24.),
                &confirm.description,
                14,
                self.p.muted,
            );
            self.task_list(r.at(24., 79., r.w - 48., height), tasks);
            r
        } else {
            let r = self.modal(412., 165., &confirm.title);
            self.c.text(
                r.at(24., 55., r.w - 48., 36.),
                &confirm.description,
                14,
                self.p.muted,
            );
            r
        };
        let cancel = r.at(r.w - 220., r.h - 57., 90., 34.);
        let accept = r.at(r.w - 121., r.h - 57., 97., 34.);
        self.labeled(cancel, "取消", A::Cancel, false);
        self.labeled(accept, confirm.button, A::Accept, true);
        if let Some(action) = confirm.tasks.as_ref().and_then(|t| t.button) {
            let focus = if action == A::Cancel { cancel } else { accept };
            self.c.outline(
                focus.inset(-3., -3.),
                8.,
                self.p.accent_on(self.p.panel),
                1.5,
            );
        }
    }

    fn task_list(&mut self, list: Rect, tasks: &TaskList) {
        let (c, p) = (self.c, self.p);
        let base = mix(p.panel, p.bg, 55);
        c.rounded(list, 8., base);
        c.outline(list, 8., p.border, c.pixel);
        for (slot, task) in tasks
            .rows
            .iter()
            .skip(tasks.first)
            .take(TaskList::PAGE)
            .enumerate()
        {
            let row = list.at(0., slot as f32 * 58., list.w, 58.);
            let action = A::JumpToTask(task.pane);
            self.hit(row, action);
            let selected = tasks.focused() == action;
            let surface = if selected {
                mix(base, p.accent, 10)
            } else {
                base
            };
            let accent = p.accent_on(surface);
            let muted = legible(p.muted, surface, 4.5);
            if selected {
                c.rounded(row.inset(3., 3.), 6., surface);
                c.outline(row.inset(3., 3.), 6., mix(base, accent, 55), c.pixel);
            } else if slot > 0 && tasks.selected + 1 != tasks.first + slot {
                c.horizontal(row.x + 12., row.y, row.w - 24., p.border);
            }
            c.icon(row.at(9., 0., 28., row.h), task.shell.icon(), 19., accent);
            let width = row.w - 116.;
            let top = row.at(43., 7., width, 23.);
            let group = c.measure(&task.group, 13).min(106.);
            c.text(top.at(0., 0., group + 1., top.h), &task.group, 13, muted);
            c.icon(top.at(group + 2., 0., 17., top.h), I::Next, 11., muted);
            let mut title_width = width - group - 21.;
            if let Some(index) = task.split {
                c.right(top, &format!("分屏 {index}"), 12, muted);
                title_width -= 58.;
            }
            c.strong(
                top.at(group + 21., 0., title_width, top.h),
                &task.title,
                14,
                p.fg,
            );
            let shell = task.shell.label();
            let label = c.measure(&shell, 12).min(130.);
            let detail = row.at(43., 29., width, 21.);
            c.text(detail.at(0., 0., label + 1., detail.h), &shell, 12, muted);
            c.dot(pt(detail.x + label + 8., detail.mid().y), 1.2, muted);
            let path = detail.at(label + 16., 0., width - label - 16., detail.h);
            c.text(path, &tail(c, &task.directory, path.w, 12).0, 12, muted);
            c.center(row.at(row.w - 61., 0., 34., row.h), "跳转", 13, accent);
            c.icon(row.at(row.w - 29., 0., 18., row.h), I::Next, 13., accent);
        }
        let footer = list.at(0., list.h + 18., 215., 34.);
        if tasks.rows.len() > TaskList::PAGE {
            let end = tasks.first + TaskList::PAGE;
            if tasks.first > 0 {
                self.button(footer.at(0., 2., 30., 30.), I::Up, A::TaskPage(false));
            }
            c.center(
                footer.at(31., 0., 103., footer.h),
                &format!("{}–{} / {}", tasks.first + 1, end, tasks.rows.len()),
                13,
                p.muted,
            );
            if end < tasks.rows.len() {
                self.button(footer.at(135., 2., 30., 30.), I::Down, A::TaskPage(true));
            }
        } else {
            let hint = if tasks.rows.len() == 1 {
                "Enter 跳转"
            } else {
                "↑ ↓ 选择    Enter 跳转"
            };
            c.text(footer, hint, 12, p.muted);
        }
    }

    fn find(&mut self, e: &Editor) {
        let l = &self.app.layout;
        let w = 378_f32.min(l.width - l.side - 20.);
        let r = rect(l.width - w - 13., HEADER + 10., w, 46.);
        self.panel(r, 8.);
        self.hit(r, A::Block);
        let input = r.at(8., 7., w - 112., 32.);
        self.c.rounded(input, 6., self.p.bg);
        self.c.outline(
            input,
            6.,
            if !e.matched && !e.text.value.is_empty() {
                self.p.ui[1]
            } else {
                self.p.accent_on(self.p.bg)
            },
            self.c.pixel,
        );
        self.hit(input, A::Text);
        self.text_field(input.inset(10., 0.), e, "查找终端输出");
        self.button(r.at(w - 98., 8., 29., 30.), I::Up, A::NextMatch(false));
        self.button(r.at(w - 67., 8., 29., 30.), I::Down, A::NextMatch(true));
        self.button(r.at(w - 36., 8., 29., 30.), I::Close, A::Dismiss);
    }

    fn editor(&mut self, e: &Editor) {
        let title = match e.field {
            Field::NewGroup | Field::MoveNew(_) => "新建分组",
            Field::RenameTab(_) => "重命名标签",
            Field::RenameGroup(_) => "重命名分组",
            _ => return,
        };
        let r = self.modal(408., 181., title);
        let field = r.at(24., 59., 360., 40.);
        self.c.rounded(field, 7., self.p.bg);
        self.c.outline(field, 7., self.p.accent_on(self.p.bg), 1.);
        self.hit(field, A::Text);
        let create = matches!(e.field, Field::NewGroup | Field::MoveNew(_));
        self.text_field(
            field.inset(11., 0.),
            e,
            if create { "分组名称" } else { "名称" },
        );
        self.labeled(r.at(194., 122., 90., 35.), "取消", A::Cancel, false);
        self.labeled(
            r.at(294., 122., 90., 35.),
            if create { "创建" } else { "保存" },
            A::Submit,
            true,
        );
    }

    pub(super) fn text_field(&mut self, r: Rect, e: &Editor, placeholder: &str) {
        let (c, p) = (self.c, self.p);
        let text = &e.text;
        let value = &text.value;
        let before = c.measure(&value[..text.caret], 14);
        let anchor = if text.anchor == text.caret {
            before
        } else {
            c.measure(&value[..text.anchor], 14)
        };
        let scroll = (before - r.w + 4.).max(0.);
        let x = r.x - scroll;
        c.clip(r);
        if before != anchor {
            c.fill(
                rect(
                    x + before.min(anchor),
                    r.mid().y - 10.,
                    (before - anchor).abs(),
                    20.,
                ),
                p.selection(),
            );
        }
        if value.is_empty() {
            c.text(r, placeholder, 14, p.muted);
        } else {
            c.text(rect(x, r.y, 32768., r.h), value, 14, p.fg);
        }
        c.fill(
            rect(x + before, r.mid().y - 9., 1.5, 18.),
            p.accent_on(p.bg),
        );
        c.unclip();
        self.scene.text_origin = x;
        self.scene.caret = Some((pt(x + before, r.mid().y + 10.), 20.));
    }
}
