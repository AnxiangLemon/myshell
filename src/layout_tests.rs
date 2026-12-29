use super::*;
use crate::shell::Shell;

#[test]
fn sidebar_preserves_saved_width_with_room_for_the_terminal() {
    let mut ws = Workspace::new(Shell::Cmd);
    assert_eq!(ws.settings.sidebar_width, 216.);
    for (saved, expected) in [(100., 180.), (248., 248.), (460., 420.)] {
        ws.settings.sidebar_width = saved;
        ws.validate().unwrap();
        assert_eq!(Layout::sidebar_width(&ws, 960.), expected);
        assert_eq!(Layout::sidebar_width(&ws, 680.), expected.min(290.));
        assert_eq!(Layout::sidebar_width(&ws, 560.), 180.);
    }
}

#[test]
fn high_dpi_grid_hit_testing_and_visible_split_layout() {
    let mut ws = Workspace::new(Shell::Cmd);
    let hidden = ws.current().focus;
    ws.add_tab(ws.groups[0].id, Shell::Pwsh, String::new());
    ws.split(Axis::Right, None);
    ws.split(Axis::Down, None);
    for scale in [1., 1.25, 1.5, 2.] {
        let l = Layout::new(&ws, 1100., 700., scale, 8.75);
        assert_eq!(l.panes.len(), 3);
        assert!(l.pane(hidden).is_none());
        assert_eq!(l.dividers.len(), 2);
        let area: f32 = l.panes.iter().map(|a| a.bounds.w * a.bounds.h).sum();
        assert!((area - (l.width - l.side) * (l.height - HEADER - FOOTER)).abs() < 1.);
        for pane in l.panes {
            assert!((pane.cell.x * scale - (pane.cell.x * scale).round()).abs() < 0.001);
            assert_eq!(pane.size.cell_height % 2, 0);
            assert!(pane.size.cell_height as f32 >= ws.settings.font_size as f32 * scale);
            assert!((pane.cell.y * scale - pane.size.cell_height as f32).abs() < 0.001);
            assert!(
                (pane.size.cell_height as f32 - pane.size.cell_width as f32 * 1.86).abs() <= 1.
            );
            assert!(pane.grid.right() <= pane.bounds.right());
            assert_eq!(
                pane.point(pt(
                    pane.grid.x + pane.cell.x * 3.8,
                    pane.grid.y + pane.cell.y * 2.2
                )),
                (3, 2, true)
            );
            assert_eq!(pane.point(pt(-1., -1.)), (0, 0, false));
        }
    }
}

#[test]
fn compact_grid_keeps_half_blocks_aligned_at_150_percent() {
    let mut ws = Workspace::new(Shell::Cmd);
    ws.settings.font_size = 13;
    ws.settings.sidebar = false;
    let layout = Layout::new(&ws, 1331. / 1.5, 1534. / 1.5, 1.5, 7.6);
    let size = layout.panes[0].size;
    assert_eq!((size.cell_width, size.cell_height), (11, 20));
    assert_eq!((size.cols, size.rows), (117, 71));
}

#[test]
fn divider_drag_stays_in_its_parent() {
    let d = Divider {
        id: 1,
        axis: Axis::Right,
        parent: rect(40., 50., 500., 400.),
        line: Rect::default(),
    };
    assert_eq!(d.ratio(pt(290., 0.)), 0.5);
    assert!(d.ratio(pt(-15., 0.)) >= 0.25);
    assert!(d.ratio(pt(1024., 0.)) <= 0.75);
}
