//! Each live pane owns an Alacritty grid. Copy the visible cells before drawing:
//! DirectWrite and the file system must never be called under the terminal lock.
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Instant;

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Grid as CellGrid, GridCell, Row, Scroll};
use alacritty_terminal::index::{Boundary, Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionRange, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags, LineLength};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Config, Osc52, RenderableCursor, TermMode};
use alacritty_terminal::vte::ansi::{
    ClearMode, Color, CursorShape, CursorStyle, Handler, NamedColor, Processor,
};
use anyhow::Result;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::pty::{self, Control, Input};
use crate::shell::{self, Shell};
use crate::theme::{Palette, rgb};
use crate::workspace::{Id, Pane};

mod activity;
mod history;
mod search;
pub use activity::{TaskMonitor, WM_TASKS};

pub const WM_OUTPUT: u32 = WM_APP + 1;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Dimensions for Size {
    fn columns(&self) -> usize {
        self.cols as usize
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn total_lines(&self) -> usize {
        self.rows as usize
    }
}

impl From<Size> for WindowSize {
    fn from(s: Size) -> Self {
        Self {
            num_cols: s.cols,
            num_lines: s.rows,
            cell_width: s.cell_width,
            cell_height: s.cell_height,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Starting,
    Running,
    Exited(u32),
    Failed(String),
}

impl Status {
    pub fn ended(&self) -> bool {
        matches!(self, Self::Exited(_) | Self::Failed(_))
    }
}

#[derive(Default)]
pub struct Changes {
    pub cwd: Option<String>,
    pub warning: Option<String>,
    pub status: Option<Status>,
    pub bell: bool,
    pub task_changed: bool,
    pub input_full: bool,
}

#[derive(Default)]
struct Command {
    prompt_seen: bool,
    submitted: bool,
    cmd_typeahead: bool,
    cmd_running: bool,
    alternate: bool,
    bash_jobs: Vec<u32>,
    revision: u64,
    check_background: bool,
    background: bool,
}

struct Signal {
    id: Id,
    hwnd: isize,
    shell: Shell,
    pending: AtomicBool,
    changes: Mutex<Changes>,
    command: Mutex<Command>,
    input: Input,
}

impl Signal {
    fn notify(&self) {
        if self.hwnd != 0 && !self.pending.swap(true, Ordering::AcqRel) {
            // No pointers are sent to the UI. Stale notifications can be discarded.
            if unsafe { PostMessageW(self.hwnd as _, WM_OUTPUT, self.id as usize, 0) } == 0 {
                self.pending.store(false, Ordering::Release);
            }
        }
    }
}

struct Proxy(mpsc::Sender<Event>);

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        if matches!(
            event,
            Event::PtyWrite(_)
                | Event::ColorRequest(..)
                | Event::TextAreaSizeRequest(_)
                | Event::Bell
        ) {
            let _ = self.0.send(event);
        }
    }
}

// OSC 9;9 is independent of window titles. ConPTY can coalesce OSC 0 updates
// when the shell's own prompt also sets a title. Retain only partial markers.
#[derive(Default)]
struct DirectoryMarker {
    matched: usize,
    cmd_title: bool,
    cmd_idle_title: String,
    data: Vec<u8>,
    bash_jobs: Vec<u32>,
}

impl DirectoryMarker {
    fn feed(&mut self, bytes: &[u8], signal: &Signal) {
        const PREFIX: &[u8] = b"\x1b]9;9;";
        const TITLE: &[u8] = b"\x1b]0;";
        if self.matched == 0 && !bytes.contains(&0x1b) {
            return;
        }
        for &byte in bytes {
            if self.matched == 2 {
                self.cmd_title = byte == b'0' && signal.shell == Shell::Cmd;
            }
            let prefix = if self.cmd_title { TITLE } else { PREFIX };
            if self.matched < prefix.len() {
                if byte == prefix[self.matched] {
                    self.matched += 1;
                } else {
                    self.matched = usize::from(byte == 0x1b);
                }
            } else if byte == 7 || (byte == b'\\' && self.data.last() == Some(&0x1b)) {
                if byte == b'\\' {
                    self.data.pop();
                }
                if let Ok(raw) = std::str::from_utf8(&self.data) {
                    if self.cmd_title {
                        signal.cmd_title(raw, &mut self.cmd_idle_title);
                    } else if raw == "myshell-exec" && signal.shell != Shell::Cmd {
                        signal.executing();
                    } else if let Some(path) =
                        signal.shell.reported_directory(raw.trim_matches('"'))
                    {
                        // An unchanged directory still marks a fresh prompt.
                        signal
                            .command
                            .lock()
                            .unwrap()
                            .prompt(&signal.shell, std::mem::take(&mut self.bash_jobs));
                        let mut changes = signal.changes.lock().unwrap();
                        changes.cwd = Some(path);
                        changes.task_changed = true;
                    } else if matches!(signal.shell, Shell::GitBash | Shell::Wsl(_))
                        && self.bash_jobs.len() < 256
                        && let Some(pid) = raw
                            .strip_prefix("myshell-job;")
                            .and_then(|p| p.parse::<u32>().ok())
                        && pid != 0
                    {
                        self.bash_jobs.push(pid);
                    }
                }
                self.matched = 0;
                self.data.clear();
            } else if self.data.len() < 32768 {
                self.data.push(byte);
            } else {
                self.matched = 0;
                self.data.clear();
            }
        }
    }
}

struct Grid {
    term: Term<Proxy>,
    search: search::Search,
    parser: Processor,
    signal: Arc<Signal>,
    events: mpsc::Receiver<Event>,
    palette: Palette,
    size: Size,
    history_limit: usize,
    // ConPTY can repaint in multiple reads. Keep the ability to fill spare
    // rows separate from the space available in any single repaint.
    fit_history: bool,
    bottom_offset: usize,
    has_short_wraps: bool,
    joined: JoinedRow,
    wide_padding: Vec<(Line, char)>,
}

fn blank_cell(cell: &Cell) -> bool {
    matches!(cell.c, ' ' | '\t' | '\0')
        && cell.bg == Color::Named(NamedColor::Background)
        && !cell
            .flags
            .intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT | Flags::WRAPLINE)
        && cell.zerowidth().unwrap_or_default().is_empty()
        && cell.hyperlink().is_none()
}

