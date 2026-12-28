use super::*;

fn log_grid(lines: usize) -> Grid {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.history_limit = 256;
    grid.term.grid_mut().update_history(256);
    for i in 0..lines {
        let text = match i % 7 {
            0 => "中".repeat(50),
            1 => " abc ".repeat(6),
            2 => String::new(),
            _ => "x".repeat(75),
        };
        grid.advance(format!("line-{i:04} {text}\r\n").as_bytes());
    }
    grid
}

#[test]
fn pruning_produces_the_same_cells_and_cursor_as_full_reflow() {
    for cols in [9, 22, 44, 61] {
        let mut optimized = log_grid(350);
        let mut reference = log_grid(350);
        // The reference keeps the same physical scrollback limit but skips
        // the optimization. Its first retained row starts with visible text.
        reference.history_limit = usize::MAX;
        let size = Size { cols, ..SIZE };
        optimized.resize(size);
        reference.resize(size);
        assert_eq!(optimized.term.history_size(), reference.term.history_size());
        assert_eq!(
            optimized.term.grid().cursor.point,
            reference.term.grid().cursor.point
        );
        for line in reference.term.topmost_line().0..SIZE.rows as i32 {
            assert_eq!(
                &optimized.term.grid()[Line(line)][..],
                &reference.term.grid()[Line(line)][..],
                "{cols} cols, row {line}"
            );
        }
    }
}

#[test]
fn short_soft_wraps_do_not_count_as_independent_lines_when_pruning() {
    let mut grid = log_grid(350);
    let history = grid.term.history_size();
    for i in 1..=history {
        let row = &mut grid.term.grid_mut()[Line(-(i as i32))];
        let used = if i % 2 == 0 { 60 } else { 5 };
        for (j, cell) in row[..].iter_mut().enumerate() {
            *cell = Cell::default();
            if j < used {
                cell.c = 'x';
            }
        }
        if i % 2 == 0 {
            row[Column(59)].flags.insert(Flags::WRAPLINE);
        }
    }
    // Each pair contributes two rows at width 40, never three.
    history::prune_before_reflow(&mut grid.term, 40, history);
    assert_eq!(grid.term.history_size(), history);
}

#[test]
fn displayed_cells_are_shared_only_while_the_viewport_is_unchanged() {
    let mut session = test_session(log_grid(120));
    let first = session.frame();
    session.select_all();
    let selected = session.frame();
    assert!(Arc::ptr_eq(&first.cells, &selected.cells));
    assert!(!first.same_viewport(&selected));
    session.scroll(Scroll::Top);
    let top = session.frame();
    assert!(!Arc::ptr_eq(&first.cells, &top.cells));
    session.scroll(Scroll::Bottom);
    let bottom = session.frame();
    assert!(!Arc::ptr_eq(&top.cells, &bottom.cells));
    session.grid.lock().unwrap().advance(b"\x1b[Hupdated");
    let next = session.frame();
    assert!(!Arc::ptr_eq(&next.cells, &bottom.cells));
    assert_eq!(next.cells[0].c, 'u');
    session.resize(Size {
        cols: SIZE.cols - 1,
        ..SIZE
    });
    let resized = session.frame();
    assert_eq!(resized.cells.len(), resized.cols * SIZE.screen_lines());
    let weak = Arc::downgrade(&resized.cells);
    drop(resized);
    assert!(weak.upgrade().is_none(), "the grid kept hidden cells alive");
}

#[test]
fn history_budget_trims_only_scrollback_and_grows_again() {
    let session = test_session(log_grid(350));
    let before = screen(&session);
    let bytes = SIZE.columns() * size_of::<Cell>() * 10;
    assert_eq!(session.history_budget(256, Some(bytes)), 10);
    assert_eq!(session.history_budget(256, None), 256);
    session.set_history_limit(10);
    assert_eq!(session.frame().history, 10);
    assert_eq!(screen(&session), before);
    session.set_history_limit(256);
    session.grid.lock().unwrap().advance(b"\r\nnew");
    assert_eq!(session.frame().history, 11);
    session.grid.lock().unwrap().advance(b"\x1b[?1049hALT");
    session.set_history_limit(4);
    assert!(session.frame().alternate);
    session.grid.lock().unwrap().advance(b"\x1b[?1049l");
    assert_eq!(session.frame().history, 4);
}

