use super::*;

pub(super) fn config(lines: usize) -> Config {
    Config {
        scrolling_history: lines,
        default_cursor_style: CursorStyle {
            shape: CursorShape::Beam,
            blinking: false,
        },
        osc52: Osc52::Disabled,
        ..Config::default()
    }
}

/// Alacritty splits every row before dropping rows beyond the history limit.
/// Only drop a prefix if the remaining complete lines alone fill that limit
/// at the new width. Do not split a soft wrap or disturb a scrolled viewport.
pub(super) fn prune_before_reflow(term: &mut Term<Proxy>, width: usize, limit: usize) {
    let grid = term.grid();
    let history = grid.history_size();
    if limit == 0
        || history < 128
        || grid.display_offset() != 0
        || width * 4 > grid.columns() * 3
        || history * grid.columns().div_ceil(width) <= limit
    {
        return;
    }
    let mut guaranteed = 0;
    for keep in 1..history {
        let line = Line(-(keep as i32));
        let row = &grid[line];
        // Ignore continuations when counting. For a hard row, sample a
        // printable cell in each potential fragment, starting at the end.
        // Missing a fragment only makes us keep more data for the full reflow.
        if wrapped_columns(row).is_none() {
            let mut fragments = grid.columns().div_ceil(width);
            while fragments > 1 {
                let cell = &row[Column((fragments - 1) * width)];
                if !matches!(cell.c, ' ' | '\t' | '\0') {
                    break;
                }
                fragments -= 1;
            }
            guaranteed += fragments;
        }
        // Short logs often need no splitting at all. If the newest rows
        // give no useful savings, skip a second pass over the whole buffer.
        if keep == 64 && guaranteed <= keep {
            return;
        }
        if guaranteed >= limit && wrapped_columns(&grid[line - 1usize]).is_none() {
            term.grid_mut().update_history(keep);
            term.grid_mut().update_history(limit);
            return;
        }
    }
}

impl Session {
    /// A short transcript can leave nearly 1,000 spare rows. Drop those
    /// allocations when an idle pane leaves the screen. Never wait on an
    /// active reader or discard any of the actual scrollback.
    pub fn release_spare_rows(&self) {
        if !self.has_task()
            && let Ok(mut grid) = self.grid.try_lock()
            && !grid.history_compacted
            && !grid.term.mode().contains(TermMode::ALT_SCREEN)
        {
            grid.term.grid_mut().truncate();
        }
    }

    pub fn set_history_limit(&self, lines: usize) {
        let mut grid = self.grid.lock().unwrap();
        if grid.history_limit == lines {
            return;
        }
        let follow = grid.term.grid().display_offset() == grid.bottom();
        let shrinking = lines < grid.history_limit;
        grid.history_limit = lines;
        grid.history_compacted = false;
        grid.term.set_options(config(lines));
        if !grid.term.mode().contains(TermMode::ALT_SCREEN) {
            if shrinking {
                // Release even Alacritty's spare rows for a background pane.
                grid.term.grid_mut().truncate();
                grid.history_compacted = grid.term.history_size() == lines;
            }
            grid.update_viewport(follow);
        } else if shrinking {
            grid.bottom_offset = grid.bottom_offset.min(lines);
        }
    }

    pub fn history_budget(&self, lines: usize, bytes_per_pane: Option<usize>) -> usize {
        bytes_per_pane.map_or(lines, |bytes| {
            lines.min(bytes / (usize::from(self.size.cols) * size_of::<Cell>()))
        })
    }
}