fn blank_row(grid: &CellGrid<Cell>, line: Line) -> bool {
    grid[line][..].iter().all(blank_cell)
}

// A ConPTY repaint can leave a soft wrap in the middle of a widened history
// row. Keep its exact column, including typed spaces that line_length trims.
fn wrap_column(row: &Row<Cell>) -> Option<Column> {
    let col = row[..].iter().rposition(|c| {
        c.c != ' '
            || c.flags.contains(Flags::WRAPLINE)
            || !c.zerowidth().unwrap_or_default().is_empty()
    })?;
    row[Column(col)]
        .flags
        .contains(Flags::WRAPLINE)
        .then_some(Column(col))
}

pub(crate) fn wrapped_columns(row: &Row<Cell>) -> Option<usize> {
    let end = wrap_column(row)?;
    let spacer = end.0 + 1 < row.len() && row[end + 1].flags.contains(Flags::WIDE_CHAR_SPACER);
    Some(end.0 + 1 + usize::from(spacer))
}

// On widening, ConPTY can repaint only the suffix of a line that began in
// scrollback. Join the two pieces for display without changing VT coordinates.
// Drawing, mouse selection and link detection must use the same mapping.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct JoinedRow {
    prefix: usize,
}

impl JoinedRow {
    fn at_boundary(grid: &CellGrid<Cell>) -> Self {
        let row = &grid[Line(-1)];
        let Some(prefix) = wrapped_columns(row) else {
            return Self::default();
        };
        let available = grid.columns() - prefix;
        let tail = &grid[Line(0)];
        if available == 0
            || (grid.cursor.point.line == 0 && grid.cursor.point.column.0 >= available)
            || tail[Column(available)..].iter().any(|c| {
                !blank_cell(c)
                    || c.flags
                        .intersects(Flags::WRAPLINE | Flags::WIDE_CHAR_SPACER)
            })
        {
            return Self::default();
        }
        Self { prefix }
    }

    pub(crate) fn point(self, line: Line, col: usize) -> Point {
        if self.prefix > 0 {
            if line == -1 && col >= self.prefix {
                return Point::new(Line(0), Column(col - self.prefix));
            }
            if line >= 0 {
                return Point::new(line + 1, Column(col));
            }
        }
        Point::new(line, Column(col))
    }

    pub(crate) fn wrap(self, grid: &CellGrid<Cell>, line: Line) -> Option<usize> {
        // A joined prefix is already included in this displayed row.
        if self.prefix > 0 && line == -1 {
            return None;
        }
        wrapped_columns(&grid[self.point(line, 0).line])
    }

    pub(crate) fn append(self, grid: &CellGrid<Cell>, line: Line, cells: &mut Vec<Cell>) {
        if self.prefix > 0 && line == -1 {
            cells.extend_from_slice(&grid[line][..Column(self.prefix)]);
            cells.last_mut().unwrap().flags.remove(Flags::WRAPLINE);
            cells.extend_from_slice(&grid[Line(0)][..Column(grid.columns() - self.prefix)]);
        } else {
            cells.extend_from_slice(&grid[self.point(line, 0).line][..]);
        }
    }
}

