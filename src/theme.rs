//! Window surfaces, terminal defaults and SGR colors have different jobs.
//! Only terminal *display* colors are contrast-adjusted. Applications querying
//! the palette via OSC still see the configured logical RGB values.
use std::collections::BTreeMap;
use std::sync::LazyLock;

use alacritty_terminal::vte::ansi::Rgb;
use serde::{Deserialize, Serialize};

mod presets;
pub use presets::Theme;

pub type Color = u32;

impl Theme {
    const FEATURED_DARK: [Self; 4] = [Self::Ayu, Self::GitHub, Self::Catppuccin, Self::Tokyo];

    /// Show the same families in both modes. Keep a legacy selection visible
    /// until the user replaces it, without migrating its saved color overrides.
    pub fn choices(self) -> impl Iterator<Item = Self> {
        let featured = if self.light() {
            Self::FEATURED_DARK.map(Self::peer)
        } else {
            Self::FEATURED_DARK
        };
        featured
            .into_iter()
            .chain((!featured.contains(&self)).then_some(self))
    }
}

pub const fn rgb(c: Color) -> Rgb {
    Rgb {
        r: (c >> 16) as u8,
        g: (c >> 8) as u8,
        b: c as u8,
    }
}

pub const fn hex(c: Rgb) -> Color {
    ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32
}

pub fn parse_hex(text: &str) -> Option<Color> {
    let text = text.trim();
    let value = text.strip_prefix('#').unwrap_or(text);
    if !value.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match value.len() {
        6 => Color::from_str_radix(value, 16).ok(),
        3 => {
            let n = Color::from_str_radix(value, 16).ok()?;
            Some((((n & 0xf00) << 8) | ((n & 0xf0) << 4) | (n & 15)) * 17)
        }
        _ => None,
    }
}

