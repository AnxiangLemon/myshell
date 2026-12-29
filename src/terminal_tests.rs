use std::time::Duration;

use super::*;
use crate::theme::Theme;

#[path = "terminal/history_tests.rs"]
mod history_tests;

const SIZE: Size = Size {
    cols: 88,
    rows: 24,
    cell_width: 9,
    cell_height: 20,
};

impl Frame {
    /// In-memory render fixture without a PTY or shell profile.
    pub(crate) fn blank(size: Size) -> Self {
        Self {
            cells: Arc::new(vec![Cell::default(); size.columns() * size.screen_lines()]),
            colors: Colors::default(),
            alternate: false,
            selection: None,
            cursor: RenderableCursor {
                shape: CursorShape::Beam,
                point: Point::new(Line(0), Column(0)),
            },
            first_line: Line(0),
            joined: JoinedRow::default(),
            offset: 0,
            history: 0,
            cols: size.columns(),
            syncing: false,
        }
    }
}

fn screen(s: &Session) -> String {
    let f = s.frame();
    f.cells
        .chunks(f.cols)
        .map(|line| {
            line.iter()
                .map(|c| c.c)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn until(s: &mut Session, mut test: impl FnMut(&Session, &Changes) -> bool) {
    let start = Instant::now();
    loop {
        let changes = s.take_changes();
        if test(s, &changes) {
            return;
        }
        assert!(
            !s.status.ended() && start.elapsed() < Duration::from_secs(20),
            "status={:?} cwd={:?} last output={:?}",
            s.status,
            changes.cwd,
            screen(s)
                .trim_end()
                .lines()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
        );
        thread::sleep(Duration::from_millis(25));
    }
}

fn round_trip(shell: Shell) {
    let dir = tempfile::Builder::new()
        .prefix("myshell 测试 & ")
        .tempdir()
        .unwrap();
    let cwd = dir.path().to_str().unwrap().to_owned();
    let sub = "中文 子目录";
    let next = dir.path().join(sub);
    std::fs::create_dir(&next).unwrap();
    let pane = Pane {
        id: 1,
        shell,
        cwd: cwd.clone(),
    };
    let (mut s, _worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    until(&mut s, |_, ch| {
        ch.cwd
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(&cwd))
    });
    assert_eq!(
        Session::busy_panes([&s]),
        HashSet::new(),
        "{:?}",
        pane.shell
    );
    s.resize(Size {
        cols: 104,
        rows: 30,
        ..SIZE
    });
    s.type_input(format!("cd \"{sub}\"\r"));
    until(&mut s, |_, ch| {
        ch.cwd
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(next.to_str().unwrap()))
    });
    assert_eq!(
        Session::busy_panes([&s]),
        HashSet::new(),
        "{:?}",
        pane.shell
    );
    s.type_input("echo MYSHELL_TERM_OK\r");
    until(&mut s, |s, _| {
        screen(s).matches("MYSHELL_TERM_OK").count() >= 2
    });
    assert_eq!(s.frame().cells.len(), 104 * 30);
    assert!(s.find("MYSHELL_TERM_OK", false, false));
    assert!(s.has_selection());
    assert_eq!(s.selected().as_deref(), Some("MYSHELL_TERM_OK"));
    s.deselect();
    assert!(!s.has_selection());
    s.type_input("exit 7\r");
    until(&mut s, |s, _| matches!(s.status, Status::Exited(7)));
    assert_eq!(Session::busy_panes([&s]), HashSet::new());
}

#[test]
fn cmd_conpty_directory_resize_search_exit() {
    round_trip(Shell::Cmd);
}

#[test]
fn busy_panes_follow_individual_commands_across_sessions() {
    let start = |id| {
        let pane = Pane {
            id,
            shell: Shell::Cmd,
            cwd: String::new(),
        };
        let (mut s, worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
        until(&mut s, |_, ch| ch.cwd.is_some());
        (s, worker)
    };
    let (mut first, _first_worker) = start(17);
    let (mut second, _second_worker) = start(42);
    second.type_input("set /p value=waiting\r");
    assert_eq!(Session::busy_panes([&first, &second]), HashSet::from([42]));
    first.type_input("set /p value=waiting\r");
    assert_eq!(
        Session::busy_panes([&first, &second]),
        HashSet::from([17, 42])
    );
    second.type_input("done\r");
    until(&mut second, |_, ch| ch.cwd.is_some());
    assert_eq!(Session::busy_panes([&first, &second]), HashSet::from([17]));
    first.type_input("done\r");
    until(&mut first, |_, ch| ch.cwd.is_some());
    assert!(Session::busy_panes([&first, &second]).is_empty());
}

fn check_background_job(s: &mut Session) {
    let mut monitor = TaskMonitor::default();
    assert_eq!(Session::busy_panes([&*s]), HashSet::from([s.signal.id]));
    assert!(monitor.refresh(std::iter::once(&*s)));
    until(s, |s, _| s.has_task());
    // The child can finish silently while the shell stays at the same prompt.
    let mut next = Instant::now() + Duration::from_millis(250);
    until(s, |s, _| {
        if Instant::now() >= next {
            monitor.refresh(std::iter::once(s));
            next = Instant::now() + Duration::from_millis(250);
        }
        !s.has_task()
    });
    assert!(!monitor.refresh(std::iter::once(&*s)));
    assert!(Session::busy_panes([&*s]).is_empty());
}

#[test]
fn cmd_background_child_is_busy_even_after_the_prompt_returns() {
    let pane = Pane {
        id: 1,
        shell: Shell::Cmd,
        cwd: String::new(),
    };
    let (mut s, _worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    until(&mut s, |_, ch| ch.cwd.is_some());
    s.type_input("start \"\" /b powershell.exe -NoProfile -NonInteractive -Command \"Start-Sleep -Seconds 2\"\r");
    until(&mut s, |_, ch| ch.cwd.is_some());
    assert!(!s.signal.command.lock().unwrap().submitted);
    check_background_job(&mut s);
}

#[test]
#[ignore = "starts installed interactive PowerShell profiles"]
fn powershell_builtin_is_busy_until_the_prompt_returns() {
    for shell in [Shell::PowerShell51, Shell::Pwsh] {
        let pane = Pane {
            id: 1,
            shell,
            cwd: String::new(),
        };
        let (mut s, _worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
        until(&mut s, |_, ch| ch.cwd.is_some());
        s.type_input("Write-Output ('BUSY' + '_NOW'); Start-Sleep -Seconds 30\r");
        until(&mut s, |s, _| screen(s).contains("BUSY_NOW"));
        assert!(s.has_task());
        assert_eq!(Session::busy_panes([&s]), HashSet::from([pane.id]));
        s.type_input("\x03");
        until(&mut s, |_, ch| ch.cwd.is_some());
        assert!(!s.has_task());
        assert_eq!(Session::busy_panes([&s]), HashSet::new());
    }
}

#[test]
fn cmd_scrollback_survives_shrinking_and_growing_the_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let pane = Pane {
        id: 1,
        shell: Shell::Cmd,
        cwd: dir.path().to_string_lossy().into_owned(),
    };
    let (mut s, _worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    until(&mut s, |_, ch| ch.cwd.is_some());
    s.type_input("for /l %i in (101,1,115) do @echo ROW-%i\r");
    until(&mut s, |s, _| screen(s).contains("ROW-115"));
    s.resize(Size { rows: 8, ..SIZE });
    assert!(!screen(&s).contains("ROW-101"));
    assert!(s.find("ROW-101", false, false));
    assert!(s.frame().offset > 0);
    assert!(screen(&s).contains("ROW-101"));

    // Read a reply at both sizes so the assertions include ConPTY repaints.
    s.type_input("echo SMALL\r");
    until(&mut s, |s, _| screen(s).lines().any(|line| line == "SMALL"));
    s.resize(SIZE);
    s.type_input("echo LARGE\r");
    until(&mut s, |s, _| screen(s).lines().any(|line| line == "LARGE"));
    s.select_all();
    let all = s.selected().unwrap();
    let rows: Vec<_> = all
        .lines()
        .filter(|line| line.starts_with("ROW-"))
        .collect();
    let expected: Vec<_> = (101..=115).map(|n| format!("ROW-{n}")).collect();
    assert_eq!(rows, expected);
}

#[test]
fn repeated_resize_keeps_scrolled_position_and_the_live_cursor() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.advance(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix");
    grid.resize(Size { rows: 3, ..SIZE });
    grid.term.scroll_display(Scroll::Delta(2));
    for rows in [4, 3, 4, 3, 4] {
        grid.resize(Size { rows, ..SIZE });
        assert_eq!(grid.term.history_size(), 3);
        assert_eq!(grid.term.grid().display_offset(), 2);
        assert_eq!(
            grid.term.grid().cursor.point,
            Point::new(Line(2), Column(3))
        );
        assert_eq!(grid.term.grid()[Line(-1)][Column(0)].c, 't');
        assert_eq!(grid.term.grid()[Line(0)][Column(0)].c, 'f');
    }
    // With enough room to display all six lines, the scroll range collapses.
    grid.resize(Size { rows: 8, ..SIZE });
    assert_eq!(grid.term.grid().display_offset(), 3);
    assert_eq!(grid.bottom(), grid.term.history_size());
    grid.advance(b"\r\nseven\r\neight");
    assert_eq!(grid.bottom(), 3);
    grid.advance(b"\r\nnine");
    assert_eq!(grid.bottom(), 2);
    assert_eq!(grid.term.grid().display_offset(), 2);
    assert_eq!(grid.term.history_size() - grid.bottom(), 1);
}

#[test]
fn widening_refills_rows_even_when_height_does_not_change() {
    let (mut grid, _) = test_grid(Theme::Pine);
    let wide = Size {
        rows: 8,
        cols: 20,
        ..SIZE
    };
    let narrow = Size { cols: 8, ..wide };
    grid.resize(wide);
    grid.advance(b"start\r\nrow-a-abcdef\r\nrow-b-abcdef\r\nrow-c-abcdef\r\nrow-d-abcdef\r\nend");
    grid.resize(narrow);
    assert!(grid.term.history_size() > grid.bottom());
    grid.term.scroll_display(Scroll::Delta(1));
    grid.resize(wide);
    assert_eq!(grid.term.history_size(), grid.bottom());
    assert_eq!(grid.term.grid().display_offset(), grid.bottom());
    // A resize repaint may arrive in chunks with the cursor temporarily
    // positioned in an empty row. It must not permanently displace history.
    let cursor = grid.term.grid().cursor.point.line;
    grid.advance(b"\x1b[8;1H");
    assert_eq!(grid.bottom(), 1); // Just the two halves of row-a share a display row.
    assert_eq!(
        grid.joined.point(Line(6), 0),
        Point::new(Line(7), Column(0))
    );
    grid.advance(format!("\x1b[{};4H", cursor.0 + 1).as_bytes());
    assert_eq!(grid.term.history_size(), grid.bottom());
    assert_eq!(grid.term.grid().display_offset(), grid.bottom());
    assert_eq!(grid.term.grid()[grid.term.topmost_line()][Column(0)].c, 's');
}

#[test]
fn growing_after_a_screen_clear_keeps_the_new_prompt_at_the_top() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.resize(Size { rows: 4, ..SIZE });
    grid.advance(b"old\r\nprevious prompt\x1b[2");
    grid.advance(b"J\x1b[Hnew prompt");
    assert_eq!(grid.term.history_size(), 2);
    for rows in [4, 8, 3, 8] {
        grid.resize(Size { rows, ..SIZE });
        assert_eq!(grid.bottom(), 0);
        assert_eq!(grid.term.grid().display_offset(), 0);
    }
}

#[test]
fn trim_only_blank_prefix_and_preserve_color_and_interior_spacing() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.resize(Size { rows: 3, ..SIZE });
    grid.advance(b"\x1b[2J\x1b[H\x1b[32m    \x1b[m\r\n\r\n\r\n\r\n");
    assert_eq!(grid.term.history_size(), 0);
    grid.advance(b"\x1b[41m   \x1b[m\r\n\r\nnext\r\ntail\r\n");
    assert_eq!(grid.term.history_size(), 2);
    assert!(!blank_row(grid.term.grid(), Line(-2)));
    assert!(blank_row(grid.term.grid(), Line(-1)));
    grid.advance(b"\x1b[3J");
    assert_eq!(grid.term.history_size(), 0);
    grid.advance(b"\r\n\r\n\r\n");
    assert_eq!(grid.term.history_size(), 3);
}

#[test]
fn grown_viewport_never_covers_lower_output_or_the_alternate_screen() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.resize(Size { rows: 3, ..SIZE });
    grid.advance(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
    grid.resize(Size { rows: 7, ..SIZE });
    assert_eq!(grid.bottom(), 2);
    grid.advance(b"\x1b[?1049hALT");
    assert_eq!(grid.bottom(), 0);
    grid.advance(b"\x1b[?1049l");
    assert_eq!(grid.bottom(), 2);
    grid.advance(b"\x1b[7;1Hfooter\x1b[2;1H");
    assert_eq!(grid.bottom(), 0);
    assert_eq!(grid.term.grid().display_offset(), 0);
}

#[test]
fn narrowing_again_keeps_the_wrapped_prefix_above_the_live_area() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.resize(Size {
        rows: 3,
        cols: 8,
        ..SIZE
    });
    grid.advance(b"first\r\nabcdefghijk\r\nline\r\nend");
    assert_eq!(grid.term.history_size(), 2);
    assert_eq!(grid.term.grid()[Line(0)][Column(0)].c, 'i');
    grid.resize(Size {
        rows: 6,
        cols: 6,
        ..SIZE
    });
    // Only the tail is part of the live screen that ConPTY can repaint.
    grid.advance(b"\x1b[Hijk\x1b[K\r\nline\x1b[K\r\nend\x1b[J");
    let text = grid.term.bounds_to_string(
        Point::new(grid.term.topmost_line(), Column(0)),
        Point::new(Line(2), Column(2)),
    );
    assert_eq!(text, "first\nabcdefghijk\nline\nend");
    assert_eq!(grid.bottom(), grid.term.history_size());
}

#[test]
fn widening_wrapped_rows_keeps_history_and_the_soft_wrap_at_the_boundary() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.resize(Size {
        rows: 4,
        cols: 8,
        ..SIZE
    });
    grid.advance(b"first\r\nabcdefghijk\r\n123456789\r\nlast");
    assert_eq!(grid.term.history_size(), 2);
    grid.resize(Size {
        rows: 8,
        cols: 16,
        ..SIZE
    });
    assert_eq!(grid.term.history_size(), 2);
    assert_eq!(grid.term.grid()[Line(0)][Column(0)].c, 'i');
    // ConPTY starts its repaint with the remainder of the wrapped line.
    grid.advance(b"\x1b[Hijk\x1b[K\r\n123456789\x1b[K\r\nlast\x1b[K");
    let text = grid.term.bounds_to_string(
        Point::new(Line(-2), Column(0)),
        Point::new(Line(2), Column(3)),
    );
    assert_eq!(text, "first\nabcdefghijk\n123456789\nlast");
}

#[test]
fn early_prompt_and_late_ready_preserve_the_saved_directory() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("offline");
    for take_before_prompt in [false, true] {
        let (grid, _rx) = test_grid(Theme::Pine);
        let mut session = test_session(grid);
        session.status = Status::Starting;
        let launch = session.signal.launch(missing.to_str().unwrap()).unwrap();
        if take_before_prompt {
            assert!(session.take_changes().warning.is_none());
        }
        // A child can write OSC 9;9 before CreateProcess returns to the PTY
        // control thread. The UI can consume it before the ready callback.
        let mut marker = DirectoryMarker::default();
        let home = shell::home();
        marker.feed(format!("\x1b]9;9;{home}\x07").as_bytes(), &session.signal);
        let changes = session.take_changes();
        assert!(changes.cwd.is_none());
        assert!(changes.warning.is_none());
        assert_eq!(session.temporary_directory.as_deref(), Some(home.as_str()));

        let path = dir.path().to_str().unwrap();
        marker.feed(format!("\x1b]9;9;{path}\x07").as_bytes(), &session.signal);
        assert_eq!(session.take_changes().cwd.as_deref(), Some(path));
        assert!(session.temporary_directory.is_none());
        session.signal.ready(launch.warning);
        assert!(session.take_changes().warning.is_some());
        assert!(session.temporary_directory.is_none());
        assert_eq!(session.status, Status::Running);
    }
}

