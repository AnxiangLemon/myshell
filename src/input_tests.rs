use super::*;

#[test]
fn full_screen_apps_receive_their_shortcuts() {
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    for key in [VK_B, VK_P, VK_F, VK_T, VK_V] {
        assert!(application_key(key, ctrl, TermMode::ALT_SCREEN));
        assert!(!application_key(key, ctrl, TermMode::empty()));
        assert!(!application_key(
            key,
            Mods {
                shift: true,
                ..ctrl
            },
            TermMode::ALT_SCREEN
        ));
    }
    assert!(application_key(
        VK_F1,
        Mods::default(),
        TermMode::ALT_SCREEN
    ));
    assert_eq!(
        key_sequence(VK_B, ctrl, TermMode::ALT_SCREEN).as_deref(),
        Some("\x02")
    );
}

#[test]
fn key_mappings_cover_normal_application_and_modified_keys() {
    let plain = Mods::default();
    let ctrl = Mods {
        ctrl: true,
        ..plain
    };
    let none = TermMode::empty();
    assert_eq!(key_sequence(VK_C, ctrl, none).as_deref(), Some("\x03"));
    assert_eq!(key_sequence(VK_UP, plain, none).as_deref(), Some("\x1b[A"));
    assert_eq!(
        key_sequence(VK_UP, plain, TermMode::APP_CURSOR).as_deref(),
        Some("\x1bOA")
    );
    assert_eq!(
        key_sequence(VK_RIGHT, ctrl, none).as_deref(),
        Some("\x1b[1;5C")
    );
    assert_eq!(
        key_sequence(VK_F12, ctrl, none).as_deref(),
        Some("\x1b[24;5~")
    );
    assert_eq!(key_sequence(VK_BACK, plain, none).as_deref(), Some("\x7f"));
    assert!(key_sequence(VK_A, plain, none).is_none());
}

#[test]
fn mouse_protocol_uses_one_based_coordinates_and_distinct_release() {
    let sequence = |release| mouse_sequence(TermMode::SGR_MOUSE, 0, 4, 2, release, Mods::default());
    assert_eq!(sequence(false), b"\x1b[<0;5;3M");
    assert_eq!(sequence(true), b"\x1b[<0;5;3m");
    assert_eq!(
        mouse_sequence(
            TermMode::MOUSE_REPORT_CLICK,
            0,
            4,
            2,
            false,
            Mods::default()
        ),
        b"\x1b[M %#"
    );
}

#[test]
fn unicode_editing_keeps_offsets_at_character_boundaries() {
    let mut text = Text::selected("旧分组".into());
    text.replace("测试 🌙\r\n");
    assert_eq!(text.value, "测试 🌙");
    text.navigate(VK_LEFT, true);
    text.replace("新");
    assert_eq!(text.value, "测试 新");
    text.navigate(VK_HOME, false);
    text.navigate(VK_DELETE, false);
    assert_eq!(text.value, "试 新");
    text.navigate(VK_END, false);
    text.navigate(VK_BACK, false);
    assert_eq!(text.value, "试 ");
    text.replace(&"很长".repeat(200));
    assert!(text.value.len() <= 512 && text.value.is_char_boundary(text.caret));
}
