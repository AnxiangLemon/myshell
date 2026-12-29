use super::*;

#[test]
fn picker_lists_four_families_and_only_the_selected_legacy_theme() {
    use Theme::*;
    for &selected in Theme::ALL {
        let mut expected = if selected.light() {
            vec![AyuLight, GitHubLight, Latte, TokyoDay]
        } else {
            vec![Ayu, GitHub, Catppuccin, Tokyo]
        };
        if !expected.contains(&selected) {
            expected.push(selected);
        }
        assert_eq!(selected.choices().collect::<Vec<_>>(), expected);
    }
}

#[test]
fn saved_legacy_themes_keep_independent_colors_after_replacement() {
    let mut a: Appearance = serde_json::from_value(serde_json::json!({
        "theme": "Pine",
        "alternate_theme": "Linen",
        "follow_system": true,
        "colors": {
            "Pine": { "accent": 0x114466 },
            "Linen": { "accent": 0x225577 },
            "Sky": { "accent": 0x336688 },
            "GitHub": { "accent": 0x447799 }
        }
    }))
    .unwrap();
    assert_eq!(a.current(false), Theme::Pine);
    assert_eq!(a.current(true), Theme::Linen);
    assert_eq!(a.for_light(false).choices().last(), Some(Theme::Pine));
    assert_eq!(a.for_light(true).choices().last(), Some(Theme::Linen));
    assert!(!a.for_light(true).choices().any(|t| t == Theme::Sky));
    a.choose(Theme::GitHub);
    assert_eq!(a.for_light(false).choices().count(), 4);
    assert_eq!(a.current(true), Theme::Linen);
    a.choose(Theme::AyuLight);

    let saved: Appearance = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
    assert_eq!(saved.current(false), Theme::GitHub);
    assert_eq!(saved.current(true), Theme::AyuLight);
    assert_eq!(saved.for_light(true).choices().count(), 4);
    assert_eq!(saved.palette(Theme::Pine).accent, 0x114466);
    assert_eq!(saved.palette(Theme::Linen).accent, 0x225577);
    assert_eq!(saved.palette(Theme::Sky).accent, 0x336688);
    assert_eq!(saved.palette(Theme::GitHub).accent, 0x447799);
}

#[test]
fn featured_ansi_text_is_readable_without_contrast_correction() {
    for theme in Theme::Ayu.choices().chain(Theme::AyuLight.choices()) {
        let p = theme.palette();
        for slot in (1..=6).chain(8..=14) {
            let ratio = contrast(p.ansi[slot], p.paper);
            assert!(ratio >= 4.5, "{theme:?} ANSI {slot}: {ratio:.2}");
        }
    }
}

#[test]
fn text_and_shell_labels_stay_legible_across_themes() {
    for theme in Theme::ALL {
        let p = theme.palette();
        for black in [p.ansi[0], p.ansi[8]] {
            assert!(
                luminance(black) < luminance(p.ansi[7]),
                "ANSI black and white: {theme:?}"
            );
        }
        assert!(
            luminance(p.ansi[7]) < luminance(p.ansi[15]),
            "ANSI white ramp: {theme:?}"
        );
        assert!(
            contrast(p.ansi[0], p.ansi[15]) >= 4.5,
            "ANSI 30;107: {theme:?}"
        );
        assert!(
            luminance(p.side) < luminance(p.bg),
            "{theme:?} sidebar must be recessed below terminal bg"
        );
        if !p.light {
            assert!(
                luminance(p.bg) < luminance(p.panel),
                "{theme:?} panel must be lighter than terminal bg"
            );
        }
        for surface in [p.bg, p.panel, p.side] {
            assert!(contrast(p.fg, surface) >= 4.5, "{theme:?} primary text");
            assert!(
                contrast(p.muted, surface) >= 4.5,
                "{theme:?} secondary text"
            );
        }
        assert!(
            contrast(p.on_accent(), p.accent) >= 4.5,
            "{theme:?} primary"
        );
        for fill in p.ansi {
            let ink = legible(p.ansi[15], fill, 4.5);
            assert!(contrast(ink, fill) >= 4.5, "{theme:?} {ink:x} on {fill:x}");
        }
    }
}