#[test]
fn missing_drive_does_not_replace_a_saved_project_with_home() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("offline");
    let pane = Pane {
        id: 1,
        shell: Shell::Cmd,
        cwd: project.to_string_lossy().into_owned(),
    };
    let (mut s, _worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    until(&mut s, |s, ch| {
        assert!(ch.cwd.is_none());
        s.temporary_directory.is_some() && screen(s).contains('>')
    });
    s.type_input("echo MYSHELL_TEMP_OK\r");
    let mut output = false;
    until(&mut s, |s, ch| {
        assert!(ch.cwd.is_none());
        output |= ch.output;
        output && screen(s).matches("MYSHELL_TEMP_OK").count() >= 2
    });
    s.type_input(format!("cd /d \"{}\"\r", dir.path().display()));
    until(&mut s, |s, ch| {
        s.temporary_directory.is_none() && ch.cwd.as_deref() == dir.path().to_str()
    });
    s.type_input("exit 0\r");
    until(&mut s, |s, _| matches!(s.status, Status::Exited(0)));
    std::fs::create_dir(&project).unwrap();
    let (mut retry, _retry_worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    until(&mut retry, |s, ch| {
        s.temporary_directory.is_none() && ch.cwd.as_deref() == project.to_str()
    });
    retry.type_input("exit 0\r");
    until(&mut retry, |s, _| matches!(s.status, Status::Exited(0)));
}

#[test]
#[ignore = "starts installed interactive profiles"]
fn powershell_conpty() {
    round_trip(Shell::PowerShell51);
}

#[test]
#[ignore = "requires PowerShell 7"]
fn pwsh_conpty() {
    round_trip(Shell::Pwsh);
}

#[test]
#[ignore = "requires Git for Windows"]
fn git_bash_conpty() {
    round_trip(Shell::GitBash);
}

#[test]
#[ignore = "requires Git for Windows"]
fn git_bash_background_job_is_distinct_from_prompt_helpers() {
    let pane = Pane {
        id: 1,
        shell: Shell::GitBash,
        cwd: String::new(),
    };
    let (mut s, _worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    until(&mut s, |_, ch| ch.cwd.is_some());
    s.type_input(" sleep 2 &\r");
    until(&mut s, |_, ch| ch.cwd.is_some());
    check_background_job(&mut s);
}

#[test]
#[ignore = "requires WSL with a Bash distro"]
fn wsl_conpty() {
    use alacritty_terminal::vte::ansi::{Color, NamedColor};
    let shell = Shell::installed()
        .into_iter()
        .find(|s| matches!(s, Shell::Wsl(_)))
        .unwrap();
    let pane = Pane {
        id: 1,
        shell,
        cwd: "/tmp".into(),
    };
    let (mut s, _worker) = Session::start(0, &pane, SIZE, Theme::Night.palette()).unwrap();
    until(&mut s, |_, ch| ch.cwd.as_deref() == Some("/tmp"));
    assert_eq!(Session::busy_panes([&s]), HashSet::new());
    s.type_input(" read -r -p 'WAIT''_HERE' value\r");
    until(&mut s, |s, _| screen(s).contains("WAIT_HERE"));
    assert_eq!(Session::busy_panes([&s]), HashSet::from([pane.id]));
    s.type_input("\r");
    until(&mut s, |_, ch| ch.cwd.is_some());
    assert_eq!(Session::busy_panes([&s]), HashSet::new());
    s.type_input(" sleep 2 &\r");
    until(&mut s, |_, ch| ch.cwd.is_some());
    check_background_job(&mut s);
    // Force the same directory marker on all filesystems, including those
    // with Linux permissions. Only this one command gets the test LS_COLORS.
    s.type_input(
        " LS_COLORS='di=34;42:ow=34;42:tw=34;42:st=34;42' command ls -d --color=always /tmp\r",
    );
    until(&mut s, |s, _| {
        s.frame().cells.iter().any(|c| {
            c.c == 't'
                && c.fg == Color::Named(NamedColor::Blue)
                && c.bg == Color::Named(NamedColor::Green)
        })
    });
    s.type_input("cd /usr\r");
    until(&mut s, |_, ch| ch.cwd.as_deref() == Some("/usr"));
    s.type_input("exit 0\r");
    until(&mut s, |s, _| matches!(s.status, Status::Exited(0)));
}

#[test]
fn fragmented_directory_markers_do_not_depend_on_osc_titles() {
    let (tx, _rx) = mpsc::channel();
    let signal = Signal {
        id: 1,
        hwnd: 0,
        shell: Shell::Wsl("Ubuntu".into()),
        pending: AtomicU8::new(0),
        changes: Mutex::default(),
        command: Mutex::default(),
        input: tx.into(),
    };
    let mut marker = DirectoryMarker::default();
    for byte in "test\x1b]9;9;/tmp/中文 子目录\x1b\\\x1b]0;other title\x07".as_bytes() {
        marker.feed(&[*byte], &signal);
    }
    assert_eq!(
        signal.changes.lock().unwrap().cwd.take().as_deref(),
        Some("/tmp/中文 子目录")
    );
    marker.feed(b"\x1b]0;/other\x07\x1b]9;9;relative\x07", &signal);
    assert_eq!(signal.changes.lock().unwrap().cwd.take(), None);
    marker.feed(b"\x1b]9;9;/home\x07", &signal);
    assert_eq!(
        signal.changes.lock().unwrap().cwd.take().as_deref(),
        Some("/home")
    );

    // A partial escape, neighboring SGR or the ST terminator may straddle
    // the read boundary. Never treat ordinary text as part of a prefix.
    let log = "text]9;9;/bad\x07\x1b[31mred\x1b[0m\x1b\x1b]9;9;/test/中 文\x1b\\tail\x1b[0m";
    for split in 0..=log.len() {
        let mut marker = DirectoryMarker::default();
        let (a, b) = log.as_bytes().split_at(split);
        marker.feed(a, &signal);
        marker.feed(b, &signal);
        assert_eq!(
            signal.changes.lock().unwrap().cwd.take().as_deref(),
            Some("/test/中 文"),
            "split at {split}"
        );
        assert_eq!(marker.matched, 0);
    }
}

fn test_grid(theme: Theme) -> (Grid, mpsc::Receiver<Option<Vec<u8>>>) {
    let (input, rx) = mpsc::channel();
    let signal = Arc::new(Signal {
        id: 1,
        hwnd: 0,
        shell: Shell::Cmd,
        pending: AtomicU8::new(0),
        changes: Mutex::default(),
        command: Mutex::default(),
        input: input.into(),
    });
    (
        Grid::new(Config::default(), SIZE, signal, theme.palette()),
        rx,
    )
}

fn test_session(grid: Grid) -> Session {
    let size = grid.size;
    Session {
        signal: grid.signal.clone(),
        grid: Arc::new(Mutex::new(grid)),
        control: Control::new(size.cols, size.rows).unwrap(),
        size,
        status: Status::Running,
        unread: false,
        temporary_directory: None,
    }
}

#[test]
fn local_wakeups_only_mark_output_when_a_pty_read_joins_the_batch() {
    let (grid, _rx) = test_grid(Theme::Pine);
    let mut session = test_session(grid);
    session.signal.ready(None);
    assert!(!session.take_changes().output);
    session.select_all();
    session.type_input("x");
    assert!(!session.has_selection());
    assert!(!session.take_changes().output);
    session.type_input("\r");
    assert!(!session.take_changes().output);

    // Both orderings must retain one output mark until the UI consumes it.
    session.signal.notify();
    session.signal.notify_output();
    assert!(session.take_changes().output);
    assert!(!session.take_changes().output);
    session.signal.notify_output();
    session.signal.notify_output();
    session.signal.notify();
    assert!(session.take_changes().output);
    assert!(!session.take_changes().output);
}

#[test]
fn vt_palette_queries_see_runtime_overrides_resets_and_live_theme_changes() {
    let (mut grid, rx) = test_grid(Theme::Linen);
    let read = || String::from_utf8(rx.try_recv().unwrap().unwrap()).unwrap();
    grid.advance(b"\x1b]11;?\x07");
    assert_eq!(read(), "\x1b]11;rgb:fbfb/f9f9/f3f3\x07");
    for chunk in b"\x1b]4;4;#336699\x1b\\\x1b]4;4;?\x1b\\".chunks(2) {
        grid.advance(chunk);
    }
    assert_eq!(read(), "\x1b]4;4;rgb:3333/6666/9999\x1b\\");
    grid.palette = Theme::Ayu.palette();
    grid.palette.ink = 0xabcdef;
    grid.advance(b"\x1b]10;?\x07\x1b]11;#123456\x07\x1b]11;?\x07\x1b]111\x07\x1b]11;?\x07");
    assert_eq!(read(), "\x1b]10;rgb:abab/cdcd/efef\x07");
    assert_eq!(read(), "\x1b]11;rgb:1212/3434/5656\x07");
    assert_eq!(read(), "\x1b]11;rgb:1010/1414/1c1c\x07");
    grid.advance(b"\x1b]4;4;?\x07\x1b]104;4\x07\x1b]4;4;?\x07");
    assert_eq!(read(), "\x1b]4;4;rgb:3333/6666/9999\x07");
    assert_eq!(read(), "\x1b]4;4;rgb:5959/c2c2/ffff\x07");
    assert!(rx.try_recv().is_err());
}

#[test]
fn queries_stay_ordered_at_every_osc_read_boundary() {
    for terminator in ["\x07", "\x1b\\"] {
        let input = format!(
            "C:\\work\\file\x1b]11;#112233{terminator}\x1b]11;?{terminator}\x1b]111{terminator}\x1b]11;?{terminator}"
        );
        for split in 0..=input.len() {
            let (mut grid, rx) = test_grid(Theme::Linen);
            let (a, b) = input.as_bytes().split_at(split);
            grid.advance(a);
            grid.advance(b);
            let replies: Vec<_> = rx
                .try_iter()
                .flatten()
                .map(|v| String::from_utf8(v).unwrap())
                .collect();
            assert_eq!(
                replies,
                [
                    format!("\x1b]11;rgb:1111/2222/3333{terminator}"),
                    format!("\x1b]11;rgb:fbfb/f9f9/f3f3{terminator}")
                ],
                "split {split}"
            );
        }
    }
}

#[test]
fn sgr_and_indexed_writable_directories_use_the_same_visible_colors() {
    use alacritty_terminal::vte::ansi::{Color, NamedColor};

    use crate::cell_colors::CellColors;
    use crate::theme::contrast;
    let (mut grid, _) = test_grid(Theme::Linen);
    grid.advance(b"\x1b[34;42ms\x1b[0;38;5;4;48;5;2mr\x1b[0mc");
    let frame = grid.term.renderable_content();
    let mut colors = CellColors::new(&grid.palette, frame.colors, false);
    let pairs: Vec<_> = frame
        .display_iter
        .take(3)
        .map(|item| {
            let c = item.cell;
            colors.resolve(c.fg, c.bg, c.flags, c.c)
        })
        .collect();
    assert_eq!(pairs[0], pairs[1]);
    assert!(contrast(pairs[0].fg, pairs[0].bg) >= 4.5);
    assert_eq!(pairs[2].bg, grid.palette.paper);
    assert_eq!(
        grid.term
            .renderable_content()
            .display_iter
            .next()
            .unwrap()
            .cell
            .bg,
        Color::Named(NamedColor::Green)
    );
}

#[test]
fn vte_full_screen_truecolor_and_wide_cells() {
    use alacritty_terminal::term::cell::Flags;
    use alacritty_terminal::vte::ansi::{Color, Rgb};
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.advance(b"primary\x1b[?1049h\x1b[?1006h\x1b[?2004h\x1b[H");
    assert!(
        grid.term
            .mode()
            .contains(TermMode::ALT_SCREEN | TermMode::SGR_MOUSE | TermMode::BRACKETED_PASTE)
    );
    let text = "\x1b[38;2;23;95;190m中e\u{301}";
    for bytes in text.as_bytes().chunks(2) {
        grid.advance(bytes);
    }
    let contents = grid.term.renderable_content();
    let first: Vec<_> = contents
        .display_iter
        .take(3)
        .map(|item| item.cell.clone())
        .collect();
    assert_eq!(first[0].c, '中');
    assert!(first[0].flags.contains(Flags::WIDE_CHAR));
    assert!(first[1].flags.contains(Flags::WIDE_CHAR_SPACER));
    assert_eq!(
        first[0].fg,
        Color::Spec(Rgb {
            r: 23,
            g: 95,
            b: 190
        })
    );
    assert_eq!(first[2].zerowidth(), Some(&['\u{301}'][..]));
    grid.advance(b"\x1b[?1049l");
    assert!(!grid.term.mode().contains(TermMode::ALT_SCREEN));
    assert_eq!(
        grid.term
            .renderable_content()
            .display_iter
            .take(7)
            .map(|item| item.cell.c)
            .collect::<String>(),
        "primary"
    );
}

#[test]
#[ignore = "requires Git for Windows with Vim"]
fn vim_in_git_bash_enters_and_leaves_alternate_screen() {
    let dir = tempfile::tempdir().unwrap();
    let pane = Pane {
        id: 1,
        shell: Shell::GitBash,
        cwd: dir.path().to_string_lossy().into_owned(),
    };
    let (mut s, _worker) = Session::start(0, &pane, SIZE, Theme::Pine.palette()).unwrap();
    until(&mut s, |_, ch| ch.cwd.is_some());
    s.type_input("vim -Nu NONE -i NONE -n --noplugin\r");
    until(&mut s, |s, _| s.mode().contains(TermMode::ALT_SCREEN));
    assert_eq!(Session::busy_panes([&s]), HashSet::from([pane.id]));
    s.type_input("imyshell Vim");
    until(&mut s, |s, _| screen(s).contains("myshell Vim"));
    s.type_input("\x1b:q!\r");
    until(&mut s, |s, _| !s.mode().contains(TermMode::ALT_SCREEN));
    s.type_input("exit 0\r");
    until(&mut s, |s, _| matches!(s.status, Status::Exited(0)));
}

#[test]
fn link_hit_tests_use_cells_not_bytes_and_respect_osc8() {
    use crate::links::{Sample, Target};
    let (mut grid, _rx) = test_grid(Theme::Ayu);
    grid.advance("│ 访问地址   http://127.0.0.1:8090/ (本机) │\r\n".as_bytes());
    grid.advance(
        "\x1b]8;;https://example.org/doc?a=1\x1b\\打开文档\x1b]8;;\x1b\\ 其他\r\n".as_bytes(),
    );
    grid.advance(b"\x1b]8;;javascript:bad\x07http://example.org\x1b]8;;\x07\r\n");
    grid.advance("提示 ./文档/目录\r\n".as_bytes());
    grid.advance(b"\x1b[8mhttp://hidden.example.com/\x1b[m");
    let at = |x, y| Sample::read(grid.term.grid(), x, y).and_then(Sample::find);
    let url = "http://127.0.0.1:8090/";
    for i in 13..13 + url.len() {
        let link = at(i, 0).unwrap();
        assert_eq!(link.target, Target::Web(url.into()));
        assert_eq!(link.cells, 13..13 + url.len());
    }
    assert!(at(12, 0).is_none());
    assert!(at(13 + url.len(), 0).is_none());
    for i in 0..8 {
        let link = at(i, 1).unwrap();
        assert_eq!(
            link.target,
            Target::Web("https://example.org/doc?a=1".into())
        );
        assert_eq!(link.cells, 88..96);
    }
    assert!(at(8, 1).is_none());
    assert!(at(0, 2).is_none());
    assert_eq!(
        at(15, 3).unwrap().target,
        Target::Path("./文档/目录".into())
    );
    assert!(at(12, 4).is_none());
}

#[test]
fn wrapped_links_survive_scrolling_and_do_not_cross_hard_breaks() {
    use crate::links::Sample;
    let (mut grid, _rx) = test_grid(Theme::Ayu);
    let url = format!(
        "https://example.com/search?x={}&tag=rust#here",
        "a".repeat(97)
    );
    grid.advance(
        format!(
            "{}{}\r\nanother.txt\r\n{}",
            " ".repeat(79),
            url,
            "\r\n".repeat(27)
        )
        .as_bytes(),
    );
    grid.term.scroll_display(Scroll::Top);
    let sample = |x, y| Sample::read(grid.term.grid(), x, y).unwrap().find();
    for (x, y) in [(79, 0), (87, 0), (0, 1), (87, 1), (4, 2)] {
        let link = sample(x, y).unwrap();
        assert_eq!(link.target.text(), url);
        assert_eq!(link.cells, 79..79 + url.len());
    }
    assert_eq!(sample(1, 3).unwrap().target.text(), "another.txt");
    grid.term.scroll_display(Scroll::Delta(-1));
    let link = Sample::read(grid.term.grid(), 1, 0)
        .unwrap()
        .find()
        .unwrap();
    assert_eq!(link.target.text(), url);
    assert_eq!(link.cells, 0..url.len() - 9);
}

#[test]
fn links_include_ansi_directory_names_without_extensions() {
    use crate::links::{Sample, Target};
    let (mut grid, _rx) = test_grid(Theme::Linen);
    grid.advance("\x1b[1;34mtools\x1b[m  \x1b[34;42mMy 项目\x1b[m\r\n".as_bytes());
    grid.advance(b"\x1b[44;97msrc\x1b[m   normal log\r\n");
    grid.advance(b"\x1b[1;34mhttp://127.0.0.1:8090/\x1b[m");
    let at = |x, y| Sample::read(grid.term.grid(), x, y).and_then(Sample::find);
    assert_eq!(at(0, 0).unwrap().target, Target::Path("tools".into()));
    assert!(at(5, 0).is_none());
    for x in 7..14 {
        let link = at(x, 0).unwrap();
        assert_eq!(link.target, Target::Path("My 项目".into()));
        assert_eq!(link.cells, 7..14);
    }
    assert_eq!(at(1, 1).unwrap().target, Target::Path("src".into()));
    assert!(at(6, 1).is_none());
    assert!(matches!(at(9, 2).unwrap().target, Target::Web(_)));
}

#[test]
fn repeated_search_misses_follow_the_query_and_not_the_selection() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.advance("Header\r\nǅA\r\nexample".as_bytes());
    let session = test_session(grid);
    let missing = |q| session.grid.lock().unwrap().search.known_miss(q);
    assert!(!session.find("examples", false, false));
    assert!(missing("examples"));
    assert!(missing("examples123"));
    assert!(!missing("example"));
    assert!(!missing("examplesA"));
    session.select_all();
    assert!(session.has_selection());
    assert!(!session.find("examples123", true, true));
    assert!(!session.has_selection());
    assert!(!session.find("examples", true, true));
    assert!(session.find("example", false, true));
    assert_eq!(session.selected().as_deref(), Some("example"));

    // The titlecase letter folds to ǆ, but adding an uppercase letter
    // makes the complete query case sensitive, restoring the exact match.
    assert!(!session.find("ǅ", true, false));
    assert!(session.find("ǅA", false, true));
    assert_eq!(session.selected().as_deref(), Some("ǅA"));
}

#[test]
fn search_misses_expire_on_output_sync_screen_switch_and_reflow() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.advance(b"main");
    let mut session = test_session(grid);
    let append = |s: &Session, bytes: &[u8]| s.grid.lock().unwrap().advance(bytes);
    assert!(!session.find("next", true, false));
    append(&session, b"\r\nnext");
    assert!(session.find("next", false, true));
    append(&session, b"\x1b[?2026h\r\nsync");
    assert!(!session.find("sync", true, false));
    session.grid.lock().unwrap().flush_sync();
    assert!(session.find("sync", true, true));
    assert!(!session.find("alternate", true, false));
    append(&session, b"\x1b[?1049h\x1b[Halternate");
    assert!(session.find("alternate", true, true));
    assert!(!session.find("main", true, true));
    append(&session, b"\x1b[?1049l");
    assert!(session.find("main", false, true));

    let miss = |s: &Session| s.grid.lock().unwrap().search.known_miss("absent");
    assert!(!session.find("absent", true, false));
    assert!(miss(&session));
    session.resize(Size { cols: 32, ..SIZE });
    assert!(!miss(&session));
    assert!(!session.find("absent", true, false));
    session.set_history_limit(100);
    assert!(!miss(&session));
    assert!(!session.find("absent", true, false));
    session.clear_history();
    assert!(!miss(&session));
}

