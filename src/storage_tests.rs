use super::*;
use crate::shell::Shell;
use crate::theme::Theme;
use crate::workspace::{Axis, Window};

fn await_job(writer: &Autosave) {
    let job = writer.job.as_ref().expect("a save was dispatched");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !job.is_finished() {
        assert!(std::time::Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn locked_autosave_coalesces_edits_and_retries_after_the_reader_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let mut store = Store::open(root.clone()).unwrap();
    let mut ws = Workspace::new(Shell::Cmd);
    store.save(&ws).unwrap();
    let reader = Connection::open(root.join("state/workspace.sqlite3")).unwrap();
    reader
        .execute_batch("BEGIN; SELECT * FROM snapshots")
        .unwrap();
    let mut writer = Autosave::new(store);
    ws.groups[0].name = "first".into();
    writer.request();
    assert!(!writer.poll(&ws).unwrap());
    for n in 1..=40 {
        ws.groups[0].name = format!("edit {n}");
        writer.request();
    }
    await_job(&writer);
    assert!(!writer.poll(&ws).unwrap());
    await_job(&writer);
    assert!(!writer.dirty);
    assert!(Store::open(root.clone()).is_err());
    reader.execute_batch("COMMIT").unwrap();
    // No more edits arrive. A timer tick alone must retry the latest state.
    writer.poll(&ws).unwrap();
    await_job(&writer);
    writer.poll(&ws).unwrap();
    assert_eq!(writer.poll_after_ms(), None);
    assert_eq!(
        reader
            .query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    drop(writer);
    assert_eq!(
        Store::open(root).unwrap().restore().unwrap(),
        Some((ws, None))
    );
}

#[test]
fn persistent_read_lock_warns_once_and_a_success_rearms_the_notice() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().to_owned()).unwrap();
    let mut ws = Workspace::new(Shell::Cmd);
    store.save(&ws).unwrap();
    let reader = Connection::open(dir.path().join("state/workspace.sqlite3")).unwrap();
    let mut writer = Autosave::new(store);
    for name in ["one", "two"] {
        reader
            .execute_batch("BEGIN; SELECT * FROM snapshots")
            .unwrap();
        ws.groups[0].name = name.into();
        assert!(writer.request());
        assert!(!writer.poll(&ws).unwrap());
        await_job(&writer);
        assert!(!writer.poll(&ws).unwrap());
        assert_eq!(writer.poll_after_ms(), Some(500));
        await_job(&writer);
        // Age the pending retry instead of keeping a real database locked for 30s.
        writer.retry = Retry::Waiting(Instant::now() - Duration::from_secs(5));
        assert!(writer.poll(&ws).unwrap());
        assert_eq!(writer.poll_after_ms(), Some(1000));
        assert!(!writer.request());
        await_job(&writer);
        assert!(!writer.poll(&ws).unwrap());
        writer.retry = Retry::Warned(Instant::now() - Duration::from_secs(30));
        assert_eq!(writer.poll_after_ms(), Some(5000));
        await_job(&writer);
        reader.execute_batch("COMMIT").unwrap();
        assert!(!writer.poll(&ws).unwrap());
        await_job(&writer);
        assert!(!writer.poll(&ws).unwrap());
        assert_eq!(writer.poll_after_ms(), None);
    }
}

#[test]
fn a_failed_thread_start_keeps_the_latest_edit_and_reports_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let mut writer = Autosave::new(Store::open(root.clone()).unwrap());
    let ws = Workspace::new(Shell::Cmd);
    writer.request();
    let failed = || Err(std::io::Error::other("no thread"));
    assert!(
        writer
            .started(failed())
            .unwrap_err()
            .to_string()
            .contains("no thread")
    );
    assert_eq!(writer.poll_after_ms(), Some(1000));
    assert!(!writer.request());
    writer.started(failed()).unwrap();
    assert_eq!(writer.poll_after_ms(), Some(1000));
    assert!(Store::open(root.clone()).is_err());
    assert!(!writer.poll(&ws).unwrap());
    await_job(&writer);
    assert!(!writer.poll(&ws).unwrap());
    assert_eq!(writer.poll_after_ms(), None);
    drop(writer);
    assert_eq!(
        Store::open(root).unwrap().restore().unwrap(),
        Some((ws, None))
    );
}

#[test]
fn final_save_wins_even_when_reverting_an_in_flight_change() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let mut store = Store::open(root.clone()).unwrap();
    let ws = Workspace::new(Shell::Cmd);
    store.save(&ws).unwrap();
    let mut writer = Autosave::new(store);
    writer.request();
    writer.poll(&Workspace::new(Shell::Pwsh)).unwrap();
    writer.request();
    writer.save(&ws).unwrap();
    assert_eq!(writer.poll_after_ms(), None);
    drop(writer);
    assert_eq!(
        Store::open(root).unwrap().restore().unwrap(),
        Some((ws, None))
    );
}

