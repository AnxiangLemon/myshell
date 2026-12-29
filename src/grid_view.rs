use std::cell::OnceCell;

use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color as Ansi, CursorShape, NamedColor};

use crate::canvas::{Canvas, Snapshot};
use crate::cell_colors::{CellColors, Pair};
use crate::layout::{PaneRect, Pt, RESIZE_BORDER, Rect, pt, rect};
use crate::terminal::Frame;
use crate::theme::{Palette, legible, mix};

pub struct GridView {
    pub caret: Option<Pt>,
    pub scroll: Option<ScrollBar>,
}

/// Owned by the current Canvas. A frame without a bitmap is a candidate:
/// cache it only if another paint encounters the same dense grid.
pub struct PaneImage {
    pane: PaneRect,
    palette: Palette,
    focused: bool,
    frame: Frame,
    caret: Option<Pt>,
    // A failed capture is final for this candidate. Unsupported devices
    // continue rendering directly without retrying on every WM_PAINT.
    bitmap: OnceCell<Option<Snapshot>>,
}

#[derive(PartialEq)]
pub enum ScrollVisibility {
    Hidden,
    Hint,
    Hovered,
}

#[derive(Clone, Copy, Debug)]
pub struct ScrollBar {
    pub track: Rect,
    pub thumb: Rect,
    pub history: usize,
}

impl ScrollBar {
    fn new(pane: PaneRect, history: usize, offset: usize) -> Option<Self> {
        let area = pane.bounds;
        if history == 0 || area.h <= 16. || area.w <= 12. {
            return None;
        }

        // Keep the entire drag target inside the window resize border and
        // use the pane's existing right padding so the grid doesn't reflow.
        let right = area.right() - RESIZE_BORDER;
        let width = (right - pane.grid.right()).min(12.);
        if width < 1. {
            return None;
        }
        let track = rect(right - width, area.y + 4., width, area.h - 8.);
        let rows = pane.size.rows as f32;
        let h = (track.h * rows / (rows + history as f32)).max(28_f32.min(track.h / 2.));
        let y = (track.h - h) * (1. - offset.min(history) as f32 / history as f32);
        // The whole width is grabbable, including the space beside the ink.
        let thumb = track.at(0., y, width, h);
        Some(Self {
            track,
            thumb,
            history,
        })
    }

    pub fn target(self, top: f32) -> usize {
        let travel = (self.track.h - self.thumb.h).max(1.);
        let percent = ((top - self.track.y) / travel).clamp(0., 1.);
        ((1. - percent) * self.history as f32).round() as usize
    }
}

// Font glyphs have bearings and a baseline. Block art instead needs to touch
// the cell edges. Round shared cuts once in device pixels, even at odd sizes.
fn draw_block(ch: char, r: Rect, pixel: f32, mut fill: impl FnMut(Rect)) -> bool {
    let cut =
        |size: f32, eighths: u32| ((size / pixel).round() * eighths as f32 / 8.).round() * pixel;
    match ch {
        '▀' | '▔' => fill(r.at(0., 0., r.w, cut(r.h, if ch == '▀' { 4 } else { 1 }))),
        '▁'..='█' => {
            let y = cut(r.h, '█' as u32 - ch as u32);
            fill(r.at(0., y, r.w, r.h - y));
        }
        '▉'..='▏' => fill(r.at(0., 0., cut(r.w, '▐' as u32 - ch as u32), r.h)),
        '▐' | '▕' => {
            let x = cut(r.w, if ch == '▐' { 4 } else { 7 });
            fill(r.at(x, 0., r.w - x, r.h));
        }
        '▖'..='▟' => {
            let (x, y) = (cut(r.w, 4), cut(r.h, 4));
            if matches!(ch, '▘' | '▙' | '▚' | '▛' | '▜') {
                fill(r.at(0., 0., x, y));
            }
            if matches!(ch, '▛' | '▜' | '▝' | '▞' | '▟') {
                fill(r.at(x, 0., r.w - x, y));
            }
            if matches!(ch, '▖' | '▙' | '▛' | '▞' | '▟') {
                fill(r.at(0., y, x, r.h - y));
            }
            if matches!(ch, '▗' | '▙' | '▚' | '▜' | '▟') {
                fill(r.at(x, y, r.w - x, r.h - y));
            }
        }
        _ => return false,
    }
    true
}

