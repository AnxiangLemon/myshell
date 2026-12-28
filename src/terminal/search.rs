//! Literal search over terminal cells. Keep only the last pattern-length
//! coordinates, so even a megabyte of wrapped output needs no text snapshot.
use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::{Cell, Flags, LineLength};
use alacritty_terminal::term::search::Match;

use super::wrapped_columns;

#[derive(Default)]
pub(super) struct Search {
    query: String,
    missing: bool,
    forward: bool,
    ignore_case: bool,
    chars: Vec<char>,
    fallback: Vec<usize>,
    points: Vec<Point>,
    head: usize,
    matched: usize,
}

impl Search {
    pub(super) fn invalidate(&mut self) {
        self.missing = false;
    }

    // A full miss covers both traversal directions and any starting
    // position. Appending characters cannot produce a hit unless the
    // new query switches from case folding to exact matching.
    pub(super) fn known_miss(&self, query: &str) -> bool {
        self.missing
            && query
                .strip_prefix(&self.query)
                .is_some_and(|suffix| !self.ignore_case || !suffix.chars().any(char::is_uppercase))
    }

    // Knuth-Morris-Pratt avoids rescanning long runs of the same character.
    // Precompute in traversal order and reuse the table on Find Next.
    fn prepare(&mut self, query: &str, forward: bool) {
        if self.forward == forward && self.query == query {
            return;
        }
        self.query.clear();
        self.query.push_str(query);
        self.forward = forward;
        self.ignore_case = !query.chars().any(char::is_uppercase);
        self.chars.clear();
        self.chars.extend(query.chars());
        if !forward {
            self.chars.reverse();
        }
        let n = self.chars.len();
        self.points.resize(n, Point::default());
        self.head = 0;
        self.fallback.resize(n, 0);
        for i in 1..n {
            let mut j = self.fallback[i - 1];
            while j > 0 && self.chars[i] != self.chars[j] {
                j = self.fallback[j - 1];
            }
            self.fallback[i] = j + usize::from(self.chars[i] == self.chars[j]);
        }
    }

    #[inline]
    fn push(&mut self, ch: char, point: Point) -> Option<Match> {
        let c = if !self.ignore_case {
            ch
        } else if ch.is_ascii() {
            ch.to_ascii_lowercase()
        } else {
            ch.to_lowercase().next().unwrap_or(ch)
        };
        while c != self.chars[self.matched] {
            if self.matched == 0 {
                return None;
            }
            self.matched = self.fallback[self.matched - 1];
        }
        self.points[self.head] = point;
        self.head += 1;
        if self.head == self.points.len() {
            self.head = 0;
        }
        self.matched += 1;
        if self.matched == self.chars.len() {
            let first = self.points[self.head];
            return Some(first.min(point)..=first.max(point));
        }
        None
    }

    #[inline]
    fn cell(&mut self, cell: &Cell, point: Point) -> Option<Match> {
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            return None;
        }
        // Each combining character maps back to its base cell. Reverse
        // traversal must also reverse the order within that single cell.
        let Some(marks) = cell.zerowidth() else {
            return self.push(cell.c, point);
        };
        if self.forward {
            self.push(cell.c, point)
                .or_else(|| marks.iter().find_map(|&ch| self.push(ch, point)))
        } else {
            marks
                .iter()
                .rev()
                .find_map(|&ch| self.push(ch, point))
                .or_else(|| self.push(cell.c, point))
        }
    }

    pub(super) fn find(
        &mut self,
        grid: &Grid<Cell>,
        query: &str,
        origin: Point,
        forward: bool,
    ) -> Option<Match> {
        if self.known_miss(query) {
            return None;
        }
        self.missing = false;
        self.prepare(query, forward);
        let first = grid.topmost_line().0;
        let last = grid.bottommost_line().0;
        let edge = if forward { first } else { last };
        for restart in [false, true] {
            self.matched = 0;
            let mut line = if restart { edge } else { origin.line.0 };
            while (first..=last).contains(&line) {
                let row = &grid[Line(line)];
                let wrap = wrapped_columns(row);
                let width = wrap.unwrap_or_else(|| row.line_length().0);
                if !forward && wrap.is_none() {
                    self.matched = 0;
                }
                // After wrapping around the buffer, finish a match crossing
                // the original point, but do not scan the entire buffer twice.
                let past = if forward {
                    line > origin.line.0
                } else {
                    line < origin.line.0
                };
                if restart && past && self.matched == 0 {
                    break;
                }
                let here = !restart && line == origin.line.0;
                let mut visit =
                    |col| self.cell(&row[Column(col)], Point::new(Line(line), Column(col)));
                let found = if forward {
                    let start = if here { origin.column.0 } else { 0 };
                    (start..width).find_map(&mut visit)
                } else {
                    let end = if here {
                        width.min(origin.column.0 + 1)
                    } else {
                        width
                    };
                    (0..end).rev().find_map(&mut visit)
                };
                if found.is_some() {
                    return found;
                }
                if forward && wrap.is_none() {
                    self.matched = 0;
                }
                line += if forward { 1 } else { -1 };
            }
        }
        self.missing = true;
        None
    }
}
