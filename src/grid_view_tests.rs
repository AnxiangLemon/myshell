use super::*;

#[test]
fn scrollbar_maps_split_panes_from_first_to_last_line() {
    use crate::layout::Layout;
    use crate::shell::Shell;
    use crate::workspace::{Axis, Workspace};

    let mut ws = Workspace::new(Shell::Cmd);
    ws.split(Axis::Right, None);
    ws.split(Axis::Down, None);
    let fractional = Layout::new(&ws, 860., 580., 1.25, 8.75);
    // An exact fit leaves only 4 DIP between the last column and resize border.
    let tight = Layout::new(&ws, 936., 620., 1., 9.);
    for pane in fractional.panes.into_iter().chain(tight.panes) {
        assert!(ScrollBar::new(pane, 0, 0).is_none());
        for history in [1, 24, 5000] {
            for offset in [0, history / 2, history] {
                let bar = ScrollBar::new(pane, history, offset).unwrap();
                assert!(bar.track.w > 0.);
                assert!(bar.track.x >= pane.grid.right());
                assert!(bar.track.right() <= pane.bounds.right() - RESIZE_BORDER);
                assert_eq!(bar.target(bar.thumb.y), offset);
                assert_eq!(bar.target(bar.track.y), history);
                assert_eq!(bar.target(bar.track.bottom()), 0);
            }
        }
    }
}

#[test]
fn complementary_blocks_tile_the_cell_at_fractional_dpi() {
    let tiles = ["█", "▀▄", "▌▐", "▔▇", "▉▕", "▚▞", "▖▗▘▝"];
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let pixel = 1. / scale;
        for (w, h) in [(9, 18), (11, 21), (14, 28)] {
            let r = rect(20. * pixel, 57. * pixel, w as f32 * pixel, h as f32 * pixel);
            for blocks in tiles {
                let mut parts = Vec::new();
                for ch in blocks.chars() {
                    assert!(draw_block(ch, r, pixel, |part| parts.push(part)));
                }
                for part in &parts {
                    for edge in [part.x, part.y, part.right(), part.bottom()] {
                        assert!((edge / pixel - (edge / pixel).round()).abs() < 0.001);
                    }
                }
                for y in 0..h {
                    for x in 0..w {
                        let p = pt(
                            r.x + (x as f32 + 0.5) * pixel,
                            r.y + (y as f32 + 0.5) * pixel,
                        );
                        assert_eq!(
                            parts.iter().filter(|part| part.contains(p)).count(),
                            1,
                            "{blocks} at {scale}x ({x},{y})"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn halves_keep_foreground_on_the_correct_side() {
    let r = rect(32., 64., 10., 20.);
    for (ch, expected) in [
        ('▀', rect(32., 64., 10., 10.)),
        ('▄', rect(32., 74., 10., 10.)),
        ('▌', rect(32., 64., 5., 20.)),
        ('▐', rect(37., 64., 5., 20.)),
    ] {
        let mut parts = Vec::new();
        assert!(draw_block(ch, r, 1., |part| parts.push(part)));
        assert_eq!(parts, [expected]);
    }
    for ch in ['A', '中', '─', '▒'] {
        assert!(!draw_block(ch, r, 1., |_| panic!("expected font glyph")));
    }
}