pub fn draw(
    c: &Canvas,
    p: Palette,
    pane: PaneRect,
    frame: Frame,
    focused: bool,
    visibility: ScrollVisibility,
    link: Option<&crate::links::Link>,
) -> GridView {
    let link = link.filter(|l| l.columns == frame.cols);
    let scroll = ScrollBar::new(pane, frame.history, frame.offset);
    let mut colors = CellColors::new(&p, &frame.colors, frame.alternate);
    let background = colors.paper;
    let mut panes = c.panes.as_ref().map(|cache| cache.borrow_mut());
    let previous = panes
        .as_ref()
        .and_then(|cache| cache.get(&pane.id))
        .filter(|old| {
            link.is_none()
                && old.pane == pane
                && old.palette == p
                && old.focused == focused
                && old.frame.same_viewport(&frame)
        });
    let caret = if let Some(old) = previous
        && let Some(Some(bitmap)) = old.bitmap.get()
    {
        c.clip(pane.bounds);
        c.blit(bitmap);
        c.unclip();
        old.caret
    } else {
        let (caret, painted) = draw_cells(c, p, pane, &frame, focused, link, &mut colors);
        // A bitmap costs four bytes per physical pixel, even if most of the
        // pane is blank. Short log lines can exceed the minimum glyph count
        // while filling only a small fraction of a wide window.
        if let Some(old) = previous {
            old.bitmap.get_or_init(|| c.capture(pane.bounds));
        } else if let Some(cache) = &mut panes {
            cache.remove(&pane.id);
            let threshold = 256.max(frame.cells.len().div_ceil(4));
            if painted >= threshold && link.is_none() {
                cache.insert(
                    pane.id,
                    PaneImage {
                        pane,
                        palette: p,
                        focused,
                        frame,
                        caret,
                        bitmap: OnceCell::new(),
                    },
                );
            }
        }
        caret
    };
    if let Some(bar) = scroll
        && visibility != ScrollVisibility::Hidden
    {
        c.clip(pane.bounds);
        let hover = visibility == ScrollVisibility::Hovered;
        let width = bar.track.w.min(if hover { 8. } else { 5. });
        let ink = legible(p.muted, background, 4.5);
        let tint = if hover { ink } else { mix(background, ink, 75) };
        c.rounded(
            bar.track.center(width, bar.track.h),
            width / 2.,
            mix(background, ink, 14),
        );
        c.rounded(bar.thumb.center(width, bar.thumb.h), width / 2., tint);
        c.unclip();
    }
    GridView { caret, scroll }
}