#[test]
fn find_traverses_short_wraps_after_widening_in_both_directions() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.resize(Size {
        rows: 4,
        cols: 8,
        ..SIZE
    });
    grid.advance("A中b\r\n1234567A中b\r\nlast\r\nA中b\r\nend".as_bytes());
    // Make the first half of the wrapped line the last history row.
    assert_eq!(grid.term.history_size(), 2);
    let size = Size {
        rows: 4,
        cols: 16,
        ..SIZE
    };
    grid.resize(size);
    let session = test_session(grid);
    session.scroll(Scroll::Top);
    for (forward, expected) in [(true, -2), (true, -1), (true, 2), (false, -1), (false, -2)] {
        assert!(session.find("a中b", forward, true));
        assert_eq!(
            session.frame().selection.unwrap().start.line,
            Line(expected)
        );
        assert_eq!(session.selected().as_deref(), Some("A中b"));
    }
    assert!(session.find("7A中", false, false));
    assert_eq!(session.selected().as_deref(), Some("7A中"));
    assert!(!session.find("A中B", true, false));
    assert!(!session.find("blast", false, false));
    session.grid.lock().unwrap().advance(b"\r\nnext");
    assert!(session.find("67A中b", true, false));
    assert_eq!(session.frame().selection.unwrap().start.line, Line(-2));
    assert_eq!(session.selected().as_deref(), Some("67A中b"));
    session.clear_history();
    assert!(!session.find("67A中b", true, false));
}

