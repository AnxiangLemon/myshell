//! Small stroke icons in a common 20 × 20 view box.
use crate::canvas::Canvas;
use crate::layout::{Rect, pt, rect};
use crate::theme::Color;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Logo,
    External,
    Info,
    Branch,
    Book,
    Message,
    Document,
    Sidebar,
    Add,
    Down,
    Up,
    Next,
    Search,
    Folder,
    FolderPlus,
    More,
    Close,
    Check,
    SplitRight,
    SplitDown,
    Terminal,
    PowerShell,
    Linux,
    Bash,
    Copy,
    Paste,
    Rename,
    Move,
    Settings,
    Palette,
    Swatches,
    Minus,
    Maximize,
    Restore,
    Help,
    Refresh,
    Trash,
    Clear,
}

impl Canvas {
    pub fn icon(&self, area: Rect, icon: Icon, size: f32, tint: Color) {
        let r = area.center(size, size);
        let k = size / 20.;
        let p = |x: f32, y: f32| pt(r.x + x * k, r.y + y * k);
        let b = |x: f32, y: f32, w: f32, h: f32| rect(r.x + x * k, r.y + y * k, w * k, h * k);
        let stroke = (1.65 * k).max(1.2);
        let line = |x, y, a, d| self.line(p(x, y), p(a, d), tint, stroke);
        let outline = |x, y, w, h, r: f32| self.outline(b(x, y, w, h), r * k, tint, stroke);
        let circle = |x, y, r: f32| self.circle(p(x, y), r * k, tint, stroke);
        let dot = |x, y, r: f32| self.dot(p(x, y), r * k, tint);
        let path = |points: &[(f32, f32)]| {
            for pair in points.windows(2) {
                let ((x, y), (a, d)) = (pair[0], pair[1]);
                line(x, y, a, d);
                self.dot(p(a, d), stroke / 2., tint);
            }
        };
        // Keep the outer edges of the 10 × 10 caption symbols on device pixels.
        let thin = k.max(self.pixel);
        let snap = |v: f32| (v / self.pixel).round() * self.pixel;
        let frame = || {
            let side = snap(10. * k);
            let r = area.center(side, side);
            rect(snap(r.x), snap(r.y), side, side)
        };
        match icon {
            Icon::External => {
                path(&[(9., 4.), (4., 4.), (4., 16.), (16., 16.), (16., 11.)]);
                path(&[(11., 3.), (17., 3.), (17., 9.)]);
                line(8., 12., 17., 3.);
            }
            Icon::Info => {
                circle(10., 10., 7.9);
                dot(10., 6.1, 1.);
                path(&[(8.6, 9.2), (10., 9.2), (10., 14.)]);
                line(8.5, 14., 11.7, 14.);
            }
            Icon::Branch => {
                circle(5., 4., 2.);
                circle(5., 16., 2.);
                circle(15., 5., 2.);
                line(5., 6., 5., 14.);
                path(&[(15., 7.), (15., 8.), (13., 10.), (9., 10.), (5., 13.)]);
            }
            Icon::Book => {
                for side in [-1., 1.] {
                    let x = 10. + 8. * side;
                    let fold = 10. + 3. * side;
                    path(&[
                        (10., 5.),
                        (fold, 3.5),
                        (x, 3.5),
                        (x, 15.),
                        (fold, 15.),
                        (10., 16.5),
                    ]);
                }
                line(10., 5., 10., 16.5);
            }
            Icon::Message => {
                path(&[
                    (4., 3.),
                    (16., 3.),
                    (18., 5.),
                    (18., 13.),
                    (16., 15.),
                    (9., 15.),
                    (4., 18.),
                    (4., 15.),
                    (2., 13.),
                    (2., 5.),
                    (4., 3.),
                ]);
                for x in [6.5, 10., 13.5] {
                    dot(x, 9., 0.9);
                }
            }
            Icon::Document => {
                path(&[
                    (4., 2.),
                    (12., 2.),
                    (16., 6.),
                    (16., 18.),
                    (4., 18.),
                    (4., 2.),
                ]);
                path(&[(11.5, 2.), (11.5, 6.5), (16., 6.5)]);
                line(7., 10., 13., 10.);
                line(7., 13.5, 12., 13.5);
            }
            Icon::Logo => {
                self.line(p(3., 4.), p(9.5, 10.), tint, 2.6 * k);
                self.line(p(9.5, 10.), p(3., 16.), tint, 2.6 * k);
                dot(9.4, 10., 1.3);
                self.line(p(10.5, 15.6), p(18., 15.6), crate::mark::BAR, 2.6 * k);
            }
            Icon::Sidebar => {
                outline(1.8, 2.8, 16.4, 14.4, 2.5);
                line(7., 3., 7., 17.);
            }
            Icon::Add => {
                line(3., 10., 17., 10.);
                line(10., 3., 10., 17.);
            }
            Icon::Down => path(&[(4.5, 7.5), (10., 13.), (15.5, 7.5)]),
            Icon::Up => path(&[(4.5, 12.5), (10., 7.), (15.5, 12.5)]),
            Icon::Next => path(&[(7.5, 4.5), (13., 10.), (7.5, 15.5)]),
            Icon::Search => {
                circle(8.5, 8.5, 5.9);
                line(12.5, 12.5, 18., 18.);
            }
            Icon::Folder | Icon::FolderPlus => {
                path(&[
                    (2., 15.),
                    (2., 4.),
                    (8., 4.),
                    (10., 6.5),
                    (18., 6.5),
                    (18., 16.),
                    (2., 16.),
                    (2., 14.),
                ]);
                if icon == Icon::FolderPlus {
                    line(7.3, 11., 12.7, 11.);
                    line(10., 8.3, 10., 13.7);
                }
            }
            Icon::More => {
                dot(3.8, 10., 1.45);
                dot(10., 10., 1.45);
                dot(16.2, 10., 1.45);
            }
            Icon::Check => path(&[(3., 10.), (8., 15.), (17., 5.)]),
            Icon::SplitRight | Icon::SplitDown => {
                outline(1.5, 2.5, 17., 15., 2.);
                if icon == Icon::SplitRight {
                    line(10., 3., 10., 17.);
                } else {
                    line(2., 10., 18., 10.);
                }
            }
            Icon::Terminal | Icon::PowerShell => {
                let skew = if icon == Icon::PowerShell { 2. } else { 0. };
                path(&[(3. + skew, 4.5), (9. + skew / 2., 10.), (3., 15.5)]);
                line(10., 15., 17., 15.);
            }
            Icon::Linux => {
                circle(10., 10., 5.);
                for (x, y) in [(10., 2.5), (3.5, 13.75), (16.5, 13.75)] {
                    dot(x, y, 2.1);
                }
            }
            Icon::Bash => {
                path(&[(8., 2.), (3., 10.), (8., 18.)]);
                path(&[(12., 2.), (17., 10.), (12., 18.)]);
            }
            Icon::Copy => {
                outline(7., 7., 11., 11., 2.);
                path(&[(4.5, 13.), (2., 13.), (2., 2.), (13., 2.), (13., 4.5)]);
            }
            Icon::Paste => {
                outline(3., 4., 14., 14., 2.);
                outline(7., 1.5, 6., 4., 1.);
                line(6.5, 10., 13.5, 10.);
                line(6.5, 13.5, 11., 13.5);
            }
            Icon::Rename => {
                path(&[
                    (3., 13.),
                    (13.5, 2.5),
                    (17.5, 6.5),
                    (7., 17.),
                    (2., 18.),
                    (3., 13.),
                ]);
                line(11., 5., 15., 9.);
            }
            Icon::Move => {
                path(&[(2., 16.), (2., 11.), (4., 8.), (8., 7.), (17., 7.)]);
                path(&[(12., 2.), (17., 7.), (12., 12.)]);
            }
            Icon::Settings => {
                circle(10., 10., 6.1);
                circle(10., 10., 2.3);
                for i in 0..8 {
                    let (y, x) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    self.line(
                        p(10. + x * 6., 10. + y * 6.),
                        p(10. + x * 8.4, 10. + y * 8.4),
                        tint,
                        k * 2.7,
                    );
                }
            }
            Icon::Swatches => {
                for (x, y) in [(2., 2.), (11., 2.), (2., 11.), (11., 11.)] {
                    outline(x, y, 6.7, 6.7, 1.6);
                }
            }
            Icon::Palette => {
                circle(10., 10., 7.7);
                for (x, y) in [(6., 10.), (9., 6.), (13.6, 8.), (12., 13.)] {
                    dot(x, y, 1.45);
                }
            }
            Icon::Minus => {
                let r = frame();
                let y = snap(area.mid().y - thin / 2.);
                self.fill(rect(r.x, y, r.w, thin), tint);
            }
            Icon::Maximize => self.outline(frame(), 0., tint, thin),
            Icon::Restore => {
                let r = frame();
                let offset = snap(2. * k);
                let side = r.w - offset;
                self.outline(r.at(0., offset, side, side), 0., tint, thin);
                // Draw only the visible edges of the rear window.
                self.fill(r.at(offset, 0., side, thin), tint);
                self.fill(r.at(r.w - thin, 0., thin, side), tint);
                self.fill(r.at(offset, 0., thin, offset), tint);
                self.fill(r.at(side, side - thin, offset, thin), tint);
            }
            Icon::Close => {
                let r = frame().inset(thin / 2., thin / 2.);
                self.line(pt(r.x, r.y), pt(r.right(), r.bottom()), tint, thin);
                self.line(pt(r.x, r.bottom()), pt(r.right(), r.y), tint, thin);
            }
            Icon::Help => {
                circle(10., 10., 8.);
                path(&[
                    (7.5, 7.5),
                    (8.5, 6.),
                    (11., 5.5),
                    (12.5, 7.),
                    (12., 9.),
                    (10., 10.),
                    (10., 11.5),
                ]);
                dot(10., 14., 1.);
            }
            Icon::Refresh => {
                path(&[
                    (3., 9.),
                    (4., 6.),
                    (7., 3.5),
                    (11., 3.),
                    (15., 5.),
                    (17., 9.),
                ]);
                path(&[(12., 9.), (17., 9.), (17., 4.)]);
                path(&[
                    (17., 11.),
                    (16., 14.),
                    (13., 16.5),
                    (9., 17.),
                    (5., 15.),
                    (3., 11.),
                ]);
                path(&[(8., 11.), (3., 11.), (3., 16.)]);
            }
            Icon::Trash => {
                path(&[(4., 5.), (5., 18.), (15., 18.), (16., 5.)]);
                line(2., 5., 18., 5.);
                line(7., 2., 13., 2.);
                line(8., 8., 8., 15.);
                line(12., 8., 12., 15.);
            }
            Icon::Clear => {
                path(&[(3., 13.), (13., 3.), (18., 8.), (8., 18.), (3., 13.)]);
                line(6., 10., 11., 15.);
                line(8., 18., 18., 18.);
            }
        }
    }
}