fn draw_cells(
    c: &Canvas,
    p: Palette,
    pane: PaneRect,
    f: &Frame,
    focused: bool,
    link: Option<&crate::links::Link>,
    colors: &mut CellColors<'_>,
) -> (Option<Pt>, usize) {
    let area = pane.bounds;
    let cell = pane.cell;
    let background = colors.paper;
    let mut caret = None;
    let mut painted = 0;
    c.clip(area);
    // An application-owned screen or OSC 11 background is always opaque.
    let wallpaper =
        c.has_wallpaper() && !f.alternate && f.colors[NamedColor::Background as usize].is_none();
    if !wallpaper && (background != p.bg || c.has_wallpaper()) {
        c.fill(area, background);
    }
    for (row, line) in f
        .cells
        .chunks(f.cols)
        .take(pane.size.rows as usize)
        .enumerate()
    {
        let y = pane.grid.y + cell.y * row as f32;
        let line = &line[..line.len().min(pane.size.cols as usize)];
        // A reflowed row can cross a physical line boundary. Keep the cursor
        // and selection on the per-cell path in either part of that row.
        let first = f.point(row, 0);
        let last = f.point(row, line.len().saturating_sub(1));
        let batch = link
            .is_none_or(|l| l.cells.end <= row * f.cols || l.cells.start >= (row + 1) * f.cols)
            && f.selection.is_none_or(|s| s.end < first || s.start > last)
            && (f.cursor.shape == CursorShape::Hidden
                || f.cursor.point < first
                || f.cursor.point > last);
        let mut next_col = 0;
        while let Some(item) = line.get(next_col) {
            let col = next_col;
            next_col += 1;
            let flags = item.flags;
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let hot = link.is_some_and(|l| l.contains(row * f.cols + col));
            let wide = flags.contains(Flags::WIDE_CHAR);
            let at = f.point(row, col);
            let selected = f
                .selection
                .is_some_and(|r| r.contains(at) || (wide && r.contains(f.point(row, col + 1))));
            let has_cursor = f.cursor.point == at && f.cursor.shape != CursorShape::Hidden;
            if !selected
                && !hot
                && !has_cursor
                && item.c == ' '
                && item.bg == Ansi::Named(NamedColor::Background)
                && !flags.intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
            {
                continue;
            }
            let x = pane.grid.x + cell.x * col as f32;
            let r = rect(x, y, cell.x * if wide { 2. } else { 1. }, cell.y);
            let Pair { mut fg, mut bg } = if selected {
                colors.selection
            } else {
                colors.resolve(item.fg, item.bg, flags, item.c)
            };
            if hot && !selected {
                fg = p.accent_on(bg);
            }
            // Explicit fills may have exactly the same RGB as the default paper.
            let opaque = wallpaper
                && (item.bg != Ansi::Named(NamedColor::Background)
                    || flags.contains(Flags::INVERSE));
            if batch
                && !opaque
                && bg == background
                && item.c.is_ascii_graphic()
                && flags.is_empty()
                && let Some((advance, ink)) = c.ascii_run(r, &line[col..], fg)
            {
                next_col = col + advance;
                painted += ink;
                continue;
            }
            painted += 1;
            let mut cursor = colors.cursor;
            if has_cursor {
                caret = Some(pt(x, y + cell.y));
                cursor = legible(cursor, bg, 3.);
                if focused && f.cursor.shape == CursorShape::Block {
                    Pair { fg, bg } = colors.block(bg);
                }
            }
            if bg != background || opaque {
                c.fill(r, bg);
            }
            if !flags.contains(Flags::HIDDEN) {
                if item.c != ' ' && item.c != '\0' {
                    let drawn = ('▀'..='▟').contains(&item.c)
                        && item.zerowidth().unwrap_or_default().is_empty()
                        && draw_block(item.c, r, c.pixel, |part| c.fill(part, fg));
                    if !drawn {
                        c.glyph(r, item, fg);
                    }
                }
                if hot {
                    c.horizontal(x, r.bottom() - 2., r.w, fg);
                } else if flags.intersects(Flags::ALL_UNDERLINES) {
                    let ink = item.underline_color().map_or(fg, |a| {
                        legible(colors.logical(a), bg, p.contrast.ratio().min(3.))
                    });
                    c.horizontal(x, r.bottom() - 2., r.w, ink);
                    if flags.contains(Flags::DOUBLE_UNDERLINE) {
                        c.horizontal(x, r.bottom() - 4., r.w, ink);
                    }
                }
                if flags.contains(Flags::STRIKEOUT) {
                    c.horizontal(x, r.mid().y, r.w, fg);
                }
            }
            if has_cursor {
                if !focused || f.cursor.shape == CursorShape::HollowBlock {
                    c.outline(r, 0., cursor, c.pixel);
                } else if f.cursor.shape == CursorShape::Beam {
                    c.fill(rect(x, y + 1., 2. * c.pixel, cell.y - 2.), cursor);
                } else if f.cursor.shape == CursorShape::Underline {
                    c.fill(
                        rect(x, r.bottom() - 2. * c.pixel, r.w, 2. * c.pixel),
                        cursor,
                    );
                }
            }
        }
    }
    c.unclip();
    (caret, painted)
}

#[cfg(test)]
#[path = "grid_view_tests.rs"]
mod tests;
