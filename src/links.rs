//! Read only the logical line under the pointer. Matching and OS work happen
//! after releasing the terminal lock. Spans use viewport cells, not UTF-8 bytes.
use std::ops::Range;

use crate::terminal::JoinedRow;
use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::Line;
use alacritty_terminal::term::cell::{Cell, Flags};

mod parse;
pub(crate) use parse::valid_path;
#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;

const MAX_CELLS: usize = 16384;
pub fn is_web(value: &str) -> bool {
    matches!(parse::uri(value), Some(Target::Web(_)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Web(String),
    Socket(String),
    Path(String),
}

impl Target {
    pub fn text(&self) -> &str {
        match self {
            Self::Web(s) | Self::Socket(s) | Self::Path(s) => s,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub target: Target,
    /// Only try this alternative if the literal path could not be resolved.
    pub(crate) wrapped_path: Option<Box<str>>,
    pub cells: Range<usize>,
    pub columns: usize,
    padding: Vec<Range<usize>>,
}

impl Link {
    pub fn contains(&self, index: usize) -> bool {
        self.cells.contains(&index) && !self.padding.iter().any(|gap| gap.contains(&index))
    }
}

pub struct Sample {
    cells: Vec<Cell>,
    index: usize,
    columns: usize,
    start: isize,
    padding: Vec<Range<usize>>,
}

impl Sample {
    #[cfg(test)]
    pub fn read(grid: &Grid<Cell>, col: usize, row: usize) -> Option<Self> {
        Self::read_view(grid, col, row, JoinedRow::default())
    }

    pub fn read_view(grid: &Grid<Cell>, col: usize, row: usize, joined: JoinedRow) -> Option<Self> {
        let columns = grid.columns();
        if col >= columns || row >= grid.screen_lines() {
            return None;
        }
        let offset = grid.display_offset() as i32;
        let line = row as i32 - offset;
        let (mut top, mut end) = (line, line);
        let wrapped = |n| joined.wrap(grid, Line(n)).is_some();
        // Include wrapped rows just outside the viewport, even in scrollback.
        // Refuse a truncated match on unbounded, machine-generated lines.
        while top > grid.topmost_line().0 && wrapped(top - 1) {
            top -= 1;
            if (end - top + 1) as usize * columns > MAX_CELLS {
                return None;
            }
        }
        while joined.point(Line(end), columns - 1).line < grid.bottommost_line() && wrapped(end) {
            end += 1;
            if (end - top + 1) as usize * columns > MAX_CELLS {
                return None;
            }
        }
        let mut cells = Vec::with_capacity((end - top + 1) as usize * columns);
        let mut index = 0;
        let mut padding = Vec::new();
        for n in top..=end {
            let width = if n == end {
                columns
            } else {
                joined.wrap(grid, Line(n))?
            };
            if n == line {
                if col >= width {
                    return None;
                }
                index = cells.len() + col;
            }
            joined.append(grid, Line(n), &mut cells);
            if width < columns {
                let row = (n - top) as usize * columns;
                padding.push(row + width..row + columns);
                cells.truncate(cells.len() - (columns - width));
            }
        }
        if cells[index].flags.contains(Flags::WIDE_CHAR_SPACER) {
            index = index.checked_sub(1)?;
        }
        Some(Self {
            cells,
            columns,
            index,
            start: (top + offset) as isize * columns as isize,
            padding,
        })
    }

    fn link(&self, range: Range<usize>, target: Target) -> Link {
        // Parsing uses contiguous logical text. Hit testing and underlines
        // need physical viewport indices, with the unused columns skipped.
        let physical = |mut pos: usize| {
            for gap in &self.padding {
                if pos < gap.start {
                    break;
                }
                pos += gap.len();
            }
            pos
        };
        let viewport = |n: usize| n.saturating_add_signed(self.start);
        Link {
            target,
            wrapped_path: None,
            cells: viewport(physical(range.start))..viewport(physical(range.end - 1) + 1),
            columns: self.columns,
            padding: self
                .padding
                .iter()
                .map(|g| viewport(g.start)..viewport(g.end))
                .collect(),
        }
    }

    fn text_link(&self, text: &str, positions: &[usize], target: Target) -> Link {
        let last = positions[positions.len() - 1];
        let width = if self.cells[last].flags.contains(Flags::WIDE_CHAR) {
            2
        } else {
            1
        };
        let mut link = self.link(positions[0]..last + width, target);
        // ConPTY can emit a literal blank to move a double-width glyph to the
        // next row. It is indistinguishable from a real space in a filename.
        // Keep the original for display and copying. Never rewrite a URI.
        if self.cells.len() > self.columns
            && let Target::Path(path) = &link.target
            && path == text
        {
            let mut alternate = String::new();
            let mut from = 0;
            for (byte, _) in text.match_indices(' ') {
                let i = positions[byte];
                if self.cells[i].flags.contains(Flags::WRAPLINE)
                    && self
                        .cells
                        .get(i + 1)
                        .is_some_and(|next| next.flags.contains(Flags::WIDE_CHAR))
                {
                    if from == 0 {
                        alternate.reserve_exact(text.len() - 1);
                    }
                    alternate.push_str(&text[from..byte]);
                    from = byte + 1;
                }
            }
            if from != 0 {
                alternate.push_str(&text[from..]);
                link.wrapped_path = Some(alternate.into_boxed_str());
            }
        }
        link
    }

    // GNU ls colors directory names blue (often on green for /mnt paths)
    // and PowerShell 7 uses a blue background. Preserve spaces in the run.
    fn directory_name(&self, text: &str, positions: &[usize], point: usize) -> Option<Link> {
        use alacritty_terminal::vte::ansi::{Color, NamedColor};
        let at = &self.cells[self.index];
        let blue = |color| {
            matches!(
                color,
                Color::Named(NamedColor::Blue | NamedColor::BrightBlue) | Color::Indexed(4 | 12)
            )
        };
        if !(blue(at.bg)
            || (blue(at.fg)
                && (at.flags.contains(Flags::BOLD)
                    || at.bg != Color::Named(NamedColor::Background))))
        {
            return None;
        }
        let matches = |i: &usize| {
            let c = &self.cells[*i];
            c.fg == at.fg
                && c.bg == at.bg
                && c.hyperlink().is_none()
                && !c.flags.contains(Flags::HIDDEN)
        };
        let from = positions[..point]
            .iter()
            .rposition(|i| !matches(i))
            .map_or(0, |i| i + 1);
        let end = positions[point..]
            .iter()
            .position(|i| !matches(i))
            .map_or(text.len(), |i| point + i);
        let name = &text[from..end];
        if name.len() > 1024
            || name.trim() != name
            || name.contains(['/', '\\'])
            || !name.chars().any(char::is_alphanumeric)
            || !parse::valid_path(name)
        {
            return None;
        }
        Some(self.text_link(name, &positions[from..end], Target::Path(name.into())))
    }

    pub fn find(self) -> Option<Link> {
        let at = &self.cells[self.index];
        if at
            .flags
            .intersects(Flags::HIDDEN | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            return None;
        }
        // OSC 8 attaches the destination to the cell. Its text can be a label
        // or even a different URL. Never reinterpret an unsupported OSC target.
        if let Some(href) = at.hyperlink() {
            let target = parse::uri(href.uri())?;
            let matches = |i: usize| {
                let c = &self.cells[i];
                !c.flags.contains(Flags::HIDDEN)
                    && (c.hyperlink().as_ref() == Some(&href)
                        || c.flags
                            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER))
            };
            let (mut from, mut to) = (self.index, self.index + 1);
            while from > 0 && matches(from - 1) {
                from -= 1;
            }
            while to < self.cells.len() && matches(to) {
                to += 1;
            }
            return Some(self.link(from..to, target));
        }
        // Map each UTF-8 byte to its originating cell. A wide glyph occupies
        // two columns, combining marks none. Soft wraps add no characters.
        let mut text = String::with_capacity(self.cells.len());
        let mut positions = Vec::with_capacity(self.cells.len());
        let mut point = None;
        for (i, c) in self.cells.iter().enumerate() {
            if c.flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            if i == self.index {
                point = Some(text.len());
            }
            if c.flags.contains(Flags::HIDDEN) || c.hyperlink().is_some() {
                text.push('\0');
            } else {
                text.push(c.c);
                if let Some(marks) = c.zerowidth() {
                    text.extend(marks);
                }
            }
            if text.len() > MAX_CELLS * 4 {
                return None;
            }
            positions.resize(text.len(), i);
        }
        let point = point?;
        let parsed = parse::find(&text, point);
        if parsed.is_none()
            && let Some(dir) = self.directory_name(&text, &positions, point)
        {
            return Some(dir);
        }
        let (bytes, target) = parsed?;
        Some(self.text_link(&text[bytes.clone()], &positions[bytes], target))
    }
}