#[test]
fn history_shrink_discards_invalid_selections_and_keeps_retained_ones() {
    let session = test_session(log_grid(350));
    session.scroll(Scroll::Top);
    session.select(0, 0, Side::Left, Some(SelectionType::Simple));
    session.select(4, 0, Side::Right, None);
    assert!(session.has_selection());
    session.set_history_limit(10);
    assert!(!session.has_selection());
    assert_eq!(session.selected(), None);
    session.select(0, 7, Side::Left, Some(SelectionType::Simple));
    session.select(4, 7, Side::Right, None);
    let selected = session.selected().unwrap();
    session.set_history_limit(3);
    assert_eq!(session.selected(), Some(selected));
    session.clear_history();
    assert!(!session.has_selection());
    assert_eq!(session.selected(), None);

    // Normal rotation at the new limit can also remove the selected line.
    session.grid.lock().unwrap().advance(b"\r\na\r\nb\r\nc");
    session.scroll(Scroll::Top);
    session.select(0, 0, Side::Left, Some(SelectionType::Simple));
    session.select(4, 0, Side::Right, None);
    assert!(session.has_selection());
    session.grid.lock().unwrap().advance(b"\r\nd");
    assert!(!session.has_selection());
    assert_eq!(session.selected(), None);
}

#[test]
fn clear_history_releases_cached_cells_but_keeps_visible_selection() {
    let mut grid = log_grid(60);
    let old = &mut grid.term.grid_mut()[Line(-1)][Column(0)];
    old.push_zerowidth('\u{301}');
    let extra = Arc::downgrade(old.extra.as_ref().unwrap());
    let session = test_session(grid);
    let before = screen(&session);
    session.select(0, 1, Side::Left, Some(SelectionType::Simple));
    session.select(4, 1, Side::Right, None);
    let selected = session.selected().unwrap();
    session.clear_history();
    assert_eq!(session.frame().history, 0);
    assert_eq!(screen(&session), before);
    assert_eq!(session.selected(), Some(selected));
    assert!(extra.upgrade().is_none());
}

#[test]
fn releasing_spare_rows_keeps_the_viewport_selection_and_all_history() {
    let mut grid = log_grid(60);
    let old = &mut grid.term.grid_mut()[Line(-25)][Column(0)];
    old.push_zerowidth('\u{301}');
    let cached = Arc::downgrade(old.extra.as_ref().unwrap());
    grid.term.grid_mut().update_history(20);
    grid.term.grid_mut().update_history(grid.history_limit);
    let session = test_session(grid);
    session.scroll(Scroll::Top);
    session.select_all();
    let selected = session.selected().unwrap();
    let before = screen(&session);
    assert!(cached.upgrade().is_some());
    session.release_spare_rows();
    assert!(cached.upgrade().is_none());
    assert_eq!(session.frame().offset, 20);
    assert_eq!(screen(&session), before);
    assert_eq!(session.selected().unwrap(), selected);
    session.grid.lock().unwrap().advance(b"\r\nnext");
    assert_eq!(session.frame().history, 21);
}

#[test]
fn initial_blank_clear_does_not_keep_a_batch_of_history_rows() {
    let (mut grid, _) = test_grid(Theme::Pine);
    let old = &mut grid.term.grid_mut()[Line(0)][Column(0)];
    // An underline color without an underline leaves the cell blank.
    old.set_underline_color(Some(Color::Indexed(4)));
    let extra = Arc::downgrade(old.extra.as_ref().unwrap());
    grid.advance(b"\x1b[2J\x1b[Hprompt");
    assert_eq!(grid.term.history_size(), 0);
    assert!(extra.upgrade().is_none());
}

#[test]
fn small_history_releases_spare_rows_when_full() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.history_limit = 500;
    grid.term.grid_mut().update_history(500);
    grid.advance("x\u{301}\r\n".as_bytes());
    let old = &grid.term.grid()[Line(0)][Column(0)];
    let extra = Arc::downgrade(old.extra.as_ref().unwrap());
    grid.advance("line\r\n".repeat(SIZE.screen_lines() + 500).as_bytes());
    assert_eq!(grid.term.history_size(), 500);
    assert!(extra.upgrade().is_none());
}