#[test]
fn joined_url_uses_the_same_coordinates_for_drawing_links_and_selection() {
    let (mut grid, _) = test_grid(Theme::Pine);
    let narrow = Size {
        cols: 16,
        rows: 3,
        ..SIZE
    };
    let wide = Size {
        cols: 40,
        rows: 4,
        ..SIZE
    };
    grid.resize(narrow);
    let url = "https://example.com/help";
    grid.advance(format!("header\r\n{url}\r\nnext\r\nend").as_bytes());
    grid.resize(wide);
    let session = test_session(grid);
    let f = session.frame();
    assert_eq!((f.history, f.offset), (0, 0));
    assert_eq!(screen(&session), format!("header\n{url}\nnext\nend"));
    assert_eq!(f.point(3, 3), f.cursor.point);
    for col in [2, 17, url.len() - 1] {
        let link = session.link(col, 1).unwrap();
        assert_eq!(link.target.text(), url);
        assert_eq!(link.cells, f.cols..f.cols + url.len());
    }
    session.select(0, 1, Side::Left, Some(SelectionType::Simple));
    session.select(url.len() - 1, 1, Side::Right, None);
    assert_eq!(session.selected().as_deref(), Some(url));
    assert!(session.find("end", false, false));
    assert_eq!(session.frame().offset, 0);
    assert_eq!(session.selected().as_deref(), Some("end"));
    session
        .grid
        .lock()
        .unwrap()
        .advance(b"\r\nnew1\r\nnew2\r\nnew3");
    session.scroll(Scroll::Top);
    for (col, row) in [(2, 1), (15, 1), (0, 2), (7, 2)] {
        let link = session.link(col, row).unwrap();
        assert_eq!(link.target.text(), url);
        assert!(link.contains(f.cols + 15));
        assert!(!link.contains(f.cols + 16));
        assert!(link.contains(f.cols * 2));
    }
    assert!(session.link(16, 1).is_none());
    session.scroll(Scroll::Delta(-2));
    let link = session.link(0, 0).unwrap();
    assert_eq!(link.target.text(), url);
    assert_eq!(link.cells, 0..url.len() - narrow.columns());
}