fn free_rows(grid: &CellGrid<Cell>, limit: usize) -> usize {
    let last = grid.bottommost_line();
    let below_cursor = (last - grid.cursor.point.line).0 as usize;
    (0..limit.min(below_cursor))
        .take_while(|&n| blank_row(grid, last - n))
        .count()
}

fn hard_breaks(grid: &CellGrid<Cell>) -> usize {
    (0..grid.screen_lines() as i32)
        .filter(|&i| {
            !grid[Line(i)][grid.last_column()]
                .flags
                .contains(Flags::WRAPLINE)
        })
        .count()
}

impl Grid {
    fn new(config: Config, size: Size, signal: Arc<Signal>, palette: Palette) -> Self {
        let (tx, events) = mpsc::channel();
        Self {
            history_limit: config.scrolling_history,
            fit_history: false,
            bottom_offset: 0,
            has_short_wraps: false,
            joined: JoinedRow::default(),
            wide_padding: Vec::new(),
            term: Term::new(config, &size, Proxy(tx)),
            search: search::Search::default(),
            parser: Processor::new(),
            signal,
            events,
            palette,
            size,
        }
    }

    fn resize(&mut self, size: Size) {
        let follow = self.term.grid().display_offset() == self.bottom_offset;
        // Width changes also free rows when soft wraps collapse. Only keep a
        // screen separate if its previous contents were cleared into history.
        if !self.term.mode().contains(TermMode::ALT_SCREEN) {
            self.fit_history |=
                self.term.history_size() == 0 || free_rows(self.term.grid(), 1) == 0;
        }
        // ConPTY wraps the old viewport to its new width before dropping
        // rows above it. Shrinking height first would save those rows twice.
        if size.cols != self.size.cols && size.rows < self.size.rows {
            self.resize_grid(Size {
                rows: self.size.rows,
                ..size
            });
        }
        self.resize_grid(size);
        // ConPTY repaints a wide character's leading spacer as an ordinary
        // space. Remember only the positions the reflow actually padded.
        self.wide_padding.clear();
        if !self.term.mode().contains(TermMode::ALT_SCREEN) {
            let grid = self.term.grid();
            for line in (0..grid.bottommost_line().0).map(Line) {
                if grid[line][grid.last_column()]
                    .flags
                    .contains(Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    self.wide_padding
                        .push((line, grid[line + 1usize][Column(0)].c));
                }
            }
        }
        self.update_viewport(follow);
    }

