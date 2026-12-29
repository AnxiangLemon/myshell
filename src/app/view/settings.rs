use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color as Ansi, NamedColor};

use super::*;
use crate::cell_colors::CellColors;
use crate::theme::{Contrast, Mode, Role, contrast};
use crate::workspace::{FONTS, MAX_OPACITY, MIN_OPACITY};

mod about;
mod ansi;

impl View<'_> {
    pub(super) fn settings(&mut self) {
        let (app, c, p) = (self.app, self.c, self.p);
        let screen = app.layout.screen();
        let r = self.modal(
            (screen.w - 36.).min(744.),
            (screen.h - 28.).min(568.),
            "设置",
        );
        let line = mix(p.panel, p.fg, 12);
        c.horizontal(r.x, r.y + 55., r.w, line);
        c.vertical(r.x + 83., r.y + 17., 19., line);
        let mut x = 99.;
        for page in Page::ALL {
            let (name, icon, width) = match page {
                Page::Appearance => ("外观", I::Palette, 78.),
                Page::Ansi => ("ANSI 色板", I::Swatches, 112.),
                Page::Terminal => ("终端与工作区", I::Terminal, 132.),
                Page::About => ("关于", I::Info, 78.),
            };
            let a = r.at(x, 7., width, 39.);
            let hover = self.hit(a, A::Page(page));
            let selected = app.page == page;
            let ink = if selected || hover { p.fg } else { p.muted };
            if hover {
                c.rounded(a, 7., mix(p.panel, p.fg, 6));
            }
            if selected {
                c.rounded(
                    r.at(x + 7., 53., width - 14., 2.5),
                    1.,
                    p.accent_on(p.panel),
                );
            }
            c.icon(a.at(9., 0., 20., a.h), icon, 16., ink);
            c.strong(a.at(35., 0., a.w - 36., a.h), name, 14, ink);
            x += width + 7.;
        }
        let content = r.at(24., 56., r.w - 48., r.h - 112.);
        match app.page {
            Page::Appearance => self.appearance(content),
            Page::Ansi => self.ansi_settings(content),
            Page::Terminal => self.terminal_options(content),
            Page::About => self.about(content),
        }
        c.horizontal(r.x, r.bottom() - 56., r.w, line);
        let footer = r.at(24., r.h - 56., r.w - 48., 56.);
        let (icon, hint) = if app.page == Page::About {
            (I::External, "左键打开链接  ·  右键复制地址")
        } else {
            (I::Check, "更改自动保存")
        };
        c.icon(footer.at(0., 0., 17., 56.), icon, 15., p.accent_on(p.panel));
        c.text(footer.at(24., 0., footer.w - 122., 56.), hint, 12, p.muted);
        self.labeled(
            footer.at(footer.w - 82., 11., 82., 34.),
            "完成",
            A::Dismiss,
            true,
        );
        if app.page == Page::About
            && !app.help
            && app.confirm.is_none()
            && let Some(action) = app.about_focus
            && let Some(area) = self.scene.locate(action)
        {
            c.outline(area.inset(-2., -2.), 8., p.accent_on(p.panel), 1.5);
        }
    }

    fn caption(&self, row: Rect, title: &str, hint: &str) {
        let (p, c) = (self.p, self.c);
        c.strong(row.at(0., row.h / 2. - 22., row.w, 23.), title, 14, p.fg);
        c.text(row.at(0., row.h / 2. + 2., row.w, 21.), hint, 12, p.muted);
    }

    fn rule(&self, r: Rect) {
        self.c
            .horizontal(r.x, r.y, r.w, mix(self.p.panel, self.p.fg, 10));
    }

    fn appearance(&mut self, r: Rect) {
        let (p, c, s) = (self.p, self.c, &self.app.ws.settings);
        let hero = (r.h - 330.).clamp(112., 130.);
        let gap = 22.;
        let width = (r.w * 0.46).floor();
        let preview = r
            .at(width + gap, 0., r.w - width - gap, hero)
            .inset(0., 15.);
        self.mode_cards(r.at(0., 0., width, hero).inset(0., 13.));
        self.sample(preview);

        let row = (r.h - hero) / 5.16;
        let controls = (r.w * 0.56).max(350.);
        let right = r.w - controls;
        let a = r.at(0., hero, r.w, row);
        self.rule(a);
        self.caption(
            a.at(0., 0., right - 12., row),
            "主题预设",
            "分别记住浅色和深色主题",
        );
        let selector = a.at(right, (row - 36.) / 2., controls, 36.);
        let over = self.hit(selector, A::Open(List::Themes(self.app.palette.light)));
        c.rounded(selector, 8., p.bg);
        c.outline(
            selector,
            8.,
            if over { p.accent_on(p.bg) } else { p.border },
            c.pixel,
        );
        self.preset_label(selector.at(6., 0., selector.w - 40., 36.), p, p.fg);
        c.icon(
            selector.at(selector.w - 32., 0., 26., 36.),
            I::Down,
            15.,
            p.muted,
        );

        let b = r.at(0., hero + row, r.w, row * 1.16);
        self.rule(b);
        c.strong(
            b.at(0., b.h / 2. - 24., right - 12., 24.),
            "自定义配色",
            14,
            p.fg,
        );
        let restore = b.at(-5., b.h / 2., 105., 26.);
        let over = self.hit(restore, A::ResetColors);
        let ink = if over { p.accent_on(p.panel) } else { p.muted };
        c.icon(restore.at(2., 0., 19., 26.), I::Refresh, 13., ink);
        c.text(restore.at(24., 0., 81., 26.), "恢复预设", 12, ink);
        let step = (controls + 10.) / 3.;
        for (i, role) in Role::BASIC.into_iter().enumerate() {
            let col = b.at(right + i as f32 * step, b.h / 2. - 27., step - 10., 54.);
            c.text(col.at(2., 0., col.w - 4., 19.), role.label(), 12, p.muted);
            let field = col.at(0., 22., col.w, 32.);
            let over = self.hit(field, A::Edit(Field::Color(role)));
            c.rounded(field, 7., p.bg);
            c.outline(
                field,
                7.,
                if over { p.accent_on(p.bg) } else { p.border },
                c.pixel,
            );
            let color = p.value(role);
            let pos = pt(field.x + 17., field.mid().y);
            c.dot(pos, 7., color);
            c.circle(pos, 7., mix(color, p.fg, 28), c.pixel);
            c.monospace(
                field.at(31., 0., field.w - 32., 32.),
                &format!("#{color:06X}"),
                13,
                p.fg,
            );
        }

        let d = r.at(0., b.bottom() - r.y, r.w, row);
        self.rule(d);
        self.caption(
            d.at(0., 0., right - 8., row),
            "文字对比度",
            match s.appearance.contrast {
                Contrast::Original => "按程序输出的颜色显示",
                Contrast::Smart => "修正难读的配色，目标 4.5∶1",
                Contrast::Strong => "强化文字与背景的区分，目标 7∶1",
            },
        );
        self.contrast_switch(d.at(right, (row - 35.) / 2., controls, 35.));

        let font = r.at(0., r.h - 2. * row, r.w, row);
        self.rule(font);
        self.caption(
            font.at(0., 0., right - 8., row),
            "终端字体",
            "按住 Ctrl 滚动鼠标调整字号",
        );
        self.dropdown(
            font.at(right, (row - 34.) / 2., controls - 136., 34.),
            FONTS[c.font_index()],
            A::Open(List::Font),
        );
        let size = font.at(r.w - 126., (row - 34.) / 2., 126., 34.);
        c.rounded(size, 7., p.bg);
        c.outline(size, 7., p.border, c.pixel);
        self.button(size.at(2., 2., 30., 30.), I::Minus, A::FontSize(-1));
        self.button(size.at(94., 2., 30., 30.), I::Add, A::FontSize(1));
        c.center(
            size.at(32., 0., 62., 34.),
            &s.font_size.to_string(),
            14,
            p.fg,
        );
        self.wallpaper_controls(r.at(0., r.h - row, r.w, row), right);
    }

    fn wallpaper_controls(&mut self, r: Rect, right: f32) {
        let (app, c, p) = (self.app, self.c, self.p);
        let s = &app.ws.settings;
        let path = std::path::Path::new(&s.background_image);
        let loading = app.loading_wallpaper.is_some();
        let configured = !s.background_image.is_empty();
        let hint = if loading {
            "正在加载图片…"
        } else if configured && !c.has_wallpaper() {
            "无法显示图片，请重新选择"
        } else if configured {
            path.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("本地图片")
        } else {
            "支持本地 PNG、JPEG 和 BMP"
        };
        self.rule(r);
        self.caption(r.at(0., 0., right - 10., r.h), "背景图片", hint);
        let bar = r.at(right, (r.h - 34.) / 2., r.w - right, 34.);
        let choose = bar.at(0., 0., bar.w - 218., bar.h);
        let over = self.hit(choose, A::Pick(Pick::Wallpaper));
        c.rounded(choose, 7., if over { p.hover() } else { p.bg });
        c.outline(
            choose,
            7.,
            if over { p.accent_on(p.bg) } else { p.border },
            c.pixel,
        );
        c.icon(choose.at(9., 0., 16., bar.h), I::Folder, 16., p.muted);
        c.text(
            choose.at(33., 0., choose.w - 36., bar.h),
            if configured {
                "更换图片…"
            } else {
                "选择图片…"
            },
            13,
            p.fg,
        );
        if !configured && !loading {
            return;
        }
        let remove = bar.at(choose.w + 8., 0., 62., bar.h);
        if self.hit(remove, A::ClearWallpaper) {
            c.rounded(remove, 6., p.hover());
        }
        c.center(remove, "移除", 13, p.muted);
        let opacity = bar.at(bar.w - 126., 0., 126., bar.h);
        c.rounded(opacity, 7., p.bg);
        c.outline(opacity, 7., p.border, c.pixel);
        let value = s.background_opacity;
        for (x, icon, delta, enabled) in [
            (2., I::Minus, -5, value > MIN_OPACITY),
            (94., I::Add, 5, value < MAX_OPACITY),
        ] {
            let button = opacity.at(x, 2., 30., 30.);
            if enabled {
                self.button(button, icon, A::WallpaperOpacity(delta));
            } else {
                c.icon(button, icon, 18., mix(p.bg, p.muted, 40));
            }
        }
        c.center(
            opacity.at(32., 0., 62., 34.),
            &format!("{value}%"),
            14,
            p.fg,
        );
    }

    fn contrast_switch(&mut self, r: Rect) {
        let (p, c) = (self.p, self.c);
        c.rounded(r, 8., p.bg);
        c.outline(r, 8., p.border, c.pixel);
        let sw = (r.w - 6.) / 3.;
        for (i, (mode, title)) in [
            (Contrast::Original, "原色"),
            (Contrast::Smart, "智能"),
            (Contrast::Strong, "增强"),
        ]
        .into_iter()
        .enumerate()
        {
            let part = r.at(3. + i as f32 * sw, 3., sw, r.h - 6.);
            self.segment(part, title, p.contrast == mode, A::Contrast(mode));
        }
    }

    fn segment(&mut self, r: Rect, name: &str, selected: bool, action: A) {
        let (p, c) = (self.p, self.c);
        let over = self.hit(r, action);
        let fill = if selected {
            mix(p.panel, p.accent_on(p.panel), 13)
        } else {
            mix(p.bg, p.fg, 6)
        };
        if selected || over {
            c.rounded(r, 6., fill);
        }
        c.center(
            r,
            name,
            13,
            if selected {
                p.accent_on(fill)
            } else if over {
                p.fg
            } else {
                p.muted
            },
        );
    }

    fn mode_cards(&mut self, r: Rect) {
        let (app, c, p) = (self.app, self.c, self.p);
        let a = &app.ws.settings.appearance;
        let night = a.palette(a.for_light(false));
        let day = a.palette(a.for_light(true));
        let width = (r.w - 16.) / 3.;
        for (i, (mode, name)) in [
            (Mode::System, "跟随系统"),
            (Mode::Light, "浅色"),
            (Mode::Dark, "深色"),
        ]
        .into_iter()
        .enumerate()
        {
            let col = r.at((width + 8.) * i as f32, 0., width, r.h);
            let over = self.hit(col, A::Mode(mode));
            let card = col.at(1., 2., col.w - 2., col.h - 30.);
            let selected = a.mode() == mode;
            if mode == Mode::System {
                let left = card.at(0., 0., card.w / 2., card.h);
                let right = card.at(card.w / 2., 0., card.w / 2., card.h);
                for (clip, theme) in [(left, day), (right, night)] {
                    c.clip(clip);
                    self.miniature(card, theme);
                    c.unclip();
                }
            } else {
                self.miniature(card, if mode == Mode::Dark { night } else { day });
            }
            c.outline(
                card,
                8.,
                if selected {
                    p.accent_on(p.panel)
                } else if over {
                    p.muted
                } else {
                    mix(p.panel, p.fg, 22)
                },
                if selected { 2. } else { 1. },
            );
            c.center(
                col.at(0., col.h - 22., col.w, 22.),
                name,
                13,
                if selected { p.accent_on(p.panel) } else { p.fg },
            );
        }
    }

    fn miniature(&self, card: Rect, p: Palette) {
        let c = self.c;
        c.rounded(card, 8., mix(p.side, p.fg, 9));
        let area = card.inset(8., (card.h * 0.16).floor());
        c.rounded(area, 4., p.paper);
        let w = (area.w * 0.25).round();
        c.rounded(area.at(0., 0., w, area.h), 3., p.side);
        c.fill(area.at(w - 4., 0., 4., area.h), p.side);
        c.vertical(area.x + w, area.y, area.h, p.border);
        c.rounded(area.at(3., 5., w - 6., 5.), 1.5, p.accent);
        for i in 0..2 {
            c.rounded(
                area.at(3., 14. + (i * 6) as f32, w - 6., 2.5),
                1.,
                mix(p.side, p.muted, 52),
            );
        }
        let available = area.w - w - 10.;
        let line = (area.h / 6.).min(8.);
        for (i, (length, ink)) in [
            (0.64, p.ink),
            (0.86, p.ansi[4]),
            (0.52, p.ink),
            (0.7, p.ansi[2]),
        ]
        .into_iter()
        .enumerate()
        {
            let y = area.h / 2. + (i as f32 - 1.5) * line;
            c.rounded(
                area.at(w + 5., y, available * length, 2.5),
                1.,
                mix(p.paper, ink, 73),
            );
        }
    }

    /// SGR examples run through the same resolver as a live terminal. No
    /// process is launched and the current user's scrollback is never sampled.
    fn sample(&self, r: Rect) {
        let (p, c) = (self.p, self.c);
        let overrides = Colors::default();
        let mut palette = CellColors::new(&p, &overrides, false);
        c.rounded(r, 9., p.paper);
        c.draw_wallpaper(
            r.inset(3., 3.),
            f32::from(self.app.ws.settings.background_opacity) / 100.,
        );
        c.outline(r, 9., mix(p.paper, p.muted, 32), c.pixel);
        c.clip(r.inset(6., 4.));
        let size = if r.w < 310. { 12 } else { 13 };
        let cell = c.mono_width(size);
        let h = ((r.h - 12.) / 4.).clamp(16., 22.);
        let top = r.mid().y - 2. * h;
        let mut x = 0.;
        let mut line = 0;
        let mut token = |row: usize, s: &str, fg: u8, bg: Option<u8>| {
            if line != row {
                x = 0.;
                line = row;
            }
            let named = |i: u8| {
                if i == 255 {
                    Ansi::Named(NamedColor::Foreground)
                } else {
                    Ansi::Indexed(i)
                }
            };
            let fill = bg.map_or(Ansi::Named(NamedColor::Background), Ansi::Indexed);
            let pair = palette.resolve(named(fg), fill, Flags::empty(), 'A');
            let w = cell * s.chars().count() as f32;
            let slot = rect(r.x + 15. + x, top + row as f32 * h, w, h);
            if pair.bg != p.paper {
                c.fill(slot, pair.bg);
            }
            c.monospace(slot.at(0., 0., w + 1., h), s, size, pair.fg);
            x += w;
        };
        token(0, "~/project ", 6, None);
        token(0, "main ", 13, None);
        token(0, "> ", 2, None);
        token(0, "ls --color", 255, None);
        token(1, "src/  ", 4, None);
        token(1, "build/", 4, Some(2));
        token(1, "  README.md", 255, None);
        token(2, "+ added   ", 2, None);
        token(2, "- removed   ", 1, None);
        token(2, "! warn", 3, None);
        token(3, "> ", 2, None);
        c.fill(
            rect(r.x + 15. + 2. * cell, top + 3. * h + 2., 1.6, h - 4.),
            palette.cursor,
        );
        c.unclip();
    }

    fn terminal_options(&mut self, r: Rect) {
        let (app, c, p) = (self.app, self.c, self.p);
        let s = &app.ws.settings;
        let options = [
            ("默认 Shell", "用于新建的终端标签"),
            ("新建终端目录", "分屏优先使用当前工作目录"),
            ("滚动历史", "每个分屏的行数，调低会丢弃较早的输出"),
            ("后台历史总预算", "按单元格估算，超出时截短后台历史"),
            ("界面绘制", "软件绘制可节省内存，频繁刷新时更占 CPU"),
            ("工作区", "重启时恢复布局，切到标签时启动 Shell"),
            ("快捷键", "查看标签管理、分屏与复制粘贴的快捷键"),
        ];
        let row = r.h / options.len() as f32;
        let w = (r.w * 0.49).min(346.);
        for (i, (label, hint)) in options.into_iter().enumerate() {
            let item = r.at(0., i as f32 * row, r.w, row);
            if i != 0 {
                self.rule(item);
            }
            self.caption(item.at(0., 0., item.w - w - 10., row), label, hint);
            let field = item.at(r.w - w, (row - 36.) / 2., w, 36.);
            match i {
                0 => self.dropdown(
                    field,
                    &s.shell.label(),
                    A::Open(List::Shells(Choice::Default)),
                ),
                1 => {
                    let folder = field.at(
                        0.,
                        0.,
                        if s.directory.is_empty() { w } else { w - 38. },
                        36.,
                    );
                    let over = self.hit(folder, A::Pick(Pick::DefaultFolder));
                    c.rounded(folder, 7., p.bg);
                    c.outline(
                        folder,
                        7.,
                        if over { p.accent_on(p.bg) } else { p.border },
                        c.pixel,
                    );
                    c.icon(
                        folder.at(folder.w - 32., 0., 27., 34.),
                        I::Folder,
                        17.,
                        p.muted,
                    );
                    let path = if s.directory.is_empty() {
                        Cow::Borrowed("用户主目录")
                    } else {
                        tail(c, &s.directory, folder.w - 51., 13).0
                    };
                    c.text(folder.at(12., 0., folder.w - 49., 34.), &path, 13, p.fg);
                    if !s.directory.is_empty() {
                        self.button(field.at(w - 32., 2., 32., 32.), I::Close, A::ResetFolder);
                    }
                }
                2 => self.dropdown(
                    field,
                    &format!("{} 行", s.history_lines),
                    A::Open(List::History),
                ),
                3 => self.dropdown(
                    field,
                    &menu::background_label(s.background_mib),
                    A::Open(List::Background),
                ),
                4 if Canvas::software_forced() => {
                    c.right(field, "环境变量已启用软件绘制", 13, p.muted)
                }
                4 => {
                    c.rounded(field, 8., p.bg);
                    c.outline(field, 8., p.border, c.pixel);
                    let half = (w - 6.) / 2.;
                    for (i, label) in ["自动", "软件绘制"].into_iter().enumerate() {
                        self.segment(
                            field.at(3. + i as f32 * half, 3., half, 30.),
                            label,
                            s.software_rendering == (i == 1),
                            A::SoftwareRendering(i == 1),
                        );
                    }
                }
                5 => self.link(
                    field.at(w - 130., 0., 130., 36.),
                    I::Folder,
                    "打开数据目录",
                    A::OpenData,
                ),
                _ => self.link(
                    field.at(w - 130., 0., 130., 36.),
                    I::Help,
                    "查看快捷键",
                    A::Help,
                ),
            }
        }
    }

    fn preset_label(&self, slot: Rect, q: Palette, ink: Color) {
        let c = self.c;
        let aa = slot.at(4., (slot.h - 24.) / 2., 24., 24.);
        c.rounded(aa, 6., q.paper);
        c.outline(aa, 6., mix(q.paper, q.ink, 24), c.pixel);
        c.center(aa, "Aa", 12, q.accent_on(q.paper));
        c.text(slot.at(37., 0., slot.w - 110., slot.h), q.name, 13, ink);
        for (i, n) in [1, 3, 2, 4, 5].into_iter().enumerate() {
            c.rounded(
                slot.at(slot.w - 65. + i as f32 * 13., slot.h / 2. - 5., 10., 10.),
                3.,
                q.ansi[n],
            );
        }
    }

    pub(super) fn theme_menu(&mut self, menu: &Menu, light: bool) {
        let (app, c) = (self.app, self.c);
        // Keep the picker stable while its preview changes under the pointer.
        let preview = self.p;
        self.p = app.palette;
        let p = self.p;
        let screen = app.layout.screen();
        let count = app.theme_menu_rows().min(menu.items.len());
        self.scene.menu_capacity = count;
        let (width, height) = (308., count as f32 * 36. + 58.);
        let x = if app.settings {
            menu.anchor.x - width - 10.
        } else {
            12.
        };
        let y = if app.settings {
            menu.anchor.y - 84.
        } else {
            app.sidebar_list().bottom() - height - 8.
        };
        let r = rect(
            x.clamp(8., (screen.w - width - 8.).max(8.)),
            y.clamp(8., (screen.h - height - 8.).max(8.)),
            width,
            height,
        );
        self.hit(screen, A::CloseMenu);
        self.panel(r, 12.);
        self.hit(r, A::Block);
        for (i, label) in ["深色", "浅色"].into_iter().enumerate() {
            self.segment(
                r.at(9. + i as f32 * 146., 8., 144., 31.),
                label,
                light == (i == 1),
                A::Browse(i == 1),
            );
        }
        c.horizontal(r.x + 10., r.y + 46., r.w - 20., p.border);
        for (j, e) in menu.items.iter().enumerate().skip(menu.first).take(count) {
            let A::Theme(t) = e.action else { continue };
            let slot = r.at(7., 51. + (j - menu.first) as f32 * 36., width - 14., 35.);
            let over = self.hit(slot, e.action);
            let highlight = menu.index.map_or(over, |id| id == j);
            if highlight {
                c.rounded(slot, 7., mix(p.panel, p.fg, 8));
            }
            let q = app.ws.settings.appearance.palette(t);
            self.preset_label(slot.at(3., 0., slot.w - 35., 35.), q, p.fg);
            if e.selected {
                c.icon(
                    slot.at(slot.w - 26., 0., 19., 35.),
                    I::Check,
                    15.,
                    p.accent_on(p.panel),
                );
            }
        }
        if count < menu.items.len() {
            let unit = (height - 58.) / menu.items.len() as f32;
            c.rounded(
                r.at(
                    width - 5.,
                    51. + unit * menu.first as f32,
                    2.5,
                    unit * count as f32,
                ),
                1.,
                p.muted,
            );
        }
        self.p = preview;
    }

    pub(super) fn color_editor(&mut self, e: &Editor, role: Role) {
        let (c, p, theme) = (self.c, self.p, self.app.current_theme());
        let value = parse_hex(&e.text.value);
        let title = if let Role::Ansi(i) = role {
            format!("ANSI {i}  ·  {}", role.label())
        } else {
            role.label().to_owned()
        };
        let r = self.modal(406., 236., &title);
        let field = r.at(24., 56., 358., 39.);
        c.rounded(field, 7., p.bg);
        c.outline(
            field,
            7.,
            if value.is_some() {
                p.accent_on(p.bg)
            } else {
                p.ui[1]
            },
            1.,
        );
        let sample = field.at(10., 9., 21., 21.);
        c.rounded(sample, 5., value.unwrap_or(self.app.palette.value(role)));
        c.outline(sample, 5., p.border, c.pixel);
        self.hit(field, A::Text);
        self.text_field(field.at(41., 0., field.w - 53., 39.), e, "#RRGGBB");
        let q = theme.palette();
        let swatches = match role {
            Role::Ansi(_) => {
                let default = q.value(role);
                [
                    default,
                    mix(default, 0, 56),
                    mix(default, 0, 42),
                    mix(default, 0, 28),
                    mix(default, 0, 14),
                    mix(default, 0xffffff, 14),
                    mix(default, 0xffffff, 28),
                    mix(default, 0xffffff, 42),
                    mix(default, 0xffffff, 56),
                ]
            }
            Role::Accent => [
                q.accent, 0x539bf5, 0x8b80ef, 0xcc8df0, 0xe484ac, 0xe26859, 0xefac4f, 0x46bb8f,
                0x238985,
            ],
            Role::Ink | Role::Paper => [
                q.value(role),
                0x0d1117,
                0x18202a,
                0x292c36,
                0x454858,
                0xbfc8d7,
                0xe3e7ef,
                0xf8f5ed,
                0xffffff,
            ],
        };
        for (i, color) in swatches.into_iter().enumerate() {
            let circle = r.at(22. + 40.5 * i as f32, 104., 38., 36.);
            let over = self.hit(circle, A::Swatch(color));
            c.dot(circle.mid(), 12., color);
            c.circle(circle.mid(), 12., mix(color, p.fg, 32), c.pixel);
            if value == Some(color) || over {
                c.circle(circle.mid(), 15., p.accent_on(p.panel), 1.5);
            }
        }
        let help = match (value, role) {
            (None, _) => "输入 3 位或 6 位十六进制颜色".to_owned(),
            (Some(color), Role::Ansi(i)) => {
                let code = ansi::sgr(i);
                format!(
                    "前景 {code}  ·  背景 {}  ·  原色对比度 {:.2}∶1",
                    code + 10,
                    contrast(color, p.paper)
                )
            }
            (_, Role::Ink | Role::Paper) if contrast(p.ink, p.paper) < p.contrast.ratio() => {
                "实际文字亮度会随对比度设置调整".to_owned()
            }
            _ => "第一格为主题默认值".to_owned(),
        };
        c.text(
            r.at(24., 142., 356., 24.),
            &help,
            12,
            if value.is_some() {
                p.muted
            } else {
                legible(p.ui[1], p.panel, 4.5)
            },
        );
        self.labeled(r.at(206., 183., 82., 33.), "取消", A::Cancel, false);
        self.labeled(
            r.at(300., 183., 82., 33.),
            "应用",
            if value.is_some() { A::Submit } else { A::Block },
            value.is_some(),
        );
    }
}
