use super::*;
use crate::theme::{Theme, rgb};

fn named(fg: NamedColor, bg: NamedColor, resolver: &mut CellColors<'_>) -> Pair {
    resolver.resolve(Ansi::Named(fg), Ansi::Named(bg), Flags::empty(), 'a')
}

#[test]
fn wsl_other_writable_and_powershell_highlights_on_all_presets() {
    let overrides = Colors::default();
    for t in Theme::ALL {
        let p = t.palette();
        let mut colors = CellColors::new(&p, &overrides, false);
        for (fg, bg) in [
            (NamedColor::Blue, NamedColor::Green),
            (NamedColor::Black, NamedColor::Green),
            (NamedColor::White, NamedColor::Blue),
            (NamedColor::Foreground, NamedColor::Blue),
            (NamedColor::BrightBlack, NamedColor::Background),
            (NamedColor::BrightWhite, NamedColor::Background),
        ] {
            let text = named(fg, bg, &mut colors);
            assert!(contrast(text.fg, text.bg) >= 4.5, "{t:?} {fg:?} on {bg:?}");
            if fg == NamedColor::Blue {
                assert!(rgb(text.bg).g > rgb(text.bg).r, "green marker {t:?}");
                assert!(rgb(text.fg).b > rgb(text.fg).r, "blue directory {t:?}");
            }
        }
        let wsl = named(NamedColor::Blue, NamedColor::Green, &mut colors);
        assert_eq!(
            wsl,
            colors.resolve(Ansi::Indexed(4), Ansi::Indexed(2), Flags::BOLD, '目')
        );
        assert_eq!(
            wsl,
            colors.resolve(Ansi::Indexed(4), Ansi::Indexed(2), Flags::empty(), ' ')
        );
        if *t == Theme::GitHub {
            eprintln!(
                "GitHub Dark 34;42 => #{:06X} on #{:06X}, {:.3}:1",
                wsl.fg,
                wsl.bg,
                contrast(wsl.fg, wsl.bg)
            );
        }
    }
}

#[test]
fn all_ansi_pairs_normal_reverse_dim_and_extended_foregrounds() {
    let overrides = Colors::default();
    for t in Theme::ALL {
        let p = t.palette();
        let mut colors = CellColors::new(&p, &overrides, false);
        for fg in 0..=255 {
            for bg in (0..16)
                .map(Ansi::Indexed)
                .chain([Ansi::Named(NamedColor::Background)])
            {
                let fg = Ansi::Indexed(fg);
                if colors.logical(fg) == colors.logical(bg) {
                    continue;
                }
                for flags in [Flags::empty(), Flags::INVERSE, Flags::DIM, Flags::BOLD] {
                    let pair = colors.resolve(fg, bg, flags, 'x');
                    assert!(
                        contrast(pair.fg, pair.bg) >= 4.5,
                        "{t:?} {fg:?} on {bg:?} {flags:?} => {pair:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn customized_slots_with_matching_rgb_still_show_text() {
    let mut p = Theme::Linen.palette();
    p.ansi[2] = p.ansi[4];
    let overrides = Colors::default();
    let mut colors = CellColors::new(&p, &overrides, false);
    let pair = named(NamedColor::Blue, NamedColor::Green, &mut colors);
    assert!(contrast(pair.fg, pair.bg) >= 4.5);
    let fill = colors.resolve(
        Ansi::Named(NamedColor::Blue),
        Ansi::Indexed(4),
        Flags::empty(),
        'x',
    );
    assert_eq!(fill.fg, fill.bg);
}

#[test]
fn originals_images_and_full_screen_surfaces_are_preserved() {
    let mut p = Theme::Linen.palette();
    let overrides = Colors::default();
    let (fg, bg) = (Ansi::Indexed(4), Ansi::Indexed(2));
    let actual = Pair {
        fg: p.ansi[4],
        bg: p.ansi[2],
    };
    for c in ['█', '▀', '▄', '─', '⡇', '\u{e0b0}'] {
        assert_eq!(
            CellColors::new(&p, &overrides, false).resolve(fg, bg, Flags::empty(), c),
            actual
        );
    }
    let mut alt = CellColors::new(&p, &overrides, true);
    assert_eq!(alt.resolve(fg, bg, Flags::empty(), 'A').bg, actual.bg);
    let same = alt.resolve(bg, bg, Flags::empty(), 'x');
    assert_eq!(same.fg, same.bg);
    p.contrast = Contrast::Original;
    let mut original = CellColors::new(&p, &overrides, false);
    assert_eq!(original.resolve(fg, bg, Flags::empty(), 'A'), actual);
    let swapped = original.resolve(fg, bg, Flags::INVERSE, 'A');
    assert_eq!(swapped.fg, actual.bg);
    assert_eq!(swapped.bg, actual.fg);
}

#[test]
fn truecolor_and_runtime_overrides_use_the_actual_paper() {
    let mut p = Theme::Ayu.palette();
    p.contrast = Contrast::Strong;
    let mut overrides = Colors::default();
    overrides[257] = Some(rgb(0xfefefe));
    overrides[258] = Some(rgb(0xfdfdfd));
    overrides[2] = Some(rgb(0x88ea94));
    let mut colors = CellColors::new(&p, &overrides, false);
    let mut pair = colors.resolve(
        Ansi::Spec(rgb(0xeeeeee)),
        Ansi::Named(NamedColor::Background),
        Flags::empty(),
        'G',
    );
    assert_eq!(pair.bg, 0xfefefe);
    assert!(contrast(pair.fg, pair.bg) >= 7.);
    pair = colors.resolve(Ansi::Indexed(4), Ansi::Indexed(2), Flags::empty(), 'o');
    assert_eq!(pair.bg, 0x88ea94);
    assert!(contrast(pair.fg, pair.bg) >= 7.);
    pair = colors.resolve(
        Ansi::Spec(rgb(0x0d1332)),
        Ansi::Spec(rgb(0xe8eee9)),
        Flags::empty(),
        'o',
    );
    assert_eq!(
        pair,
        Pair {
            fg: 0x0d1332,
            bg: 0xe8eee9
        }
    );
    assert!(contrast(colors.selection.fg, colors.selection.bg) >= 4.5);
    assert!(contrast(colors.cursor, colors.paper) >= 3.);
    let block = colors.block(0x15151b);
    assert!(contrast(block.bg, block.fg) >= 4.5);
}
