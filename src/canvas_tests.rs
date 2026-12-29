use std::ptr::null_mut;

use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{Color as Ansi, NamedColor, Rgb};
use windows_sys::Win32::Graphics::Gdi::*;

use super::*;
use crate::grid_view::{self, ScrollVisibility};
use crate::layout::PaneRect;
use crate::terminal::{Frame, Size};
use crate::theme::Theme;

// Keep one target alive across paints so the tests can verify the bitmap copy
// against a direct drawing. No visible window or desktop pixel access.
fn with_target(test: impl FnOnce(&mut Canvas, &dyn Fn() -> Vec<u32>)) {
    with_bitmap(512, 384, test);
}

pub(super) fn with_bitmap(
    width: i32,
    height: i32,
    test: impl FnOnce(&mut Canvas, &dyn Fn() -> Vec<u32>),
) {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the bitmap stays selected and owns all width*height pixels until
    // the target has been dropped. Read only after EndDraw and GdiFlush.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        assert!(!dc.is_null());
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        assert!(!bitmap.is_null());
        let old = SelectObject(dc, bitmap);
        let mut c = Canvas::for_print(dc as usize, width as u32, height as u32, 120).unwrap();
        assert!(c.panes.is_none());
        c.set_font(0, 15);
        test(&mut c, &|| {
            GdiFlush();
            std::slice::from_raw_parts(bits.cast(), (width * height) as usize).to_vec()
        });
        drop(c);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

#[test]
fn batched_monospace_matches_individual_cells() {
    use crate::{layout::Layout, shell::Shell, workspace::Workspace};
    let mut mismatches = Vec::new();
    let mut ws = Workspace::new(Shell::Cmd);
    let chars: Vec<_> = ('!'..='~')
        .map(|ch| Cell {
            c: ch,
            ..Default::default()
        })
        .collect();

    // Isolate each face's Direct2D glyph cache. On a shared target, adding
    // another face can change even two consecutive non-batched draws at 175%.
    for (font, name) in FONTS.iter().enumerate() {
        with_bitmap(768, 544, |c, pixels| {
            let effective = if c.font_available(font) { font } else { 1 };
            for dpi in [96u32, 120, 144, 168, 192] {
                let scale = dpi as f32 / 96.;
                c.pixel = 1. / scale;
                unsafe {
                    c.d2d.SetDpi(dpi as f32, dpi as f32);
                }
                for size in 10..=32 {
                    ws.settings.font_size = size;
                    c.set_font(font, size);
                    assert_eq!(c.font_index(), effective, "{name}");
                    let cell = Layout::new(&ws, 960., 620., scale, c.font_width).panes[0].cell;
                    assert!(16. * cell.x * scale + 7. <= 768. && 6. * cell.y * scale + 3. <= 544.);
                    let paint = |batch: bool| {
                        c.begin(0x111721);
                        let mut used = 0;
                        for (i, chars) in chars.chunks(16).enumerate() {
                            let r = rect(
                                7. * c.pixel,
                                3. * c.pixel + i as f32 * cell.y,
                                cell.x,
                                cell.y,
                            );
                            if batch {
                                let mut from = 0;
                                while from < chars.len() {
                                    let at = r.at(from as f32 * cell.x, 0., cell.x, cell.y);
                                    let count = c
                                        .ascii_run(at, &chars[from..], 0xecd2a2)
                                        .map_or(0, |(n, _)| n);
                                    used += count;
                                    if count == 0 {
                                        c.glyph(at, &chars[from], 0xecd2a2);
                                    }
                                    from += count.max(1);
                                }
                            } else {
                                for (j, ch) in chars.iter().enumerate() {
                                    c.glyph(
                                        r.at(j as f32 * cell.x, 0., cell.x, cell.y),
                                        ch,
                                        0xecd2a2,
                                    );
                                }
                            }
                        }
                        c.end().unwrap();
                        (used, pixels())
                    };
                    let (used, actual) = paint(true);
                    // An eligible face and cell size must actually use the fast path.
                    if c.ascii.get().is_some_and(Option::is_some) {
                        assert!(used > 0, "{name} at {dpi} DPI, {size}");
                    }
                    let expected = paint(false).1;
                    if actual != expected {
                        let mut count = 0;
                        let mut first = None;
                        let mut max_delta = 0;
                        for (i, (&a, &b)) in actual.iter().zip(&expected).enumerate() {
                            if a != b {
                                count += 1;
                                first.get_or_insert((i % 768, i / 768, a, b));
                                for shift in [0, 8, 16] {
                                    max_delta = max_delta
                                        .max(((a >> shift) & 255_u32).abs_diff((b >> shift) & 255));
                                }
                            }
                        }
                        mismatches.push(format!(
                            "{name} at {dpi} DPI, {size}, {cell:?}: {count} pixels, first {first:?}, max RGB delta {max_delta}"
                        ));
                    }
                }
            }
        });
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn spaces_and_short_lines_do_not_trigger_a_full_pane_bitmap() {
    with_bitmap(800, 480, |c, _| {
        c.panes = Some(RefCell::default());
        let p = Theme::Ayu.palette();
        // 216 visible glyphs and 48 spaces, then 288 glyphs on a wide pane.
        // A genuinely dense viewport of the same dimensions is still cached.
        for (cols, text, cache) in [
            (32, "111 111 111", false),
            (80, "123456789012", false),
            (80, "123456789012345678901234", true),
        ] {
            let bounds = rect(0., 0., f32::from(cols) * 8., 384.);
            let pane = PaneRect {
                id: 1,
                bounds,
                grid: bounds,
                cell: pt(8., 16.),
                size: Size {
                    cols,
                    rows: 24,
                    cell_width: 10,
                    cell_height: 20,
                },
            };
            for _ in 0..3 {
                let mut f = Frame::blank(pane.size);
                for line in std::sync::Arc::make_mut(&mut f.cells).chunks_mut(f.cols) {
                    for (cell, ch) in line.iter_mut().zip(text.chars()) {
                        cell.c = ch;
                    }
                }
                c.begin(p.bg);
                grid_view::draw(c, p, pane, f, true, ScrollVisibility::Hidden, None);
                c.end().unwrap();
                assert_eq!(
                    c.panes.as_ref().unwrap().borrow().contains_key(&pane.id),
                    cache
                );
            }
        }
    });
}

#[test]
fn batched_rows_preserve_color_transitions_selection_cursor_and_marks() {
    use crate::{layout::Layout, shell::Shell, workspace::Workspace};
    use alacritty_terminal::selection::SelectionRange;
    with_target(|c, pixels| {
        let mut ws = Workspace::new(Shell::Cmd);
        ws.settings.sidebar = false;
        let pane = Layout::new(&ws, 409.6, 307.2, 1.25, c.font_width).panes[0];
        let p = Theme::Ayu.palette();
        let paint = |c: &Canvas| {
            let mut f = Frame::blank(pane.size);
            f.cursor.point = f.point(1, 6);
            f.selection = Some(SelectionRange::new(f.point(2, 4), f.point(3, 10), true));
            for line in std::sync::Arc::make_mut(&mut f.cells).chunks_mut(f.cols) {
                for (cell, ch) in line
                    .iter_mut()
                    .zip("Find one two ABCD XYZ 1234 end".chars())
                {
                    cell.c = ch;
                }
                line[6].fg = Ansi::Named(NamedColor::Red);
                line[8].flags = Flags::ITALIC;
                line[10].flags = Flags::UNDERLINE;
                line[12].flags = Flags::BOLD;
                line[14].bg = Ansi::Named(NamedColor::Green);
                line[17].c = '中';
                line[17].flags = Flags::WIDE_CHAR;
                line[18].flags = Flags::WIDE_CHAR_SPACER;
                line[23].push_zerowidth('\u{301}');
            }
            c.begin(p.bg);
            let grid = grid_view::draw(c, p, pane, f, true, ScrollVisibility::Hidden, None);
            c.end().unwrap();
            (grid.caret, pixels())
        };
        let fast = paint(c);
        assert!(fast.0.is_some());
        c.ascii.take();
        assert!(c.ascii.set(None).is_ok());
        assert!(fast == paint(c));
    });
}

#[test]
fn labels_reuse_only_matching_layouts_and_drop_hidden_text() {
    with_target(|c, pixels| {
        let style = Font {
            size: 14,
            align: Align::Center,
            ..Font::default()
        };
        let r = rect(9.6, 16., 165., 32.);
        let text = "D:\\测试 输出\\myshell.exe (2.01 MiB)";
        let format = c.format(style).unwrap();
        let chars: Vec<_> = text.encode_utf16().collect();
        c.begin(0);
        unsafe {
            c.d2d.DrawText(
                &chars,
                &format,
                &bounds(r),
                c.ink(0xffffff, 1.),
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        c.end().unwrap();
        let reference = pixels();
        let draw = |s, tint, r| {
            c.begin(0);
            c.label(r, s, tint, style);
            c.end().unwrap();
            c.labels.borrow().labels[0].layout.clone()
        };
        let first = draw(text, 0xffffff, r);
        assert!(reference == pixels());
        assert_eq!(first, draw(text, 0xff00ff, r));
        assert!(reference != pixels());
        let resized = draw(text, 0xffffff, r.inset(4., 0.));
        assert_ne!(first, resized);
        assert_ne!(resized, draw("另一个标签", 0xffffff, r.inset(4., 0.)));
        c.begin(0);
        for i in 0..150 {
            c.text(r, &i.to_string(), 13, 0xffffff);
        }
        c.end().unwrap();
        assert!(c.labels.borrow().labels.len() <= 64);
        c.begin(0);
        c.end().unwrap();
        assert!(c.labels.borrow().labels.is_empty());
    });
}

#[test]
fn editor_hit_test_follows_clusters_and_returns_utf8_positions() {
    with_target(|c, _| {
        let hit = |value: &str, x| c.text_position(value, 14, x).unwrap();
        assert_eq!(hit("", 1.), 0);
        let s = "A中🙂e\u{301}Z ";
        assert_eq!(hit(s, -10.), 0);
        assert_eq!(hit(s, 500.), s.len());
        let mut start = 0;
        for cluster in ["A", "中", "🙂", "e\u{301}", "Z", " "] {
            let end = start + cluster.len();
            let left = c.measure(&s[..start], 14);
            let right = c.measure(&s[..end], 14);
            let inset = (right - left) * 0.2;
            assert_eq!(hit(s, left + inset), start, "before {cluster:?}");
            assert_eq!(hit(s, right - inset), end, "after {cluster:?}");
            start = end;
        }
        let long = "x".repeat(512);
        assert_eq!(hit(&long, c.measure(&long[..497], 14)), 497);
    });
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
        let previous = c.glyphs.borrow().layouts.clone();
        paint(1600);
        assert!(
            previous
                .into_iter()
                .all(|(key, (layout, _))| c.glyphs.borrow().layouts[&key].0 == layout)
        );
        // Leaving a dense page can produce only cache hits for the next
        // prompt. Stale layouts must still be reclaimed between frames.
        paint(0);
        paint(0);
        assert_eq!(c.glyphs.borrow().layouts.len(), GlyphCache::WARM);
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
            for cell in std::sync::Arc::make_mut(&mut frame.cells) {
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
        assert!(c.glyphs.borrow().ascii.is_empty(), "expected a bitmap hit");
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
                for cell in std::sync::Arc::make_mut(&mut frame.cells) {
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