pub fn mix(a: Color, b: Color, amount: u32) -> Color {
    let channel = |shift: u32| {
        (((a >> shift & 255) * (100 - amount) + (b >> shift & 255) * amount) / 100) << shift
    };
    channel(16) | channel(8) | channel(0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Contrast {
    Original,
    #[default]
    Smart,
    Strong,
}

impl Contrast {
    pub const fn ratio(self) -> f32 {
        match self {
            Self::Original => 1.,
            Self::Smart => 4.5,
            Self::Strong => 7.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Accent,
    Paper,
    Ink,
    Ansi(u8),
}

impl Role {
    pub const BASIC: [Self; 3] = [Self::Accent, Self::Paper, Self::Ink];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Accent => "强调色",
            Self::Paper => "终端背景",
            Self::Ink => "终端前景",
            Self::Ansi(i) => [
                "黑色",
                "红色",
                "绿色",
                "黄色",
                "蓝色",
                "洋红",
                "青色",
                "白色",
                "亮黑",
                "亮红",
                "亮绿",
                "亮黄",
                "亮蓝",
                "亮洋红",
                "亮青",
                "亮白",
            ][i as usize],
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overrides {
    accent: Option<Color>,
    paper: Option<Color>,
    ink: Option<Color>,
    #[serde(skip_serializing_if = "no_ansi")]
    ansi: [Option<Color>; 16],
}

fn no_ansi(ansi: &[Option<Color>; 16]) -> bool {
    ansi.iter().all(Option::is_none)
}

/// Keep separate dark and light preferences. A system switch is view state;
/// only explicit user choices change the saved preferences.
#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: Theme,
    alternate_theme: Option<Theme>,
    follow_system: bool,
    pub contrast: Contrast,
    colors: BTreeMap<Theme, Overrides>,
}

impl Appearance {
    pub fn for_light(&self, light: bool) -> Theme {
        if light == self.theme.light() {
            self.theme
        } else {
            self.alternate_theme
                .filter(|t| t.light() == light)
                .unwrap_or(self.theme.peer())
        }
    }

    pub fn current(&self, system_light: bool) -> Theme {
        if self.follow_system {
            self.for_light(system_light)
        } else {
            self.theme
        }
    }

    pub fn mode(&self) -> Mode {
        if self.follow_system {
            Mode::System
        } else if self.theme.light() {
            Mode::Light
        } else {
            Mode::Dark
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.follow_system = mode == Mode::System;
        if !self.follow_system {
            self.choose(self.for_light(mode == Mode::Light));
        }
    }

    pub fn choose(&mut self, theme: Theme) {
        if self.theme.light() != theme.light() {
            self.alternate_theme = Some(self.theme);
        }
        self.theme = theme;
    }

    pub fn customize(&mut self, theme: Theme, role: Role, color: Option<Color>) {
        let entry = self.colors.entry(theme).or_default();
        let slot = match role {
            Role::Accent => &mut entry.accent,
            Role::Paper => &mut entry.paper,
            Role::Ink => &mut entry.ink,
            Role::Ansi(i) => &mut entry.ansi[i as usize],
        };
        *slot = color.filter(|&c| c <= 0xffffff && c != theme.palette().value(role));
        if *entry == Overrides::default() {
            self.colors.remove(&theme);
        }
    }

    pub fn reset(&mut self, theme: Theme) {
        for role in Role::BASIC {
            self.customize(theme, role, None);
        }
    }

    pub fn reset_ansi(&mut self, theme: Theme) {
        for i in 0..16 {
            self.customize(theme, Role::Ansi(i), None);
        }
    }

    pub fn palette(&self, theme: Theme) -> Palette {
        let mut p = theme.palette();
        p.contrast = self.contrast;
        if let Some(colors) = self.colors.get(&theme) {
            let valid =
                |v: Option<Color>, fallback| v.filter(|&c| c <= 0xffffff).unwrap_or(fallback);
            p.accent = valid(colors.accent, p.accent);
            p.paper = valid(colors.paper, p.paper);
            p.ink = valid(colors.ink, p.ink);
            for (value, custom) in p.ansi.iter_mut().zip(colors.ansi) {
                *value = valid(custom, *value);
            }
        }
        p
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub name: &'static str,
    pub short: &'static str,
    pub bg: Color,
    pub side: Color,
    pub panel: Color,
    pub fg: Color,
    pub muted: Color,
    pub border: Color,
    pub accent: Color,
    pub light: bool,
    pub paper: Color,
    pub ink: Color,
    pub contrast: Contrast,
    /// Shell icons and status badges keep their meaning after ANSI edits.
    pub ui: [Color; 8],
    pub ansi: [Color; 16],
}

impl Palette {
    pub fn value(&self, role: Role) -> Color {
        match role {
            Role::Accent => self.accent,
            Role::Paper => self.paper,
            Role::Ink => self.ink,
            Role::Ansi(i) => self.ansi[i as usize],
        }
    }

    pub fn on_accent(&self) -> Color {
        legible(self.bg, self.accent, 4.5)
    }

    pub fn accent_on(&self, surface: Color) -> Color {
        legible(self.accent, surface, 4.5)
    }

    pub fn hover(&self) -> Color {
        mix(self.side, self.fg, 7)
    }

    pub fn active(&self) -> Color {
        mix(self.side, self.accent_on(self.side), 13)
    }

    pub fn selection(&self) -> Color {
        mix(self.bg, self.accent_on(self.bg), 23)
    }

    pub fn indexed(&self, index: usize) -> Color {
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                let i = (index - 16) as u32;
                let ramp = |n| if n == 0 { 0 } else { 55 + 40 * n };
                (ramp(i / 36) << 16) | (ramp(i / 6 % 6) << 8) | ramp(i % 6)
            }
            232..=255 => (8 + (index as u32 - 232) * 10) * 0x010101,
            257 => self.paper,
            258 => legible(self.accent, self.paper, 3.),
            259..=266 => mix(self.ansi[index - 259], self.paper, 32),
            267 => legible(self.ink, self.paper, 7.),
            268 => self.muted,
            _ => self.ink,
        }
    }
}

fn luminance(c: Color) -> f32 {
    static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
        std::array::from_fn(|byte| {
            let s = byte as f32 / 255.;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let c = rgb(c);
    let t = &*LINEAR;
    0.2126 * t[c.r as usize] + 0.7152 * t[c.g as usize] + 0.0722 * t[c.b as usize] + 0.05
}

pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    a.max(b) / a.min(b)
}

/// Find the smallest tint/shade that meets the target, preserving hue and the
/// original lighter/darker direction when possible. For a middle-gray surface
/// 7:1 can be impossible, so fall back to the higher-contrast endpoint.
pub fn legible(fg: Color, bg: Color, ratio: f32) -> Color {
    if ratio <= 1. {
        return fg;
    }
    let (a, b) = (luminance(fg), luminance(bg));
    if a.max(b) >= a.min(b) * ratio {
        return fg;
    }
    let light = 1.05 / b;
    let dark = b / 0.05;
    let target = if light >= ratio && (a >= b || dark < ratio) {
        0xffffff
    } else if dark >= ratio {
        0
    } else if light > dark {
        return 0xffffff;
    } else {
        return 0;
    };
    let (mut lo, mut hi) = (0, 100);
    while lo + 1 < hi {
        let m = (lo + hi) / 2;
        let ink = luminance(mix(fg, target, m));
        if ink.max(b) >= ink.min(b) * ratio {
            hi = m;
        } else {
            lo = m;
        }
    }
    mix(fg, target, hi)
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;
