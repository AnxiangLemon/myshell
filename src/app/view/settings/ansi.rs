//! Each ANSI slot controls both a foreground and its matching background.
//! See how the same colors interact before committing the palette.
use super::*;

pub(super) fn sgr(i: u8) -> u8 {
    if i < 8 { 30 + i } else { 90 + i - 8 }
}

impl View<'_> {
    pub(super) fn ansi_settings(&mut self, area: Rect) {
        let (c, p) = (self.c, self.p);
        let header = area.at(0., 0., area.w, 61.);
        c.strong(header.at(0., 8., area.w - 158., 24.), p.name, 15, p.fg);
        c.text(
            header.at(0., 32., area.w - 158., 20.),
            "点击色块修改当前主题的终端颜色",
            12,
            p.muted,
        );
        self.link(
            header.at(area.w - 115., 12., 115., 36.),
            I::Refresh,
            "恢复色板",
            A::ResetAnsi,
        );

        let row = (area.h - 61. - 166.) / 2.;
        let label = 73.;
        let step = (area.w - label + 9.) / 8.;
        let defaults = self.app.current_theme().palette();
        for (j, name) in ["常规", "高亮"].into_iter().enumerate() {
            let r = area.at(0., 61. + j as f32 * row, area.w, row);
            let height = (row - 32.).min(68.);
            let top = (row - height - 21.) / 2.;
            c.strong(
                r.at(0., top + height / 2. - 21., label, 22.),
                name,
                14,
                p.fg,
            );
            c.text(
                r.at(0., top + height / 2. + 1., label, 20.),
                if j == 0 { "30–37" } else { "90–97" },
                12,
                p.muted,
            );
            for col in 0..8 {
                let index = j * 8 + col;
                let role = Role::Ansi(index as u8);
                let color = p.ansi[index];
                let cell = r.at(label + col as f32 * step, top, step - 9., height + 22.);
                let over = self.hit(cell, A::Edit(Field::Color(role)));
                let fill = cell.at(0., 0., cell.w, height);
                c.rounded(fill, 7., color);
                c.outline(fill, 7., mix(color, p.fg, 18), c.pixel);
                let text = legible(p.paper, color, 4.5);
                c.center(fill, role.label(), 13, text);
                if defaults.ansi[index] != color {
                    c.dot(pt(fill.right() - 7., fill.y + 7.), 2., text);
                }
                if over {
                    c.outline(fill.inset(-2., -2.), 9., p.accent_on(p.panel), 1.5);
                }
                let code = format!("#{color:06X}");
                let width = c.mono_width(12) * 7.;
                c.monospace(
                    cell.at((cell.w - width) * 0.5, height + 1., width + 2., 21.),
                    &code,
                    12,
                    if over { p.fg } else { p.muted },
                );
            }
        }

        let bottom = area.at(0., area.h - 161., area.w, 161.);
        self.rule(bottom);
        self.caption(
            bottom.at(0., 2., area.w - 300., 56.),
            "输出预览",
            "下方显示 SGR 代码和文字对比度",
        );
        self.contrast_switch(bottom.at(area.w - 283., 13., 283., 35.));
        self.ansi_examples(bottom.at(0., 62., area.w, 88.));
    }

    fn ansi_examples(&self, r: Rect) {
        let (c, p) = (self.c, self.p);
        let overrides = Colors::default();
        let mut colors = CellColors::new(&p, &overrides, false);
        c.rounded(r, 9., p.paper);
        let rule = mix(p.paper, p.muted, 32);
        c.outline(r, 9., rule, c.pixel);
        let w = r.w / 4.;
        let hint = legible(p.muted, p.paper, 4.5);
        let background = Ansi::Named(NamedColor::Background);
        for (i, (label, text, code, fg, bg, flags)) in [
            (
                "WSL 目录",
                "build/",
                "34;42",
                Ansi::Indexed(4),
                Ansi::Indexed(2),
                Flags::empty(),
            ),
            (
                "PowerShell 目录",
                "Modules",
                "44;1",
                Ansi::Named(NamedColor::Foreground),
                Ansi::Indexed(4),
                Flags::BOLD,
            ),
            (
                "Git 新增",
                "+ added",
                "32",
                Ansi::Indexed(2),
                background,
                Flags::empty(),
            ),
            (
                "Git 删除",
                "- removed",
                "31",
                Ansi::Indexed(1),
                background,
                Flags::empty(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let col = r.at(i as f32 * w, 0., w, r.h);
            if i > 0 {
                c.vertical(col.x, col.y + 14., r.h - 28., rule);
            }
            c.center(col.at(0., 7., w, 21.), label, 12, hint);
            let pair = colors.resolve(fg, bg, flags, 'A');
            let sample = col.center(c.mono_width(14) * text.len() as f32, 22.);
            if pair.bg != p.paper {
                c.fill(sample, pair.bg);
            }
            c.styled_mono(
                sample.at(0., 0., sample.w + 1., sample.h),
                text,
                14,
                pair.fg,
                flags.contains(Flags::BOLD),
            );
            let info = format!("{code}  ·  {:.2}∶1", contrast(pair.fg, pair.bg));
            c.center(col.at(0., 60., w, 20.), &info, 12, hint);
        }
    }
}