#[test]
fn widening_preserves_spaces_before_soft_wrap_in_display_selection_and_search() {
    for value in ["1234567 89", "12345   89", "        89", "1234中  89"] {
        let (mut grid, _) = test_grid(Theme::Pine);
        grid.resize(Size {
            cols: 8,
            rows: 3,
            ..SIZE
        });
        grid.advance(format!("header\r\n{value}\r\nnext\r\nend").as_bytes());
        grid.resize(Size {
            cols: 16,
            rows: 4,
            ..SIZE
        });
        let session = test_session(grid);
        let first = session.frame();
        assert_eq!(first.point(1, 8), Point::new(Line(0), Column(0)));
        assert_eq!(first.cells[first.cols + 7].c, ' ');
        assert!(!first.cells[first.cols + 7].flags.contains(Flags::INVERSE));
        session.select(0, 1, Side::Left, Some(SelectionType::Simple));
        session.select(9, 1, Side::Right, None);
        assert_eq!(session.selected().as_deref(), Some(value));
        session.select(7, 1, Side::Left, Some(SelectionType::Simple));
        session.select(8, 1, Side::Right, None);
        assert_eq!(session.selected().as_deref(), Some(" 8"));
        assert!(session.find(value, true, false));
        assert_eq!(session.selected().as_deref(), Some(value));
        for cols in [12, 6, 16] {
            session.grid.lock().unwrap().resize(Size {
                cols,
                rows: 4,
                ..SIZE
            });
            assert!(
                session.find(value, true, false),
                "{value:?} after resize to {cols}"
            );
            assert_eq!(session.selected().as_deref(), Some(value));
        }
        session.grid.lock().unwrap().advance(b"\r\nnew1\r\nnew2");
        assert!(session.find(value, false, false));
        assert_eq!(session.selected().as_deref(), Some(value));
    }
}

