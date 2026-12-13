//! Resolve terminal escapes before rasterization. Selection, reverse video,
//! dim text and application palette overrides can all change the final pair.
//! Nothing here mutates the VT grid, clipboard data, or the shell environment.
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color as Ansi, NamedColor};

use crate::theme::{Color, Contrast, Palette, contrast, hex, legible, mix, rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub fg: Color,
    pub bg: Color,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Style {
    fg: Ansi,
    bg: Ansi,
    inverse: bool,
    dim: bool,
    artwork: bool,
}

fn index(ansi: Ansi) -> Option<usize> {
    match ansi {
        Ansi::Named(n) => Some(n as usize),
        Ansi::Indexed(i) => Some(i as usize),
        Ansi::Spec(_) => None,
    }
}

fn artwork(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259f}' | '\u{2800}'..='\u{28ff}' |
        '\u{e0b0}'..='\u{e0d7}' | '\u{1fb00}'..='\u{1fbff}')
}

pub struct CellColors<'a> {
    palette: &'a Palette,
    overrides: &'a Colors,
    alternate: bool,
    neutral: Color,
    tint_percent: u32,
    pub paper: Color,
    pub selection: Pair,
    pub cursor: Color,
    // Adjacent cells usually have the same style. This tiny frame-local
    // cache avoids allocations and cannot survive an OSC or theme change.
    last: Option<(Style, Pair)>,
}

impl<'a> CellColors<'a> {
    pub fn new(palette: &'a Palette, overrides: &'a Colors, alternate: bool) -> Self {
        let logical =
            |n: NamedColor| overrides[n as usize].map_or_else(|| palette.indexed(n as usize), hex);
        let paper = logical(NamedColor::Background);
        // Base the tint on the session's actual paper, which can be
        // overridden by the user or OSC 11 independently from window mode.
        let channels = rgb(paper);
        let neutral = (channels.r as u32 + channels.g as u32 + channels.b as u32) / 3 * 0x010101;
        let tint_percent = if contrast(paper, 0) > contrast(paper, 0xffffff) {
            17
        } else {
            21
        };
        let ink = logical(NamedColor::Foreground);
        let cursor = legible(logical(NamedColor::Cursor), paper, 3.);
        let tint = legible(palette.accent, paper, 5.);
        let selection_bg = mix(paper, tint, 38);
        let selection = Pair {
            fg: legible(ink, selection_bg, palette.contrast.ratio().max(4.5)),
            bg: selection_bg,
        };
        Self {
            palette,
            overrides,
            alternate,
            neutral,
            tint_percent,
            paper,
            selection,
            cursor,
            last: None,
        }
    }

    pub fn logical(&self, ansi: Ansi) -> Color {
        match ansi {
            Ansi::Spec(raw) => hex(raw),
            other => {
                let i = index(other).unwrap();
                self.overrides[i].map_or_else(|| self.palette.indexed(i), hex)
            }
        }
    }

    fn original_ansi(&self, fg: Ansi, bg: Ansi) -> bool {
        let Some(b @ (1..=6 | 9..=14)) = index(bg) else {
            return false;
        };
        let Some(f @ (0..=15 | 256)) = index(fg) else {
            return false;
        };
        self.overrides[f].is_none() && self.overrides[b].is_none()
    }

    pub fn resolve(&mut self, fg: Ansi, bg: Ansi, flags: Flags, ch: char) -> Pair {
        let style = Style {
            fg,
            bg,
            inverse: flags.contains(Flags::INVERSE),
            dim: flags.contains(Flags::DIM),
            artwork: artwork(ch) || flags.contains(Flags::HIDDEN),
        };
        if let Some((key, pair)) = self.last
            && key == style
        {
            return pair;
        }
        let pair = self.resolve_style(style);
        self.last = Some((style, pair));
        pair
    }

    fn resolve_style(&self, style: Style) -> Pair {
        let mut fg = self.logical(style.fg);
        let mut bg = self.logical(style.bg);
        if style.inverse {
            std::mem::swap(&mut fg, &mut bg);
        }
        // Preserve explicitly identical colors (e.g. plain fills). Two
        // different ANSI slots can happen to share an RGB after an edit,
        // in which case text must remain visible.
        let explicit_match = style.fg == style.bg
            || matches!((index(style.fg),index(style.bg)),(Some(a),Some(b)) if a==b);
        let adjust =
            self.palette.contrast != Contrast::Original && !style.artwork && !explicit_match;
        let ratio = self.palette.contrast.ratio();
        // Many ANSI 16 labels (e.g. GNU ls OTHER_WRITABLE, 34;42) assume a
        // different base palette. Retain the two hues but soften the surface
        // when they collide. Preserve full-screen UI and exact RGB backgrounds.
        if adjust
            && !self.alternate
            && !style.inverse
            && self.original_ansi(style.fg, style.bg)
            && contrast(fg, bg) < ratio
        {
            // Neutralize the paper's cast first. A warm cream + olive
            // would otherwise turn a green marker into a brown one.
            bg = mix(self.neutral, bg, self.tint_percent);
        }
        if style.dim {
            fg = mix(fg, bg, 35);
        }
        if adjust {
            fg = legible(fg, bg, ratio);
        }
        Pair { fg, bg }
    }

    pub fn block(&self, bg: Color) -> Pair {
        let fill = legible(self.cursor, bg, 3.);
        Pair {
            bg: fill,
            fg: legible(self.paper, fill, 4.5),
        }
    }
}

#[cfg(test)]
#[path = "cell_color_tests.rs"]
mod tests;
