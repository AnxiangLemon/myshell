use super::*;
use crate::theme::Theme;
use crate::workspace::{Axis, Window};

#[test]
fn installed_shells_appear_only_on_first_run() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().to_owned()).unwrap();
    let profiles = [Shell::Pwsh, Shell::Cmd, Shell::Wsl("Ubuntu".into())];
    let (mut ws, _) = store.load(&profiles).unwrap();
    assert_eq!(ws.current().current().shell, profiles[0]);
    assert_eq!(
        ws.tabs()
            .map(|t| t.current().shell.clone())
            .collect::<Vec<_>>(),
        profiles
    );
    ws.close_tab(ws.groups[0].tabs[1].id);
    store.save(&ws).unwrap();
    let (restored, _) = store.load(&profiles).unwrap();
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
    let (mut ws, _) = store.load(&[Shell::Pwsh]).unwrap();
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
    let (after, notice) = store.load(&[Shell::PowerShell51]).unwrap();
    assert_eq!(ws, after);
    assert!(notice.is_some());
    store.save(&after).unwrap();
    assert_eq!(store.load(&[Shell::Cmd]).unwrap(), (ws, None));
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
    assert!(store.load(&[Shell::Cmd]).is_err());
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
    assert!(store.load(&[Shell::Cmd]).is_err());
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
