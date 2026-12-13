use std::ptr::null_mut;

use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{NamedColor, Rgb};
use windows_sys::Win32::Graphics::Gdi::*;

use super::*;
use crate::grid_view::{self, ScrollVisibility};
use crate::layout::PaneRect;
use crate::terminal::{Frame, Size};
use crate::theme::Theme;

// Keep one target alive across paints so the tests can verify the bitmap copy
// against a direct drawing. No visible window or desktop pixel access.
fn with_target(test: impl FnOnce(&mut Canvas, &dyn Fn() -> Vec<u32>)) {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: 512,
            biHeight: -384,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the bitmap stays selected and owns all 512*384 pixels until
    // the target has been dropped. Read only after EndDraw and GdiFlush.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        assert!(!dc.is_null());
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        assert!(!bitmap.is_null());
        let old = SelectObject(dc, bitmap);
        let mut c = Canvas::for_print(dc as usize, 512, 384, 120).unwrap();
        assert!(c.panes.is_none());
        c.set_font(0, 15);
        test(&mut c, &|| {
            GdiFlush();
            std::slice::from_raw_parts(bits.cast(), 512 * 384).to_vec()
        });
        drop(c);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

#[test]
fn dense_cjk_and_short_combining_sequences_survive_repeat_paints() {
    with_target(|c, _| {
        let r = rect(0., 0., 16., 20.);
        let paint = |n| {
            c.begin(0);
            for i in 0..n {
                let cell = Cell {
                    c: char::from_u32(0x4e00 + i as u32).unwrap(),
                    flags: Flags::WIDE_CHAR,
                    ..Cell::default()
                };
                c.glyph(r, &cell, 0xffffff);
            }
            let mut cell = Cell {
                c: 'e',
                ..Cell::default()
            };
            for mark in ['\u{301}', '\u{30a}'] {
                cell.push_zerowidth(mark);
                c.glyph(r, &cell, 0xffffff);
            }
            c.end().unwrap();
        };
        paint(1600);
        assert_eq!(c.glyphs.borrow().layouts.len(), 1602);
        paint(1600);
        assert!(!c.glyphs.borrow().missed);
        paint(GlyphCache::LIMIT + 16);
        assert_eq!(c.glyphs.borrow().layouts.len(), GlyphCache::LIMIT);
        c.set_font(0, 16);
        assert!(c.glyphs.borrow().layouts.is_empty());
    });
}

#[test]
fn unchanged_grid_reuses_pixels_and_invalidates_on_osc_and_content_changes() {
    with_target(|c, pixels| {
        // Model a persistent window target on the private DIB at 125% DPI.
        c.panes = Some(RefCell::default());
        let pane = PaneRect {
            id: 1,
            // Both pane boundaries fall on half pixels at this DPI.
            bounds: rect(11.6, 8.4, 376., 288.),
            grid: rect(20., 16., 352., 256.),
            cell: pt(8., 16.),
            size: Size {
                cols: 44,
                rows: 16,
                cell_width: 10,
                cell_height: 20,
            },
        };
        let p = Theme::Ayu.palette();
        let paint = |ch, color| {
            let mut frame = Frame::blank(pane.size);
            for cell in &mut frame.cells {
                cell.c = ch;
            }
            frame.colors[NamedColor::Background] = color;
            c.begin(p.bg);
            let view = grid_view::draw(c, p, pane, frame, true, ScrollVisibility::Hidden, None);
            c.end().unwrap();
            assert!(view.caret.is_some());
            pixels()
        };
        let first = paint('a', None);
        assert!(paint('a', None) == first);
        *c.glyphs.borrow_mut() = GlyphCache::default();
        assert!(paint('a', None) == first);
        assert!(!c.glyphs.borrow().missed, "expected a bitmap hit");
        let bg = Some(Rgb {
            r: 90,
            g: 30,
            b: 40,
        });
        let tinted = paint('a', bg);
        assert!(tinted != first);
        assert!(paint('a', bg) == tinted);
        assert!(paint('a', bg) == tinted);
        assert!(paint('b', bg) != tinted);
        c.set_font(0, 16);
        assert!(c.panes.as_ref().unwrap().borrow().is_empty());
    });
}

#[test]
fn changing_a_sibling_and_showing_a_scrollbar_keep_the_stable_grid() {
    with_target(|c, pixels| {
        c.panes = Some(RefCell::default());
        let p = Theme::Pine.palette();
        let draw_pair = |letter, show_bar| {
            c.begin(p.bg);
            for (id, x, ch) in [(1, 0., 'A'), (2, 204.8, letter)] {
                let pane = PaneRect {
                    id,
                    bounds: rect(x, 0., 204.8, 307.2),
                    grid: rect(x + 8., 8., 160., 256.),
                    cell: pt(8., 16.),
                    size: Size {
                        cols: 20,
                        rows: 16,
                        cell_width: 10,
                        cell_height: 20,
                    },
                };
                let mut frame = Frame::blank(pane.size);
                for cell in &mut frame.cells {
                    cell.c = ch;
                }
                frame.history = 100;
                let visibility = if id == 1 && show_bar {
                    ScrollVisibility::Hint
                } else {
                    ScrollVisibility::Hidden
                };
                let view = grid_view::draw(c, p, pane, frame, false, visibility, None);
                assert!(view.scroll.is_some());
            }
            c.end().unwrap();
            pixels()
                .chunks(512)
                .flat_map(|row| row[..256].to_owned())
                .collect::<Vec<_>>()
        };
        let first = draw_pair('B', false);
        let bar = draw_pair('C', true);
        assert!(first != bar);
        *c.glyphs.borrow_mut() = GlyphCache::default();
        assert!(draw_pair('D', false) == first);
        assert!(draw_pair('E', true) == bar);
        let cache = c.glyphs.borrow();
        assert!(cache.ascii[b'A' as usize].is_none());
        assert!(cache.ascii[b'E' as usize].is_some());
    });
}
