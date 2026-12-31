//! The history rows directly above the inline viewport.
//!
//! A viewport that needs every row leaves no room for them. Scrolling them into
//! the terminal's scrollback would lose them for good: Nori cannot bring rows
//! back from there, only clear it and print the whole conversation again. So
//! they are taken back and printed again once there is room.

use std::collections::VecDeque;

use ratatui::text::Line;

use crate::insert_history::physical_row_count;
use crate::insert_history::wrap_history_lines_for_width;

/// The last lines printed, oldest first, with nothing else between them or
/// between the last one and the viewport.
#[derive(Default)]
pub(super) struct PrintedRows {
    lines: VecDeque<Line<'static>>,
}

impl PrintedRows {
    /// Remember lines just printed above the viewport, on a screen of `rows`
    /// rows. Lines that no longer fit on it are forgotten.
    pub(super) fn push(&mut self, lines: &[Line<'static>], width: u16, rows: u16) {
        let newest = lines.len().saturating_sub(usize::from(rows));
        self.lines
            .extend(wrap_history_lines_for_width(&lines[newest..], width));
        let excess = self.lines.len().saturating_sub(usize::from(rows));
        self.lines.drain(..excess);
    }

    /// Forget every line, because the rows on screen are no longer these.
    pub(super) fn clear(&mut self) {
        self.lines.clear();
    }

    /// Take the newest lines that are whole within the `rows` rows above the
    /// viewport, and the number of rows they cover.
    pub(super) fn take(&mut self, width: u16, rows: u16) -> (Vec<Line<'static>>, u16) {
        let mut covered = 0;
        let mut first = self.lines.len();
        for (index, line) in self.lines.iter().enumerate().rev() {
            let with_line = covered + physical_row_count(line, usize::from(width));
            if with_line > usize::from(rows) {
                break;
            }
            covered = with_line;
            first = index;
        }
        let taken = self.lines.drain(first..).collect();
        self.lines.clear();
        (taken, covered as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn printed(lines: &[&str]) -> PrintedRows {
        let lines: Vec<Line<'static>> = lines
            .iter()
            .map(|line| Line::from((*line).to_string()))
            .collect();
        let mut rows = PrintedRows::default();
        rows.push(&lines, 10, 4);
        rows
    }

    fn taken(mut rows: PrintedRows, above_viewport: u16) -> (Vec<String>, u16) {
        let (lines, covered) = rows.take(10, above_viewport);
        (lines.iter().map(Line::to_string).collect(), covered)
    }

    #[test]
    fn rows_that_nori_did_not_print_are_not_counted() {
        let rows = printed(&["one", "two"]);

        assert_eq!(taken(rows, 4), (vec!["one".into(), "two".into()], 2));
    }

    /// The terminal keeps the rows that already left the screen.
    #[test]
    fn lines_above_the_screen_are_left_in_the_scrollback() {
        let rows = printed(&["one", "two", "three"]);

        assert_eq!(taken(rows, 2), (vec!["two".into(), "three".into()], 2));
    }

    /// A long link is one line on several rows, so it cannot be taken in part.
    #[test]
    fn a_line_partly_above_the_screen_is_left_whole() {
        let link = "https://example.com/a";
        let rows = printed(&[link, "end"]);
        assert_eq!(taken(rows, 3), (vec!["end".into()], 1));

        let rows = printed(&[link, "end"]);
        assert_eq!(taken(rows, 4), (vec![link.into(), "end".into()], 4));
    }
}
