//! Pixel checks for wallpaper compositing beneath terminal cells.
use std::sync::Arc;

use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color as Ansi, NamedColor};

use super::*;
use crate::grid_view::{self, ScrollVisibility};
use crate::layout::PaneRect;
use crate::terminal::{Frame, Size};
use crate::theme::Theme;

#[test]
fn only_default_cells_show_the_wallpaper_across_cached_splits() {
    with_bitmap(400, 320, |c, pixels| {
        c.panes = Some(RefCell::default());
        // One image across both panes. The left half is red, the right blue.
        let mut row = [0, 0, 255, 255].repeat(4);
        row.extend([255, 0, 0, 255].repeat(4));
        c.set_wallpaper(Some(&Wallpaper {
            size: D2D_SIZE_U {
                width: 8,
                height: 8,
            },
            pixels: row.repeat(8),
        }))
        .unwrap();
        let p = Theme::Ayu.palette();
        let area = rect(0., 0., 320., 256.);
        let paint = |alternate, osc: Option<Color>| {
            c.begin(p.paper);
            c.draw_wallpaper(area, 0.25);
            for id in [1, 2] {
                let bounds = area.at(if id == 1 { 0. } else { 160. }, 0., 160., 256.);
                let pane = PaneRect {
                    id,
                    bounds,
                    grid: bounds,
                    cell: pt(8., 16.),
                    size: Size {
                        cols: 20,
                        rows: 16,
                        cell_width: 10,
                        cell_height: 20,
                    },
                };
                let mut frame = Frame::blank(pane.size);
                let cells = Arc::make_mut(&mut frame.cells);
                // Keep the first row sparse and the rest dense enough to cache.
                for cell in &mut cells[20..] {
                    cell.c = '█';
                }
                if id == 1 {
                    cells[2].bg = Ansi::Spec(rgb(p.paper));
                    cells[3].flags = Flags::INVERSE;
                    cells[3].fg = Ansi::Spec(rgb(p.paper));
                    cells[4].bg = Ansi::Spec(rgb(0x426081));
                    cells[5].flags = Flags::INVERSE;
                    // No cursor on this row, so an ASCII run can use the fast path.
                    for cell in &mut cells[20..28] {
                        cell.c = '.';
                        cell.bg = Ansi::Spec(rgb(p.paper));
                    }
                } else {
                    frame.alternate = alternate;
                    frame.colors[NamedColor::Background as usize] = osc.map(rgb);
                }
                grid_view::draw(c, p, pane, frame, true, ScrollVisibility::Hidden, None);
            }
            c.end().unwrap();
            pixels()
        };
        for (alternate, osc) in [
            (false, None),
            (true, None),
            (false, Some(p.paper)),
            (false, Some(0x213345)),
            (false, None),
        ] {
            let direct = paint(alternate, osc);
            assert_eq!(c.panes.as_ref().unwrap().borrow().len(), 2);
            // Candidate, capture, then replay. Compare the whole image each time.
            assert!(direct == paint(alternate, osc));
            assert!(direct == paint(alternate, osc));
            let sample = |col: usize| direct[10 * 400 + col * 10 + 5] & 0xffffff;
            assert!(rgb(sample(1)).r > rgb(p.paper).r);
            assert_eq!(sample(2), p.paper);
            assert_eq!(sample(3), p.paper);
            assert_eq!(sample(4), 0x426081);
            assert_eq!(sample(5), p.ink);
            assert_eq!(direct[21 * 400 + 15] & 0xffffff, p.paper);
            if alternate || osc.is_some() {
                assert_eq!(sample(35), osc.unwrap_or(p.paper));
            } else {
                assert!(rgb(sample(35)).b > rgb(p.paper).b);
            }
        }
        c.set_wallpaper(None).unwrap();
        assert!(c.panes.as_ref().unwrap().borrow().is_empty());
    });
}
