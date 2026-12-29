//! Coordinates are device-independent pixels. Snap the terminal cell size to
//! physical pixels so scrolling never shifts a glyph by a fractional pixel.
use crate::terminal::Size;
use crate::workspace::{Axis, Id, MIN_SIDEBAR_WIDTH, Node, Workspace};

pub const HEADER: f32 = 34.;
pub const FOOTER: f32 = 24.;
pub const SIDE_FOOTER: f32 = FOOTER;
pub const LIST_TOP: f32 = HEADER + 6.;
pub const WINDOW_BUTTONS: f32 = 3. * 46.;
pub const RESIZE_BORDER: f32 = 5.;

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

pub const fn pt(x: f32, y: f32) -> Pt {
    Pt { x, y }
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn mid(self) -> Pt {
        pt(self.x + self.w / 2., self.y + self.h / 2.)
    }
    pub fn contains(self, p: Pt) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }
    pub fn inset(self, x: f32, y: f32) -> Self {
        rect(
            self.x + x,
            self.y + y,
            (self.w - 2. * x).max(0.),
            (self.h - 2. * y).max(0.),
        )
    }
    pub fn intersect(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        rect(
            x,
            y,
            (self.right().min(other.right()) - x).max(0.),
            (self.bottom().min(other.bottom()) - y).max(0.),
        )
    }
    pub fn center(self, w: f32, h: f32) -> Self {
        let c = self.mid();
        rect(c.x - w / 2., c.y - h / 2., w, h)
    }
    pub fn at(self, x: f32, y: f32, w: f32, h: f32) -> Self {
        rect(self.x + x, self.y + y, w, h)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaneRect {
    pub id: Id,
    pub bounds: Rect,
    pub grid: Rect,
    pub size: Size,
    pub cell: Pt,
}

impl PaneRect {
    pub fn point(self, p: Pt) -> (usize, usize, bool) {
        let x = ((p.x - self.grid.x) / self.cell.x).max(0.);
        let y = ((p.y - self.grid.y) / self.cell.y).max(0.);
        (
            (x as usize).min(self.size.cols as usize - 1),
            (y as usize).min(self.size.rows as usize - 1),
            x.fract() >= 0.5,
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Divider {
    pub id: Id,
    pub axis: Axis,
    pub parent: Rect,
    pub line: Rect,
}

impl Divider {
    pub fn ratio(self, p: Pt) -> f32 {
        let (pos, len, min) = match self.axis {
            Axis::Right => (p.x - self.parent.x, self.parent.w, 130.),
            Axis::Down => (p.y - self.parent.y, self.parent.h, 85.),
        };
        let edge = (min / len.max(1.)).clamp(0.08, 0.48);
        (pos / len.max(1.)).clamp(edge, 1. - edge)
    }
}

#[derive(Default, Debug)]
pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub side: f32,
    pub panes: Vec<PaneRect>,
    pub dividers: Vec<Divider>,
}

impl Layout {
    pub fn sidebar_width(ws: &Workspace, width: f32) -> f32 {
        ws.settings
            .sidebar_width
            .min((width - 390.).max(MIN_SIDEBAR_WIDTH))
    }

    pub fn new(ws: &Workspace, width: f32, height: f32, scale: f32, font_width: f32) -> Self {
        let side = if ws.settings.sidebar {
            Self::sidebar_width(ws, width)
        } else {
            0.
        };
        let mut layout = Self {
            width,
            height,
            scale,
            side,
            ..Self::default()
        };
        // A compact terminal cell is about 1.86 times as tall as it is wide.
        // Round half a row so both halves align to pixels, with room for CJK.
        let width_px = (font_width * scale).round().max(1.);
        let min_half = (ws.settings.font_size as f32 * scale / 2.).floor() + 1.;
        let half_px = (width_px * 1.86 / 2.).round().max(min_half);
        let cell = pt(width_px / scale, 2. * half_px / scale);
        let root = &ws.current().root;
        let body = rect(
            side,
            HEADER,
            (width - side).max(0.),
            (height - HEADER - FOOTER).max(0.),
        );
        layout.divide(root, body, cell, !matches!(root, Node::Leaf(_)));
        layout
    }

    pub fn screen(&self) -> Rect {
        rect(0., 0., self.width, self.height)
    }

    pub fn list(&self) -> Rect {
        rect(
            0.,
            LIST_TOP,
            self.side,
            self.height - LIST_TOP - SIDE_FOOTER,
        )
    }

    pub fn pane(&self, id: Id) -> Option<PaneRect> {
        self.panes.iter().find(|p| p.id == id).copied()
    }

    fn divide(&mut self, node: &Node, area: Rect, cell: Pt, split: bool) {
        let snap = |x: f32| (x * self.scale).round() / self.scale;
        match node {
            Node::Leaf(pane) => {
                let (pad_x, pad_y): (f32, f32) = if split { (9., 6.) } else { (12., 8.) };
                let padded = area.inset(pad_x.min(area.w * 0.1), pad_y.min(area.h * 0.1));
                let cols = (padded.w / cell.x).floor().clamp(2., 2048.) as u16;
                let rows = (padded.h / cell.y).floor().clamp(1., 1024.) as u16;
                let grid = rect(
                    snap(padded.x),
                    snap(padded.y),
                    cols as f32 * cell.x,
                    rows as f32 * cell.y,
                );
                let size = Size {
                    cols,
                    rows,
                    cell_width: (cell.x * self.scale).round() as u16,
                    cell_height: (cell.y * self.scale).round() as u16,
                };
                self.panes.push(PaneRect {
                    id: pane.id,
                    bounds: area,
                    grid,
                    cell,
                    size,
                });
            }
            Node::Split {
                id,
                first,
                second,
                axis,
                ratio,
            } => {
                let (a, b, line) = match axis {
                    Axis::Right => {
                        let x = snap(area.x + area.w * ratio);
                        (
                            rect(area.x, area.y, (x - area.x).max(0.), area.h),
                            rect(x, area.y, (area.right() - x).max(0.), area.h),
                            rect(x - 3., area.y, 6., area.h),
                        )
                    }
                    Axis::Down => {
                        let y = snap(area.y + area.h * ratio);
                        (
                            rect(area.x, area.y, area.w, (y - area.y).max(0.)),
                            rect(area.x, y, area.w, (area.bottom() - y).max(0.)),
                            rect(area.x, y - 3., area.w, 6.),
                        )
                    }
                };
                self.dividers.push(Divider {
                    id: *id,
                    axis: *axis,
                    parent: area,
                    line,
                });
                self.divide(first, a, cell, true);
                self.divide(second, b, cell, true);
            }
        }
    }
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