#[test]
fn full_history_clear_creates_a_fresh_viewport_even_in_fragmented_reads() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.history_limit = 2;
    grid.term.grid_mut().update_history(2);
    grid.resize(Size { rows: 3, ..SIZE });
    grid.advance(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
    grid.resize(Size { rows: 6, ..SIZE });
    assert_eq!(grid.bottom(), 2);
    grid.advance(b"\x1b[2");
    grid.advance(b"J\x1b[Hnew");
    assert_eq!(grid.bottom(), 0);
    assert_eq!(grid.term.history_size(), 2);
    assert_eq!(screen(&test_session(grid)).trim_end(), "new");
}

#[test]
fn cmd_reflow_keeps_typed_spaces_and_scrolled_url_suffixes() {
    let dir = tempfile::tempdir().unwrap();
    let pane = Pane {
        id: 1,
        shell: Shell::Cmd,
        cwd: dir.path().to_string_lossy().into_owned(),
    };
    let narrow = Size {
        cols: 80,
        rows: 10,
        ..SIZE
    };
    let wide = Size {
        cols: 145,
        rows: 15,
        ..SIZE
    };
    for prefix in [
        format!("ABC {} ", "x".repeat(75)),
        format!("https://example.com/{}", "x".repeat(60)),
    ] {
        assert_eq!(prefix.len(), narrow.columns());
        let text = format!("{prefix}89");
        // The suffix sits in viewport row 0. Leave CMD at a short, fixed
        // input prompt so alignment does not depend on the user's path.
        std::fs::write(
            dir.path().join("reflow.txt"),
            format!("{text}\r\n{}", "next\r\n".repeat(8)),
        )
        .unwrap();
        let (mut session, _worker) =
            Session::start(0, &pane, narrow, Theme::Ayu.palette()).unwrap();
        until(&mut session, |_, ch| ch.cwd.is_some());
        session.type_input("@type reflow.txt & set /p answer=WAIT-\r");
        until(&mut session, |s, _| {
            screen(s).lines().next_back() == Some("WAIT-")
        });
        assert_eq!(screen(&session).lines().next(), Some("89"));
        session.resize(wide);
        session.type_input("READY");
        until(&mut session, |s, _| screen(s).contains("WAIT-READY"));
        let output = screen(&session);
        let row = output.lines().position(|l| l == text).unwrap();
        session.select(0, row, Side::Left, Some(SelectionType::Simple));
        session.select(text.len() - 1, row, Side::Right, None);
        assert_eq!(session.selected().as_ref(), Some(&text));
        session.type_input("\r@for /l %i in (1,1,25) do @echo next-%i\r");
        until(&mut session, |s, _| {
            screen(s).lines().any(|l| l == "next-25")
        });
        assert!(session.find(&text, true, false));
        assert_eq!(session.selected().as_ref(), Some(&text));
        if text.starts_with("https://") {
            let output = screen(&session);
            let row = output
                .lines()
                .position(|l| l.starts_with("https://"))
                .unwrap();
            assert_eq!(session.link(3, row).unwrap().target.text(), text);
        }
        session.type_input("exit 0\r");
        until(&mut session, |s, _| s.status.ended());
    }
}

