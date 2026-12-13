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
        assert!(grid.parser.sync_timeout().sync_timeout().is_some());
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
