use super::*;
use crate::about::{self, ProjectLink};
use crate::mark;

impl View<'_> {
    pub(super) fn about(&mut self, r: Rect) {
        let (c, p) = (self.c, self.p);
        let header = (r.h * 0.25).clamp(90., 112.);
        let top = r.at(0., 0., r.w, header);
        let logo = top.at(0., (header - 56.) / 2., 56., 56.);
        c.rounded(logo, 14., mark::SURFACE);
        c.outline(logo, 14., mark::RIM, 1.25);
        c.icon(logo, I::Logo, 36., mark::CHEVRON);

        let name = top.at(72., header / 2. - 29., 106., 34.);
        c.strong(name, "MyShell", 24, p.fg);
        let badge = name.at(104., 7., c.measure(about::VERSION, 13).ceil() + 20., 23.);
        let fill = mix(p.panel, p.accent_on(p.panel), 12);
        c.rounded(badge, 6., fill);
        c.center(badge, about::VERSION, 13, p.accent_on(fill));
        c.text(
            top.at(73., header / 2. + 5., r.w - 228., 23.),
            &format!("{}  ·  {}", about::PLATFORM, self.app.rendering_label()),
            13,
            p.muted,
        );

        let copy = top.at(r.w - 134., (header - 36.) / 2., 134., 36.);
        let hover = self.hit(copy, A::CopyVersion);
        let surface = if hover { p.hover() } else { p.panel };
        let ink = if hover { p.accent_on(surface) } else { p.fg };
        c.rounded(copy, 7., surface);
        c.outline(copy, 7., if hover { ink } else { p.border }, c.pixel);
        c.icon(copy.at(12., 0., 19., copy.h), I::Copy, 16., ink);
        c.center(
            copy.at(34., 0., copy.w - 44., copy.h),
            "复制版本信息",
            13,
            ink,
        );

        let height = (r.h - header) / ProjectLink::ALL.len() as f32;
        for (index, link) in ProjectLink::ALL.into_iter().enumerate() {
            let (icon, title, detail) = match link {
                ProjectLink::Repository => (
                    I::Branch,
                    "GitHub 仓库",
                    about::REPOSITORY.trim_start_matches("https://"),
                ),
                ProjectLink::Guide => (I::Book, "使用指南", "工作区管理、终端设置和常用快捷键"),
                ProjectLink::Issues => (
                    I::Message,
                    "问题反馈",
                    "在 GitHub Issues 中报告问题或提出建议",
                ),
                ProjectLink::License => (I::Document, "开源许可", about::LICENSE),
            };
            let row = r.at(0., header + height * index as f32, r.w, height);
            self.rule(row);
            let area = row.inset(0., 4.);
            let hover = self.hit(area, A::Project(link));
            let focused = self.app.about_focus == Some(A::Project(link));
            if hover {
                c.rounded(area, 7., p.hover());
            }
            let ink = if hover || focused {
                p.accent_on(if hover { p.hover() } else { p.panel })
            } else {
                p.muted
            };
            c.icon(row.at(4., 0., 28., row.h), icon, 20., ink);
            self.caption(row.at(46., 0., row.w - 90., row.h), title, detail);
            c.icon(row.at(row.w - 32., 0., 24., row.h), I::External, 16., ink);
        }
    }
}