    fn resize_grid(&mut self, size: Size) {
        let term = &mut self.term;
        let prev = std::mem::replace(&mut self.size, size);
        // On growth ConPTY repaints the old live screen starting at row 0.
        // Alacritty first brings history back into those rows. Return just
        // those lines to scrollback before the repaint can overwrite them.
        if size.rows != prev.rows {
            let offset = term.grid().display_offset();
            let pulled = usize::from(size.rows.saturating_sub(prev.rows)).min(term.history_size());
            term.resize(Size {
                cols: prev.cols,
                ..size
            });
            if pulled > 0 {
                term.scroll_up(pulled);
                term.grid_mut().cursor.point.line -= pulled;
                term.grid_mut().saved_cursor.point.line -= pulled;
                let delta = offset as i32 - term.grid().display_offset() as i32;
                term.scroll_display(Scroll::Delta(delta));
            }
        }
        if size.cols == prev.cols || term.mode().contains(TermMode::ALT_SCREEN) {
            term.resize(size);
            return;
        }
        let last = term.last_column();
        // Split history from ConPTY's live screen during reflow. Once the
        // wrap flag is removed, an ordinary space at this exact boundary
        // looks like padding. Keep it occupied until the resize completes.
        let mut boundary_wrap = false;
        let mut marked_space = false;
        if term.history_size() > 0
            && let Some(col) = wrap_column(&term.grid()[Line(-1)])
        {
            boundary_wrap = true;
            let cell = &mut term.grid_mut()[Line(-1)][col];
            cell.flags.remove(Flags::WRAPLINE);
            if cell.is_empty() {
                cell.flags.insert(Flags::INVERSE);
                marked_space = true;
            }
        }
        let mut displaced = 0;
        if size.cols < prev.cols {
            history::prune_before_reflow(term, size.columns(), self.history_limit);
            // Repaint can leave the previous text color on trailing padding.
            // Alacritty otherwise treats those spaces as printable content.
            for row in (0..term.screen_lines() as i32).map(Line) {
                for cell in term.grid_mut()[row][..].iter_mut().rev() {
                    if cell.c != ' '
                        || cell.bg != Color::Named(NamedColor::Background)
                        || !cell.flags.is_empty()
                        || cell.extra.is_some()
                    {
                        break;
                    }
                    cell.fg = Color::Named(NamedColor::Foreground);
                }
            }
            // Alacritty bottom-aligns wrapped rows. ConPTY uses any free space
            // below the cursor first. Count displaced logical lines so that
            // wrapping the history itself never brings old output back.
            let spare = free_rows(term.grid(), term.screen_lines());
            let before = hard_breaks(term.grid());
            term.resize(size);
            let mut missing = before.saturating_sub(hard_breaks(term.grid()));
            while displaced < term.history_size() && (boundary_wrap || displaced < spare) {
                let prior = &term.grid()[Line(-1 - displaced as i32)][term.last_column()];
                if !prior.flags.contains(Flags::WRAPLINE) {
                    if missing == 0 {
                        break;
                    }
                    missing -= 1;
                }
                displaced += 1;
            }
            let restore = displaced.min(spare);
            if restore > 0 {
                let rows = size.screen_lines();
                term.grid_mut().resize(true, rows + restore, size.columns());
                term.grid_mut().resize(true, rows, size.columns());
                displaced -= restore;
            }
        } else if term.history_size() > 0 {
            // Widening can also pull history into the live screen when wrapped
            // rows merge. Reflow the two sides separately in that case, moving
            // row buffers without cloning their cells or the scrollback.
            let wraps = (0..term.screen_lines() as i32)
                .any(|i| term.grid()[Line(i)][last].flags.contains(Flags::WRAPLINE));
            if wraps {
                let mut visible = CellGrid::new(term.screen_lines(), term.columns(), 0);
                swap_viewport(term.grid_mut(), &mut visible);
                term.resize(size);
                visible.resize(true, size.screen_lines(), size.columns());
                swap_viewport(term.grid_mut(), &mut visible);
            } else {
                term.resize(size);
            }
        } else {
            term.resize(size);
            return;
        }
        if boundary_wrap && displaced < term.history_size() {
            let row = &mut term.grid_mut()[Line(-1 - displaced as i32)];
            if let Some(mut end) = row[..].iter().rposition(|cell| !cell.is_empty()) {
                if marked_space {
                    row[Column(end)].flags.remove(Flags::INVERSE);
                }
                // A wide glyph's trailing spacer is skipped by line_length.
                // A leading spacer introduced for wrapping is not real text.
                if end + 1 < size.columns()
                    && end > 0
                    && row[Column(end)]
                        .flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    end -= 1;
                }
                row[Column(end)].flags.insert(Flags::WRAPLINE);
                self.has_short_wraps |= end + 1 < size.columns();
            }
        }
    }

    fn update_viewport(&mut self, follow: bool) {
        let term = &mut self.term;
        if term.mode().contains(TermMode::ALT_SCREEN) {
            self.joined = JoinedRow::default();
            return;
        }
        // ConPTY's initial clear can save a blank row. Trim only the empty
        // prefix so every scroll path stops at the same first visible row.
        let mut history = term.history_size();
        while history > 0 && blank_row(term.grid(), Line(-(history as i32))) {
            history -= 1;
        }
        if history < term.history_size() {
            term.grid_mut().update_history(history);
            term.grid_mut().update_history(self.history_limit);
        }
        if history == 0 {
            self.has_short_wraps = false;
        }
        // Recompute from the last occupied row, including the cursor. A
        // temporary cursor move during repaint must not ratchet this down.
        self.joined = if self.fit_history && self.has_short_wraps && history > 0 {
            JoinedRow::at_boundary(term.grid())
        } else {
            JoinedRow::default()
        };
        self.bottom_offset = if self.fit_history {
            let joined = usize::from(self.joined.prefix > 0);
            joined + free_rows(term.grid(), history - joined)
        } else {
            0
        };
        let offset = term.grid().display_offset();
        if follow || offset < self.bottom_offset {
            self.set_offset(self.bottom_offset);
        }
    }

    fn set_offset(&mut self, offset: usize) {
        let delta = offset as i32 - self.term.grid().display_offset() as i32;
        if delta != 0 {
            self.term.scroll_display(Scroll::Delta(delta));
        }
    }

    fn bottom(&self) -> usize {
        if self.term.mode().contains(TermMode::ALT_SCREEN) {
            0
        } else {
            self.bottom_offset
        }
    }

    fn selected(&self) -> Option<String> {
        let term = &self.term;
        let selection = term.selection.as_ref()?;
        if !self.has_short_wraps || selection.ty == SelectionType::Block {
            return term.selection_to_string();
        }
        // Alacritty trims spaces before a short wrap and inserts a newline.
        // Split only at affected rows. Delegate tabs, wide glyphs, ordinary
        // wraps and all other text extraction to the terminal itself.
        let SelectionRange { mut start, end, .. } = selection.to_range(term)?;
        let mut result = String::new();
        for line in (start.line.0..=end.line.0.min(-1)).map(Line) {
            let row = &term.grid()[line];
            let Some(width) = wrapped_columns(row) else {
                continue;
            };
            if width == term.columns() {
                continue;
            }
            let mut used = row.line_length().0;
            if used < width && row[Column(used)].flags.contains(Flags::WIDE_CHAR_SPACER) {
                used += 1;
            }
            if used >= width {
                continue;
            }
            let first = if line == start.line {
                start.column.0
            } else {
                0
            };
            let last = if line == end.line {
                end.column
            } else {
                term.last_column()
            };
            let spaces = width.min(last.0 + 1).saturating_sub(used.max(first));
            result += &term.bounds_to_string(start, Point::new(line, last));
            result.extend(std::iter::repeat_n(' ', spaces));
            start = Point::new(line + 1, Column(0));
        }
        if start <= end {
            result += &term.bounds_to_string(start, end);
        }
        if selection.ty == SelectionType::Lines {
            result.push('\n');
        }
        Some(result)
    }

    // Term is mutably borrowed during parsing. Answer only once it is
    // available again, so OSC 4/10/11/12 see application overrides as well
    // as the current preset. Never take the grid lock from a VT callback.
    fn dispatch(&self) {
        for event in self.events.try_iter() {
            let reply = match event {
                Event::PtyWrite(s) => s,
                Event::ColorRequest(index, format) => {
                    let logical = self.term.colors()[index]
                        .unwrap_or_else(|| rgb(self.palette.indexed(index)));
                    format(logical)
                }
                Event::TextAreaSizeRequest(format) => format(self.size.into()),
                Event::Bell => {
                    self.signal.changes.lock().unwrap().bell = true;
                    continue;
                }
                _ => continue,
            };
            if let Some(slot) = self.signal.input.reserve(reply.len()) {
                slot.send(reply.into_bytes());
            } else {
                self.signal.changes.lock().unwrap().input_full = true;
            }
        }
    }

    fn advance(&mut self, bytes: &[u8]) {
        self.process_output(|grid| grid.parse(bytes));
    }

    fn process_output(&mut self, apply: impl FnOnce(&mut Self)) {
        let follow = self.term.grid().display_offset() == self.bottom_offset;
        let history = self.term.history_size();
        let alternate = self.term.mode().contains(TermMode::ALT_SCREEN);
        // Once scrollback is full, CSI 2 J can rotate rows without increasing
        // history_size. The last history row owns a stable cell buffer until
        // a scroll or reset. Compare only its identity, never its contents.
        let previous = (history > 0 && history == self.history_limit)
            .then(|| self.term.grid()[Line(-1)][..].as_ptr());
        apply(self);
        self.update_alternate(alternate);
        let active = !alternate && !self.term.mode().contains(TermMode::ALT_SCREEN);
        let rotated = active
            && self.term.history_size() == history
            && previous.is_some_and(|p| p != self.term.grid()[Line(-1)][..].as_ptr());
        if !active || self.term.history_size() != history || rotated {
            self.wide_padding.clear();
        } else if !self.wide_padding.is_empty() {
            let grid = self.term.grid_mut();
            let last = grid.last_column();
            self.wide_padding.retain(|&(line, glyph)| {
                let next = &grid[line + 1usize][Column(0)];
                if next.c != glyph || !next.flags.contains(Flags::WIDE_CHAR) {
                    return false;
                }
                let cell = &mut grid[line][last];
                if cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
                    return true;
                }
                if cell.c == ' ' && cell.flags.contains(Flags::WRAPLINE) {
                    cell.flags.insert(Flags::LEADING_WIDE_CHAR_SPACER);
                }
                false
            });
        }
        if active && (self.term.history_size() > history || rotated) {
            // A clear or a scroll created a new live viewport.
            self.fit_history = false;
        }
        self.update_viewport(follow && !alternate);
    }

    fn parse(&mut self, bytes: &[u8]) {
        // Avoid fragmenting ordinary Windows paths at every backslash.
        // A query mark in the previous read can be followed by BEL or ST.
        if !bytes.contains(&b'?') && !matches!(bytes, [b'\x07' | b'\\', ..] | [b'\x1b', b'\\', ..])
        {
            self.parser.advance(&mut self.term, bytes);
            self.dispatch();
            return;
        }
        // A query and a palette reset may share a single PTY read. Process
        // OSC terminators (BEL and ST) in order, including fragmented queries.
        for part in bytes.split_inclusive(|b| matches!(b, b'\x07' | b'\\')) {
            self.parser.advance(&mut self.term, part);
            self.dispatch();
        }
    }

    fn update_alternate(&self, previous: bool) {
        let alternate = self.term.mode().contains(TermMode::ALT_SCREEN);
        if alternate != previous {
            self.signal.command.lock().unwrap().alternate = alternate;
            self.signal.changes.lock().unwrap().task_changed = true;
        }
    }

    // The existing PTY control thread services this deadline even when no
    // window is painting (background tab, minimized window, suspended redraw).
    fn sync_deadline(&mut self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()?;
        if self.finish_expired_sync() {
            return self.parser.sync_timeout().sync_timeout();
        }
        self.signal.notify();
        None
    }

    fn finish_expired_sync(&mut self) -> bool {
        if let Some(timeout) = self.parser.sync_timeout().sync_timeout() {
            if timeout > Instant::now() {
                return true;
            }
            self.process_output(|grid| {
                grid.parser.stop_sync(&mut grid.term);
                grid.dispatch();
            });
        }
        false
    }
}

