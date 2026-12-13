use alacritty_terminal::term::TermMode;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Default, Debug, Clone, Copy)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Mods {
    pub fn current() -> Self {
        let down = |key: u16| unsafe { GetKeyState(key as i32) < 0 };
        // Right Alt on an AltGr keyboard is printable input, not a Ctrl shortcut.
        let altgr = down(VK_CONTROL) && down(VK_RMENU);
        Self {
            ctrl: down(VK_CONTROL) && !altgr,
            shift: down(VK_SHIFT),
            alt: down(VK_MENU) && !altgr,
        }
    }

    /// Use the modifier snapshot belonging to this Win32 mouse message.
    pub fn mouse(flags: usize) -> Self {
        const MK_SHIFT: usize = 4;
        const MK_CONTROL: usize = 8;
        let right_alt = unsafe { GetKeyState(VK_RMENU as i32) < 0 };
        Self {
            ctrl: flags & MK_CONTROL != 0 && !right_alt,
            shift: flags & MK_SHIFT != 0,
            alt: unsafe { GetKeyState(VK_MENU as i32) < 0 } && !right_alt,
        }
    }

    fn parameter(self) -> u8 {
        1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.ctrl as u8
    }
}

/// Applications in the alternate screen need readline, editor and multiplexer
/// bindings. Ctrl+Shift combinations and the toolbar stay available to the host.
pub fn application_key(key: u16, mods: Mods, mode: TermMode) -> bool {
    mode.contains(TermMode::ALT_SCREEN)
        && !mods.shift
        && (matches!(key, VK_F1 | VK_F2)
            || (mods.ctrl && matches!(key, VK_B | VK_F | VK_P | VK_T | VK_V)))
}

pub fn key_sequence(key: u16, mods: Mods, mode: TermMode) -> Option<String> {
    let modifier = mods.parameter();
    let app = mode.contains(TermMode::APP_CURSOR);
    let prefix = if mods.alt { "\x1b" } else { "" };
    let seq = match key {
        VK_ESCAPE => "\x1b".to_owned(),
        VK_BACK => format!("{prefix}{}", if mods.ctrl { '\x08' } else { '\x7f' }),
        VK_RETURN => format!("{prefix}\r"),
        VK_TAB if mods.shift => "\x1b[Z".to_owned(),
        VK_TAB => format!("{prefix}\t"),
        VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_HOME | VK_END | VK_F1..=VK_F4 => {
            let letter = match key {
                VK_UP => 'A',
                VK_DOWN => 'B',
                VK_RIGHT => 'C',
                VK_LEFT => 'D',
                VK_HOME => 'H',
                VK_END => 'F',
                _ => (b'P' + (key - VK_F1) as u8) as char,
            };
            if modifier > 1 {
                format!("\x1b[1;{modifier}{letter}")
            } else if app || key >= VK_F1 {
                format!("\x1bO{letter}")
            } else {
                format!("\x1b[{letter}")
            }
        }
        VK_INSERT | VK_DELETE | VK_PRIOR | VK_NEXT | VK_F5..=VK_F12 => {
            let number = match key {
                VK_INSERT => 2,
                VK_DELETE => 3,
                VK_PRIOR => 5,
                VK_NEXT => 6,
                _ => [15, 17, 18, 19, 20, 21, 23, 24][(key - VK_F5) as usize],
            };
            if modifier == 1 {
                format!("\x1b[{number}~")
            } else {
                format!("\x1b[{number};{modifier}~")
            }
        }
        VK_A..=VK_Z if mods.ctrl => format!("{prefix}{}", (1 + (key - VK_A) as u8) as char),
        VK_SPACE | VK_2 if mods.ctrl => format!("{prefix}\0"),
        VK_OEM_4 if mods.ctrl => "\x1b".into(),
        VK_OEM_5 if mods.ctrl => "\x1c".into(),
        VK_OEM_6 if mods.ctrl => "\x1d".into(),
        VK_6 if mods.ctrl => "\x1e".into(),
        VK_OEM_MINUS if mods.ctrl => "\x1f".into(),
        _ => return None,
    };
    Some(seq)
}

pub fn mouse_sequence(
    mode: TermMode,
    button: usize,
    col: usize,
    row: usize,
    release: bool,
    mods: Mods,
) -> Vec<u8> {
    let flags = 4 * mods.shift as usize + 8 * mods.alt as usize + 16 * mods.ctrl as usize;
    if mode.contains(TermMode::SGR_MOUSE) {
        let kind = if release { 'm' } else { 'M' };
        return format!("\x1b[<{};{};{}{kind}", button + flags, col + 1, row + 1).into_bytes();
    }
    let button = if release { 3 } else { button };
    let mut bytes = vec![27, b'[', b'M', (32 + button + flags) as u8];
    for n in [col, row] {
        if mode.contains(TermMode::UTF8_MOUSE) {
            let c = char::from_u32((33 + n.min(2014)) as u32).unwrap();
            bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            bytes.push((33 + n.min(222)) as u8);
        }
    }
    bytes
}

/// The caret and anchor are UTF-8 byte offsets at code point boundaries.
#[derive(Default, Debug)]
pub struct Text {
    pub value: String,
    pub caret: usize,
    pub anchor: usize,
}

impl Text {
    pub fn selected(value: String) -> Self {
        Self {
            caret: value.len(),
            value,
            anchor: 0,
        }
    }
    pub fn range(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn replace(&mut self, text: &str) {
        let range = self.range();
        let remain = 512_usize.saturating_sub(self.value.len() - range.len());
        let mut inserted = String::new();
        for ch in text.chars().filter(|c| !c.is_control()) {
            if inserted.len() + ch.len_utf8() > remain {
                break;
            }
            inserted.push(ch);
        }
        self.caret = range.start + inserted.len();
        self.anchor = self.caret;
        self.value.replace_range(range, &inserted);
    }

    pub fn navigate(&mut self, key: u16, shift: bool) -> bool {
        let left = self.value[..self.caret]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let right = self.value[self.caret..]
            .chars()
            .next()
            .map_or(self.caret, |c| self.caret + c.len_utf8());
        let selected = self.caret != self.anchor;
        self.caret = match key {
            VK_HOME => 0,
            VK_END => self.value.len(),
            VK_LEFT if !shift && selected => self.range().start,
            VK_RIGHT if !shift && selected => self.range().end,
            VK_LEFT => left,
            VK_RIGHT => right,
            VK_BACK | VK_DELETE => {
                if !selected {
                    self.anchor = if key == VK_BACK { left } else { right };
                }
                self.replace("");
                return true;
            }
            _ => return false,
        };
        if !shift {
            self.anchor = self.caret;
        }
        true
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