#[test]
fn combining_marks_and_repeated_search_use_cell_positions_in_both_directions() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.resize(Size {
        cols: 8,
        rows: 5,
        ..SIZE
    });
    let q = "cafe\u{301}\u{327}中文";
    grid.advance(format!("abc{q}\r\n{q}\r\nababababac").as_bytes());
    let session = test_session(grid);
    session.select(3, 0, Side::Left, Some(SelectionType::Simple));
    session.select(3, 1, Side::Right, None);
    let copied = session.selected().unwrap();
    assert_eq!(copied, q);
    for (forward, line) in [(true, 2), (true, 0), (false, 2), (false, 0)] {
        assert!(session.find(&copied, forward, true));
        assert_eq!(session.selected().as_deref(), Some(q));
        assert_eq!(session.frame().selection.unwrap().start.line, Line(line));
    }
    assert!(session.find("cafe", false, false));
    assert!(!session.find("cafe\u{327}\u{301}", false, false));
    for forward in [true, false] {
        assert!(session.find("ababac", forward, false));
        assert_eq!(session.selected().as_deref(), Some("ababac"));
        assert!(!session.find("文cafe", forward, false));
    }
}

#[test]
fn repaint_restores_only_known_wide_character_padding() {
    let (mut grid, _) = test_grid(Theme::Pine);
    grid.advance("12345中abc\r\nend".as_bytes());
    grid.resize(Size {
        cols: 6,
        rows: 6,
        ..SIZE
    });
    let last = grid.term.last_column();
    assert!(
        grid.term.grid()[Line(0)][last]
            .flags
            .contains(Flags::LEADING_WIDE_CHAR_SPACER)
    );
    // The second line contains an actual space before the wide character.
    grid.advance("\x1b[H\x1b[32m12345 中abc\r\n12345 中abc\x1b[m".as_bytes());
    for (line, padded) in [(0, true), (2, false)] {
        let flags = grid.term.grid()[Line(line)][last].flags;
        assert!(flags.contains(Flags::WRAPLINE));
        assert_eq!(flags.contains(Flags::LEADING_WIDE_CHAR_SPACER), padded);
    }
}