fn swap_viewport(grid: &mut CellGrid<Cell>, visible: &mut CellGrid<Cell>) {
    std::mem::swap(&mut grid.cursor, &mut visible.cursor);
    std::mem::swap(&mut grid.saved_cursor, &mut visible.saved_cursor);
    for row in (0..grid.screen_lines() as i32).map(Line) {
        std::mem::swap(&mut grid[row], &mut visible[row]);
    }
}

pub struct Session {
    grid: Arc<Mutex<Grid>>,
    signal: Arc<Signal>,
    control: Arc<Control>,
    pub size: Size,
    pub status: Status,
    pub unread: bool,
    /// Actual location while a removable/network drive is unavailable. This
    /// stays out of the SQLite snapshot until the user changes directories.
    pub temporary_directory: Option<String>,
}

pub struct Frame {
    pub cells: Vec<Cell>,
    pub colors: Colors,
    pub alternate: bool,
    pub selection: Option<SelectionRange>,
    pub cursor: RenderableCursor,
    first_line: Line,
    joined: JoinedRow,
    pub offset: usize,
    pub history: usize,
    pub cols: usize,
    pub syncing: bool,
}

impl Frame {
    pub fn point(&self, row: usize, col: usize) -> Point {
        self.joined.point(self.first_line + row, col)
    }