#[test]
fn paste_normalizes_line_endings_and_filters_only_bracketed_control_bytes() {
    let (grid, rx) = test_grid(Theme::Pine);
    let session = test_session(grid);
    let value = "A中\r\r\n\nB\r\x1b\n\x03\r";
    session.paste("");
    assert!(rx.try_recv().is_err());
    session.paste(value);
    assert_eq!(
        rx.try_recv().unwrap().unwrap(),
        "A中\r\r\rB\r\x1b\r\x03\r".as_bytes()
    );
    session.grid.lock().unwrap().advance(b"\x1b[?2004h");
    session.paste(value);
    assert_eq!(
        rx.try_recv().unwrap().unwrap(),
        "\x1b[200~A中\n\n\nB\n\n\n\x1b[201~".as_bytes()
    );
    session.paste("");
    assert_eq!(rx.try_recv().unwrap().unwrap(), b"\x1b[200~\x1b[201~");
    session.paste(&"\x1b\x03".repeat(8192));
    let filtered = rx.try_recv().unwrap().unwrap();
    assert_eq!(filtered, b"\x1b[200~\x1b[201~");
    assert!(filtered.capacity() < 256);
}

#[test]
fn exit_flushes_an_incomplete_synchronized_frame_without_painting() {
    let pane = Pane {
        id: 7,
        shell: Shell::Cmd,
        cwd: String::new(),
    };
    let (mut session, worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    until(&mut session, |_, changes| changes.cwd.is_some());
    session
        .grid
        .lock()
        .unwrap()
        .advance(b"\x1b[?2026h\x1b[HLAST_FRAME");
    session.control.stop();
    worker.join().unwrap();
    assert!(matches!(
        session.take_changes().status,
        Some(Status::Exited(_))
    ));
    assert!(session.grid.lock().unwrap().parser.is_none());
    assert!(session.find("LAST_FRAME", true, false));
    assert_eq!(session.selected().as_deref(), Some("LAST_FRAME"));
    assert!(!session.frame().syncing);
}

#[test]
fn failed_launch_leaves_no_vte_buffer() {
    let pane = Pane {
        id: 8,
        shell: Shell::Wsl("..".into()),
        cwd: String::new(),
    };
    let (mut session, worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    worker.join().unwrap();
    assert!(matches!(
        session.take_changes().status,
        Some(Status::Failed(_))
    ));
    assert!(session.grid.lock().unwrap().parser.is_none());
    assert!(!session.frame().syncing);
}

#[test]
fn exited_application_releases_input_while_keeping_its_alternate_screen() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.advance(b"main\x1b[?1049h\x1b[?1000h\x1b[?2004h\x1b[HALT_OUTPUT");
    let mut session = test_session(grid);
    assert!(session.mode().intersects(TermMode::MOUSE_MODE));
    assert!(session.mode().contains(TermMode::ALT_SCREEN));
    session.signal.changes.lock().unwrap().status = Some(Status::Exited(7));
    session.take_changes();
    assert!(session.mode().is_empty());
    assert!(session.frame().alternate);
    assert!(session.find("ALT_OUTPUT", true, false));
    assert_eq!(session.selected().as_deref(), Some("ALT_OUTPUT"));
}

#[test]
fn rejected_paste_is_atomic_and_never_submits_a_command() {
    let (grid, rx) = test_grid(Theme::Ayu);
    let session = test_session(grid);
    let queue = session.signal.input.clone();
    let held = queue.reserve(25 * 1024 * 1024 - 256).unwrap();
    session.paste("echo test\n");
    assert!(session.signal.changes.lock().unwrap().input_full);
    assert!(!session.signal.command.lock().unwrap().submitted);
    assert!(rx.try_recv().is_err());
    drop(held);
    session.paste("echo test\n");
    assert_eq!(rx.recv().unwrap().unwrap(), b"echo test\r");
}

#[test]
fn disconnected_input_does_not_submit_a_command() {
    let (grid, rx) = test_grid(Theme::Ayu);
    let session = test_session(grid);
    drop(rx);
    session.type_input("echo test\r");
    assert!(!session.signal.command.lock().unwrap().submitted);
}

#[test]
fn sync_timeout_flushes_without_a_frame_or_window_message() {
    let pane = Pane {
        id: 4,
        shell: Shell::Cmd,
        cwd: String::new(),
    };
    let (mut session, worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    until(&mut session, |_, changes| changes.cwd.is_some());
    // Inject exactly the parser boundary. Windows builds differ in which
    // synchronization sequences ConPTY forwards unchanged.
    {
        let mut grid = session.grid.lock().unwrap();
        grid.advance(b"\x1b[?2026h\x1b[HFLUSHED");
        assert!(grid.sync_timeout().is_some());
        session.control.watch_sync();
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if session.grid.lock().unwrap().term.grid()[Line(0)][Column(0)].c == 'F' {
            break;
        }
        assert!(Instant::now() < deadline, "sync waited for a paint");
        thread::sleep(Duration::from_millis(10));
    }
    drop(session);
    worker.join().unwrap();
}