#[test]
fn failed_writes_are_reported_and_do_not_mark_the_snapshot_as_saved() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let store = Store::open(root.clone()).unwrap();
    let conn = Connection::open(root.join("state/workspace.sqlite3")).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER stop BEFORE INSERT ON snapshots BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
    )
    .unwrap();
    let ws = Workspace::new(Shell::Cmd);
    let mut writer = Autosave::new(store);
    writer.request();
    writer.poll(&ws).unwrap();
    await_job(&writer);
    assert!(
        writer
            .poll(&ws)
            .unwrap_err()
            .to_string()
            .contains("blocked")
    );
    assert_eq!(writer.poll_after_ms(), None);
    writer.retry = Retry::Warned(Instant::now());
    assert!(
        writer
            .save(&ws)
            .unwrap_err()
            .to_string()
            .contains("blocked")
    );
    assert_eq!(writer.poll_after_ms(), Some(1000));
    conn.execute_batch("DROP TRIGGER stop").unwrap();
    writer.save(&ws).unwrap();
    assert_eq!(writer.poll_after_ms(), None);
    drop(writer);
    assert_eq!(
        Store::open(root).unwrap().restore().unwrap(),
        Some((ws, None))
    );
}

#[test]
fn installed_shells_appear_only_on_first_run() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().to_owned()).unwrap();
    let profiles = [Shell::Pwsh, Shell::Cmd, Shell::Wsl("Ubuntu".into())];
    assert!(store.restore().unwrap().is_none());
    let mut ws = Workspace::from_profiles(&profiles);
    assert_eq!(ws.current().current().shell, profiles[0]);
    assert_eq!(
        ws.tabs()
            .map(|t| t.current().shell.clone())
            .collect::<Vec<_>>(),
        profiles
    );
    ws.close_tab(ws.groups[0].tabs[1].id);
    store.save(&ws).unwrap();
    let (restored, _) = store.restore().unwrap().unwrap();
    assert_eq!(restored.tabs().count(), 2);
    assert!(!restored.tabs().any(|t| t.current().shell == Shell::Cmd));
}

#[test]
fn reload_restores_only_intent_and_survives_damaged_head() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let mut store = Store::open(root.clone()).unwrap();
    assert!(
        Store::open(root.clone()).is_err(),
        "a second writer must not overwrite the first"
    );
    let mut ws = Workspace::new(Shell::Pwsh);
    ws.window = Some(Window {
        left: -350,
        top: 40,
        width: 900,
        height: 720,
        maximized: false,
    });
    ws.settings.appearance.theme = Theme::Linen;
    ws.settings.font_size = 19;
    ws.settings.sidebar_width = 278.;
    ws.settings.history_lines = 10000;
    ws.settings.background_mib = 64;
    ws.groups[0].collapsed = true;
    let g = ws.add_group("工具".to_owned());
    ws.add_tab(g, Shell::Cmd, r"D:\My\开发".to_owned());
    ws.split(Axis::Right, Some(Shell::Wsl("Ubuntu".into())));
    ws.split(Axis::Down, Some(Shell::GitBash));
    store.save(&ws).unwrap();
    store.save(&ws).unwrap();
    assert_eq!(
        store
            .conn
            .query_row("SELECT COUNT(*) FROM snapshots", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    store
        .conn
        .execute(
            "INSERT INTO snapshots (format, body) VALUES(?1, '{')",
            [FORMAT],
        )
        .unwrap();
    drop(store);
    let mut store = Store::open(root).unwrap();
    let (after, notice) = store.restore().unwrap().unwrap();
    assert_eq!(ws, after);
    assert!(notice.is_some());
    store.save(&after).unwrap();
    assert_eq!(store.restore().unwrap(), Some((ws, None)));
}

#[test]
fn a_damaged_value_can_fall_back_but_a_future_version_cannot() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().to_owned()).unwrap();
    let workspace = Workspace::new(Shell::Cmd);
    store.save(&workspace).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO snapshots (format, body) VALUES (?1, X'80'), (?1, CAST(X'80' AS TEXT))",
            [FORMAT],
        )
        .unwrap();
    let (recovered, notice) = store.restore().unwrap().unwrap();
    assert_eq!(recovered, workspace);
    assert!(notice.is_some());
    store.save(&recovered).unwrap();
    assert_eq!(store.restore().unwrap(), Some((workspace, None)));
    store
        .conn
        .execute(
            "INSERT INTO snapshots (format, body) VALUES (?1, X'80')",
            [FORMAT + 1],
        )
        .unwrap();
    assert!(store.restore().is_err());
}

#[test]
fn future_format_is_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().to_owned()).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO snapshots (format, body) VALUES(?1, '{}')",
            [FORMAT + 1],
        )
        .unwrap();
    assert!(store.restore().is_err());
}

#[test]
fn only_four_revisions_survive_and_damaged_data_is_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().to_owned()).unwrap();
    let mut ws = Workspace::new(Shell::Cmd);
    for size in 13..20 {
        ws.settings.font_size = size;
        store.save(&ws).unwrap();
    }
    let count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM snapshots", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 4);
    store
        .conn
        .execute("UPDATE snapshots SET body = 'broken'", [])
        .unwrap();
    assert!(store.restore().is_err());
    let unchanged: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM snapshots WHERE body = 'broken'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unchanged, count);
}