    /// Compare the grid image outside the PTY lock. Scrollbars are composited
    /// separately. Sync deadlines always come from the newest frame.
    pub fn same_viewport(&self, other: &Self) -> bool {
        self.cols == other.cols
            && self.alternate == other.alternate
            && self.cursor == other.cursor
            && self.selection == other.selection
            && self.first_line == other.first_line
            && self.joined == other.joined
            && self.cells == other.cells
            && (0..alacritty_terminal::term::color::COUNT)
                .all(|i| self.colors[i] == other.colors[i])
    }
}

impl Session {
    pub fn start(
        hwnd: isize,
        pane: &Pane,
        size: Size,
        palette: Palette,
    ) -> Result<(Self, thread::JoinHandle<()>)> {
        let (tx, rx) = mpsc::channel();
        let signal = Arc::new(Signal {
            id: pane.id,
            hwnd,
            shell: pane.shell.clone(),
            pending: AtomicBool::new(false),
            changes: Mutex::default(),
            command: Mutex::default(),
            input: tx.into(),
        });
        let config = history::config(crate::workspace::DEFAULT_HISTORY);
        let grid = Arc::new(Mutex::new(Grid::new(config, size, signal.clone(), palette)));
        let control = Control::new(size.cols, size.rows)?;
        let session = Self {
            grid: grid.clone(),
            control: control.clone(),
            signal: signal.clone(),
            size,
            status: Status::Starting,
            unread: false,
            temporary_directory: None,
        };
        let cwd = pane.cwd.clone();
        let worker = thread::Builder::new()
            .name("pty".to_owned())
            .spawn(move || {
                let notify = signal.clone();
                let flush = grid.clone();
                let watch = control.clone();
                let mut marker = DirectoryMarker::default();
                let result = signal.shell.launch(&cwd).and_then(|launch| {
                    pty::run(
                        launch,
                        control,
                        signal.input.clone(),
                        rx,
                        |warning| {
                            {
                                let mut changes = signal.changes.lock().unwrap();
                                changes.status = Some(Status::Running);
                                changes.warning = warning;
                            }
                            signal.notify();
                        },
                        move |data| {
                            marker.feed(data, &notify);
                            let mut grid = grid.lock().unwrap();
                            let watching = grid.parser.sync_timeout().sync_timeout().is_some();
                            grid.advance(data);
                            if !watching && grid.parser.sync_timeout().sync_timeout().is_some() {
                                watch.watch_sync();
                            }
                            drop(grid);
                            notify.notify();
                        },
                        || flush.lock().unwrap().sync_deadline(),
                    )
                });
                let status = match result {
                    Ok(code) => Status::Exited(code),
                    Err(error) => Status::Failed(format!("{error:#}")),
                };
                signal.changes.lock().unwrap().status = Some(status);
                signal.notify();
            })?;
        Ok((session, worker))
    }