#[test]
fn ansi_edits_persist_per_preset_and_reset_separately_from_ui_colors() {
    let mut a = Appearance::default();
    let theme = Theme::Linen;
    let default = theme.palette();
    a.customize(theme, Role::Accent, Some(0x114466));
    let basic = a.clone();
    for i in 0..16 {
        a.customize(theme, Role::Ansi(i), Some(0xab0000 + i as u32));
    }
    let mut saved: Appearance = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
    let p = saved.palette(theme);
    assert_eq!(p.ui, default.ui);
    assert_eq!(saved.palette(Theme::Ayu).ansi, Theme::Ayu.palette().ansi);
    for i in 0..16 {
        assert_eq!(p.indexed(i), 0xab0000 + i as u32);
    }
    saved.reset_ansi(theme);
    assert_eq!(saved, basic);
    a.reset(theme);
    assert_eq!(a.palette(theme).accent, default.accent);
    assert_eq!(a.palette(theme).ansi, p.ansi);
    a.reset_ansi(theme);
    assert!(a.colors.is_empty());
}

#[test]
fn appearance_remembers_both_tones_and_per_preset_colors() {
    let mut a = Appearance::default();
    assert_eq!(a.mode(), Mode::Dark);
    a.choose(Theme::Catppuccin);
    a.set_mode(Mode::Light);
    assert_eq!(a.theme, Theme::Latte);
    a.choose(Theme::Linen);
    a.customize(Theme::Linen, Role::Accent, Some(0x2c538e));
    a.set_mode(Mode::System);
    assert_eq!(a.current(false), Theme::Catppuccin);
    assert_eq!(a.current(true), Theme::Linen);
    assert_eq!(a.palette(a.current(true)).accent, 0x2c538e);
    assert_eq!(
        a.palette(a.current(false)).accent,
        Theme::Catppuccin.palette().accent
    );
    a.set_mode(Mode::Dark);
    a.set_mode(Mode::Light);
    assert_eq!(a.theme, Theme::Linen);
    a.reset(Theme::Linen);
    assert_eq!(a.palette(a.theme).accent, Theme::Linen.palette().accent);
    assert!(a.colors.is_empty());
    for &t in Theme::ALL {
        assert_ne!(t.light(), t.peer().light());
    }
}

#[test]
fn hex_editor_accepts_only_rgb() {
    assert_eq!(parse_hex(" #3Ac "), Some(0x33aacc));
    assert_eq!(parse_hex("faD685"), Some(0xfad685));
    for text in ["#1", "#80ffffff", "-abc", "++1", "中文", "#12345G", "##af0"] {
        assert_eq!(parse_hex(text), None);
    }
}

#[test]
fn arbitrary_user_accents_keep_their_ui_labels_visible() {
    for theme in Theme::ALL {
        let mut p = theme.palette();
        for accent in [0, 0x777777, 0xffffff, p.panel, p.side, p.fg, p.bg] {
            p.accent = accent;
            assert!(contrast(p.on_accent(), accent) >= 4.5);
            for bg in [p.bg, p.side, p.active(), p.panel] {
                assert!(contrast(p.accent_on(bg), bg) >= 4.5);
            }
        }
    }
}

#[test]
fn extended_ansi_colors_are_independent_of_theme() {
    for theme in Theme::ALL {
        let p = theme.palette();
        assert_eq!(p.indexed(16), 0x000000);
        assert_eq!(p.indexed(196), 0xff0000);
        assert_eq!(p.indexed(231), 0xffffff);
        assert_eq!(p.indexed(232), 0x080808);
        assert_eq!(p.indexed(255), 0xeeeeee);
    }
}
