//! The newest history rows on screen, so a popup can draw over them.
//!
//! Inline, finished history sits in the terminal above the bottom viewport.
//! When the viewport grows taller than the free rows below the prompt (a tall
//! popup), it stretches up over those history rows instead of scrolling them
//! into the scrollback. The rows it covers are redrawn from this record when
//! the viewport shrinks again. History that arrives while rows are covered
//! waits until they are uncovered, so it lands after them in the order it was
//! written.
//!
//! The record is bottom-aligned at the anchor: the viewport top when nothing
//! is covered, `covered` rows below the viewport top while stretched. Anything
//! that moves the viewport or changes the screen without going through the
//! record (a resize, a reprint, resuming from a suspend) resets it; rows that
//! were still covered go back into pending history.

use std::collections::VecDeque;

use ratatui::text::Line;

use crate::insert_history::physical_row_count;
use crate::insert_history::wrap_history_lines_for_width;

struct RecordedLine {
    line: Line<'static>,
    rows: u16,
}

/// A recorded line, the screen row it starts on, and how many rows it takes.
pub(crate) struct PlacedLine {
    pub(crate) top: u16,
    pub(crate) rows: u16,
    pub(crate) line: Line<'static>,
}

#[derive(Default)]
pub(crate) struct CoveredHistory {
    lines: VecDeque<RecordedLine>,
    rows: u16,
    width: u16,
    covered: u16,
    /// The inline viewport top after the last inline draw.
    viewport_top: Option<u16>,
}

impl CoveredHistory {
    /// Forget everything on screen; nothing is covered.
    pub(crate) fn reset(&mut self) {
        self.lines.clear();
        self.rows = 0;
        self.covered = 0;
    }

    /// Reset unless the viewport is where the last inline draw left it, at the
    /// width the record was wrapped for. Returns the lines that were covered:
    /// the record was their only copy, so they go back into history.
    pub(crate) fn take_if_moved(&mut self, viewport_top: u16, width: u16) -> Vec<Line<'static>> {
        if self.viewport_top == Some(viewport_top) && self.width == width {
            return Vec::new();
        }
        let covered = match self.viewport_top {
            Some(top) if self.covered > 0 => {
                let anchor = top.saturating_add(self.covered);
                self.lines_overlapping(anchor, top, anchor)
            }
            Some(_) | None => Vec::new(),
        };
        self.reset();
        self.width = width;
        covered.into_iter().map(|placed| placed.line).collect()
    }

    pub(crate) fn note_viewport_top(&mut self, viewport_top: u16) {
        self.viewport_top = Some(viewport_top);
    }

    pub(crate) fn covered(&self) -> u16 {
        self.covered
    }

    pub(crate) fn set_covered(&mut self, covered: u16) {
        self.covered = covered;
    }

    /// Recorded rows that end at `anchor` and are still on screen.
    pub(crate) fn rows_above(&self, anchor: u16) -> u16 {
        self.rows.min(anchor)
    }

    /// Record history just written above the anchor. Keeps about a screen of
    /// rows.
    pub(crate) fn record(&mut self, lines: &[Line<'static>], screen_height: u16) {
        let width = usize::from(self.width.max(1));
        for line in wrap_history_lines_for_width(lines, self.width) {
            let rows = u16::try_from(physical_row_count(&line, width)).unwrap_or(u16::MAX);
            self.rows = self.rows.saturating_add(rows);
            self.lines.push_back(RecordedLine { line, rows });
        }
        while let Some(oldest) = self.lines.front() {
            if self.rows.saturating_sub(oldest.rows) < screen_height {
                break;
            }
            self.rows -= oldest.rows;
            self.lines.pop_front();
        }
    }

    /// Recorded lines that end at `anchor` and overlap the rows `from..to`,
    /// oldest first. A line starting above the top of the screen is left out.
    pub(crate) fn lines_overlapping(&self, anchor: u16, from: u16, to: u16) -> Vec<PlacedLine> {
        let mut placed = Vec::new();
        let mut bottom = i32::from(anchor);
        for recorded in self.lines.iter().rev() {
            if bottom <= i32::from(from) {
                break;
            }
            let top = bottom - i32::from(recorded.rows);
            if top < i32::from(to)
                && let Ok(top) = u16::try_from(top)
            {
                placed.push(PlacedLine {
                    top,
                    rows: recorded.rows,
                    line: recorded.line.clone(),
                });
            }
            bottom = top;
        }
        placed.reverse();
        placed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn texts(placed: &[PlacedLine]) -> Vec<(u16, String)> {
        placed
            .iter()
            .map(|placed| (placed.top, placed.line.to_string()))
            .collect()
    }

    #[test]
    fn lines_are_placed_upward_from_the_anchor() {
        let mut history = CoveredHistory::default();
        history.take_if_moved(10, 20);
        let lines: Vec<Line<'static>> = (1..=4).map(|n| Line::from(format!("row {n}"))).collect();
        history.record(&lines, 24);

        assert_eq!(
            texts(&history.lines_overlapping(10, 8, 10)),
            vec![(8, "row 3".to_string()), (9, "row 4".to_string())]
        );
        assert_eq!(history.rows_above(10), 4);
        assert_eq!(history.rows_above(3), 3);
    }

    #[test]
    fn only_about_a_screen_of_rows_is_kept() {
        let mut history = CoveredHistory::default();
        history.take_if_moved(5, 20);
        let lines: Vec<Line<'static>> = (1..=30).map(|n| Line::from(format!("row {n}"))).collect();
        history.record(&lines, 6);

        assert_eq!(history.rows_above(24), 6);
    }

    #[test]
    fn the_record_survives_only_while_the_viewport_stays_put() {
        let mut history = CoveredHistory::default();
        history.take_if_moved(10, 20);
        history.record(&[Line::from("row")], 24);
        history.note_viewport_top(10);

        history.take_if_moved(10, 20);
        assert_eq!(history.rows_above(10), 1);

        history.take_if_moved(10, 30);
        assert_eq!(history.rows_above(10), 0, "a new width forgets the record");

        history.record(&[Line::from("row")], 24);
        history.note_viewport_top(10);
        history.take_if_moved(4, 30);
        assert_eq!(
            history.rows_above(10),
            0,
            "a moved viewport forgets the record"
        );
    }

    #[test]
    fn covered_lines_come_back_when_the_viewport_moves() {
        let mut history = CoveredHistory::default();
        history.take_if_moved(10, 20);
        let lines: Vec<Line<'static>> = (1..=4).map(|n| Line::from(format!("row {n}"))).collect();
        history.record(&lines, 24);
        history.set_covered(2);
        history.note_viewport_top(8);

        let returned: Vec<String> = history
            .take_if_moved(15, 20)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(returned, vec!["row 3".to_string(), "row 4".to_string()]);
        assert_eq!(history.take_if_moved(15, 20).len(), 0);
    }

    #[test]
    fn a_line_wider_than_the_screen_takes_several_rows() {
        let mut history = CoveredHistory::default();
        history.take_if_moved(10, 10);
        history.record(
            &[
                Line::from("short"),
                Line::from("https://example.test/a/long/path"),
            ],
            24,
        );

        let placed = history.lines_overlapping(10, 0, 10);
        let rows: Vec<(u16, u16)> = placed.iter().map(|p| (p.top, p.rows)).collect();
        assert_eq!(rows, vec![(5, 1), (6, 4)]);
        assert_eq!(history.rows_above(10), 5);
    }
}