    pub fn take_changes(&mut self) -> Changes {
        self.signal.pending.store(false, Ordering::Release);
        let mut changes = std::mem::take(&mut *self.signal.changes.lock().unwrap());
        if let Some(status) = &changes.status {
            self.status = status.clone();
        }
        let wsl = matches!(self.signal.shell, Shell::Wsl(_));
        if changes.warning.is_some() {
            self.temporary_directory = Some(if wsl { "~".into() } else { shell::home() });
        }
        if let (Some(temp), Some(cwd)) = (&self.temporary_directory, &changes.cwd) {
            if (wsl && (temp == "~" || temp == cwd)) || (!wsl && temp.eq_ignore_ascii_case(cwd)) {
                self.temporary_directory = changes.cwd.take();
            } else {
                self.temporary_directory = None;
            }
        }
        changes
    }

    pub fn resize(&mut self, size: Size) {
        if self.size != size {
            let changed = (self.size.cols, self.size.rows) != (size.cols, size.rows);
            self.size = size;
            self.grid.lock().unwrap().resize(size);
            if changed {
                self.control.resize(size.cols, size.rows);
            }
        }
    }

    pub fn set_palette(&self, palette: Palette) {
        self.grid.lock().unwrap().palette = palette;
    }

    pub fn frame(&self) -> Frame {
        let mut grid = self.grid.lock().unwrap();
        let syncing = grid.finish_expired_sync();
        let term = &grid.term;
        let content = term.renderable_content();
        let mut cells = Vec::with_capacity(term.columns() * term.screen_lines());
        let first_line = Line(-(content.display_offset as i32));
        for row in 0..term.screen_lines() {
            grid.joined
                .append(term.grid(), first_line + row, &mut cells);
        }
        Frame {
            cells,
            colors: *content.colors,
            alternate: term.mode().contains(TermMode::ALT_SCREEN),
            selection: content.selection,
            cursor: content.cursor,
            first_line,
            joined: grid.joined,
            offset: content.display_offset.saturating_sub(grid.bottom()),
            cols: term.columns(),
            history: term.history_size().saturating_sub(grid.bottom()),
            syncing,
        }
    }

    pub fn link(&self, col: usize, row: usize) -> Option<crate::links::Link> {
        let sample = {
            let grid = self.grid.lock().unwrap();
            crate::links::Sample::read_view(grid.term.grid(), col, row, grid.joined)?
        };
        sample.find()
    }

    pub fn mode(&self) -> TermMode {
        *self.grid.lock().unwrap().term.mode()
    }

