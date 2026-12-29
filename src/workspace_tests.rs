use super::*;

#[test]
fn legacy_workspaces_preserve_the_existing_history_default() {
    let mut data = serde_json::to_value(Workspace::new(Shell::Cmd)).unwrap();
    let settings = data["settings"].as_object_mut().unwrap();
    settings.remove("history_lines");
    settings.remove("background_mib");
    settings.remove("software_rendering");
    settings.remove("background_image");
    settings.remove("background_opacity");
    let mut ws: Workspace = serde_json::from_value(data).unwrap();
    ws.validate().unwrap();
    assert_eq!(ws.settings.history_lines, 5000);
    assert_eq!(ws.settings.background_mib, 0);
    assert!(ws.settings.software_rendering);
    assert!(ws.settings.background_image.is_empty());
    assert_eq!(ws.settings.background_opacity, 10);
    ws.settings.background_opacity = u8::MAX;
    ws.settings.background_mib = usize::MAX;
    ws.settings.history_lines = usize::MAX;
    ws.validate().unwrap();
    assert_eq!(ws.settings.background_opacity, MAX_OPACITY);
    assert_eq!(ws.settings.history_lines, 5000);
    assert_eq!(ws.settings.background_mib, 0);
}

#[test]
fn tab_titles_prioritize_user_names_and_hide_profile_details() {
    let mut ws = Workspace::new(Shell::Pwsh);
    let group = ws.groups[0].id;
    let first = ws.active;
    let second = ws.add_tab(group, Shell::Wsl("Ubuntu".into()), "~".into());
    let project = ws.add_tab(group, Shell::Cmd, "D:\\work\\示例项目\\".into());
    assert_eq!(ws.tab_title(first).as_deref(), Some("终端 1"));
    assert_eq!(ws.tab_title(second).as_deref(), Some("终端 2"));
    assert!(ws.tab(second).unwrap().matches("ubuntu", 1));
    assert!(ws.tab(second).unwrap().matches("终端 2", 1));
    assert_eq!(ws.tab_title(project).as_deref(), Some("示例项目"));
    ws.current_mut().name = "个人标签".into();
    assert_eq!(ws.window_title(), "个人标签  ·  MyShell");
}

#[test]
fn nested_split_collapse_keeps_identity_and_focus() {
    let mut ws = Workspace::new(Shell::Cmd);
    let first = ws.current().focus;
    assert!(ws.split(Axis::Right, Some(Shell::PowerShell51)));
    let second = ws.current().focus;
    assert!(ws.split(Axis::Down, None));
    assert_eq!(ws.current().current().shell, Shell::PowerShell51);
    ws.current_mut().focus = first;
    ws.close_pane();
    assert_eq!(ws.current().focus, second);
    assert_eq!(ws.current().root.panes().len(), 2);
    ws.close_pane();
    assert_eq!(ws.current().root.panes().len(), 1);
    ws.close_pane();
    assert_ne!(ws.current().focus, first);
    ws.validate().unwrap();
}

#[test]
fn moving_tabs_and_removing_groups_do_not_remove_sessions() {
    let mut ws = Workspace::new(Shell::Cmd);
    let first = ws.active;
    let group = ws.add_group("工作".to_owned());
    let second = ws.add_tab(group, Shell::GitBash, r"D:\My".to_owned());
    ws.move_tab(first, group, Some(second));
    assert_eq!(ws.groups[1].tabs[0].id, first);
    ws.ungroup(group);
    assert_eq!(ws.tabs().count(), 2);
    assert_eq!(ws.active, second);
    ws.close_tab(second);
    assert_eq!(ws.active, first);
    ws.validate().unwrap();
}

#[test]
fn invalid_ids_and_oversized_splits_are_rejected() {
    let mut ws = Workspace::new(Shell::Pwsh);
    for _ in 1..MAX_PANES {
        assert!(ws.split(Axis::Right, None));
    }
    assert!(!ws.split(Axis::Right, None));
    ws.validate().unwrap();
    ws.groups[0].id = ws.active;
    assert!(ws.validate().is_err());
}