    fn reserve_input(&self, data: &[u8]) -> Option<pty::Reservation<'_>> {
        if self.status.ended() || data.is_empty() {
            return None;
        }
        let reservation = self.signal.input.reserve(data.len());
        if reservation.is_none() {
            self.signal.changes.lock().unwrap().input_full = true;
            self.signal.notify();
        }
        reservation
    }

    pub fn send(&self, data: impl Into<Vec<u8>>) {
        let data = data.into();
        if let Some(reservation) = self.reserve_input(&data) {
            reservation.send(data);
        }
    }

    pub fn type_input(&self, data: impl Into<Vec<u8>>) {
        let data = data.into();
        let Some(reservation) = self.reserve_input(&data) else {
            return;
        };
        // Enter and unbracketed multi-line paste submit with CR. Bracketed
        // paste contains LF, and mouse/focus/terminal replies bypass this path.
        if data.contains(&b'\r')
            || (data == b"\n" && matches!(self.signal.shell, Shell::GitBash | Shell::Wsl(_)))
        {
            let multiline =
                self.signal.shell == Shell::Cmd && data.split(|&b| b == b'\r').nth(2).is_some();
            // Hold the command lock across enqueue, so even an immediate
            // prompt can only retire an already recorded submission.
            let mut command = self.signal.command.lock().unwrap();
            if !reservation.send(data) {
                return;
            }
            if self.signal.shell == Shell::Cmd {
                // An Enter while busy could be a reply to set /p. The CMD
                // title must confirm execution before this hint becomes busy.
                command.cmd_typeahead = command.submitted || command.cmd_running || multiline;
            }
            command.submitted = true;
            if !command.prompt_seen {
                // Custom prompts may not emit OSC 9;9. Check native children
                // after submission even if the command produces no output.
                command.check_background = true;
                drop(command);
                self.signal.changes.lock().unwrap().task_changed = true;
                self.signal.notify();
            }
        } else if !reservation.send(data) {
            return;
        }
        let mut grid = self.grid.lock().unwrap();
        grid.term.selection = None;
        let bottom = grid.bottom();
        grid.set_offset(bottom);
    }

    pub fn paste(&self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if self.mode().contains(TermMode::BRACKETED_PASTE) {
            let text = text.replace(['\x1b', '\x03'], "");
            self.type_input(format!("\x1b[200~{text}\x1b[201~"));
        } else {
            self.type_input(text.replace('\n', "\r"));
        }
    }

    pub fn scroll(&self, scroll: Scroll) {
        let mut grid = self.grid.lock().unwrap();
        grid.term.scroll_display(scroll);
        let bottom = grid.bottom();
        if grid.term.grid().display_offset() < bottom {
            grid.set_offset(bottom);
        }
    }

    pub fn scroll_to_offset(&self, offset: usize) {
        let mut grid = self.grid.lock().unwrap();
        let bottom = grid.bottom();
        grid.set_offset(bottom + offset);
    }

    pub fn clear_history(&self) {
        let mut grid = self.grid.lock().unwrap();
        grid.term.clear_screen(ClearMode::Saved);
        grid.update_viewport(false);
    }

    pub fn has_selection(&self) -> bool {
        self.grid
            .lock()
            .unwrap()
            .term
            .selection
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    }

    pub fn selected(&self) -> Option<String> {
        self.grid
            .lock()
            .unwrap()
            .selected()
            .filter(|t| !t.is_empty())
    }

    pub fn deselect(&self) {
        self.grid.lock().unwrap().term.selection = None;
    }

    pub fn select_all(&self) {
        let term = &mut self.grid.lock().unwrap().term;
        let mut sel = Selection::new(
            SelectionType::Simple,
            Point::new(term.topmost_line(), Column(0)),
            Side::Left,
        );
        sel.update(
            Point::new(term.bottommost_line(), term.last_column()),
            Side::Right,
        );
        term.selection = Some(sel);
    }

    pub fn select(&self, col: usize, row: usize, side: Side, start: Option<SelectionType>) {
        let mut grid = self.grid.lock().unwrap();
        let joined = grid.joined;
        let term = &mut grid.term;
        let p = joined.point(
            Line(row.min(term.screen_lines() - 1) as i32 - term.grid().display_offset() as i32),
            col.min(term.columns() - 1),
        );
        if let Some(kind) = start {
            term.selection = Some(Selection::new(kind, p, side));
        } else if let Some(selection) = &mut term.selection {
            selection.update(p, side);
        }
    }

    pub fn find(&self, query: &str, forward: bool, repeat: bool) -> bool {
        if query.is_empty() {
            self.deselect();
            return false;
        }
        let mut grid = self.grid.lock().unwrap();
        let bottom = grid.bottom();
        let joined = grid.joined;
        let Grid { term, search, .. } = &mut *grid;
        let previous = term.selection.take().and_then(|s| s.to_range(term));
        let origin = match previous.filter(|_| repeat) {
            Some(r) if forward => r.end.add(term, Boundary::None, 1),
            Some(r) => r.start.sub(term, Boundary::None, 1),
            None if forward => Point::new(Line(-(term.grid().display_offset() as i32)), Column(0)),
            None => joined.point(
                term.bottommost_line() - term.grid().display_offset(),
                term.last_column().0,
            ),
        };
        let Some(m) = search.find(term.grid(), query, origin, forward) else {
            return false;
        };
        term.scroll_to_point(*m.start());
        if term.grid().display_offset() < bottom {
            term.scroll_display(Scroll::Delta(
                (bottom - term.grid().display_offset()) as i32,
            ));
        }
        let mut selection = Selection::new(SelectionType::Simple, *m.start(), Side::Left);
        selection.update(*m.end(), Side::Right);
        term.selection = Some(selection);
        true
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.control.stop();
    }
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
