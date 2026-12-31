use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use ratatui::layout::Size;
use ratatui::text::Line;

use crate::history_cell::AgentMarkdownCell;
use crate::history_cell::AgentMessageCell;
use crate::history_cell::HistoryCell;

pub(crate) const MAX_REFLOW_CELLS: usize = 1_000;
pub(crate) const MAX_REFLOW_ROWS: usize = 10_000;
pub(crate) const REFLOW_DEBOUNCE: Duration = Duration::from_millis(75);
const HISTORY_TRUNCATED_NOTICE: &str = "… history truncated";

#[derive(Debug, Default)]
pub(crate) struct TranscriptReflowState {
    last_observed_size: Option<Size>,
    last_change: Option<Instant>,
    /// The current size was seen before its resize event was.
    resize_event_due: bool,
    pending_until: Option<Instant>,
    resize_requested_during_stream: bool,
}

impl TranscriptReflowState {
    /// Schedule a reprint when a resize may have left the screen wrong; true
    /// when it did. `resized` says a resize event arrived since the last call.
    ///
    /// - A new width: the terminal rewraps its rows.
    /// - A resize that ends at the same size: the window shrank and grew back
    ///   between two draws, and the terminal does not restore the rows it
    ///   rewrapped or dropped on the way.
    /// - Changes in quick succession, of the height too: the terminal moves its
    ///   rows while a frame for the previous size is being drawn.
    ///
    /// One new height moves whole rows, which `Tui::draw` follows. It does not
    /// reprint, because that clears the terminal's scrollback.
    pub(crate) fn note_size(&mut self, size: Size, resized: bool, now: Instant) -> bool {
        let Some(previous) = self.last_observed_size.replace(size) else {
            return false;
        };
        let changed = previous != size;
        let came_back = resized && !changed && !self.resize_event_due;
        self.resize_event_due = !resized && (changed || self.resize_event_due);
        if !changed && !came_back {
            return false;
        }
        let in_succession = self
            .last_change
            .replace(now)
            .is_some_and(|last| now.duration_since(last) < REFLOW_DEBOUNCE);
        if previous.width == size.width && !came_back && !in_succession {
            return false;
        }
        self.pending_until = Some(now + REFLOW_DEBOUNCE);
        true
    }

    pub(crate) fn schedule_immediate(&mut self) {
        self.pending_until = Some(Instant::now());
    }

    pub(crate) fn cancel(&mut self) {
        self.pending_until = None;
        self.resize_requested_during_stream = false;
    }

    pub(crate) fn has_pending_reflow(&self) -> bool {
        self.pending_until.is_some()
    }

    pub(crate) fn pending_until(&self) -> Option<Instant> {
        self.pending_until
    }

    pub(crate) fn pending_is_due(&self, now: Instant) -> bool {
        self.pending_until.is_some_and(|deadline| now >= deadline)
    }

    pub(crate) fn mark_reflowed(&mut self) {
        self.pending_until = None;
    }

    pub(crate) fn mark_resize_requested_during_stream(&mut self) {
        self.resize_requested_during_stream = true;
    }

    pub(crate) fn take_stream_finish_reflow_needed(&mut self) -> bool {
        std::mem::take(&mut self.resize_requested_during_stream)
    }
}

pub(crate) fn consolidate_agent_message_cells(
    transcript_cells: &mut Vec<Arc<dyn HistoryCell>>,
    source: String,
    cwd: &Path,
) -> Option<(std::ops::Range<usize>, Arc<dyn HistoryCell>)> {
    let (range, replacement) = agent_message_consolidation(transcript_cells, source, cwd)?;
    transcript_cells.splice(range.clone(), std::iter::once(replacement.clone()));
    Some((range, replacement))
}

/// The trailing cells of a just-finished agent message, and the one Markdown
/// cell that replaces them.
pub(crate) fn agent_message_consolidation(
    transcript_cells: &[Arc<dyn HistoryCell>],
    source: String,
    cwd: &Path,
) -> Option<(std::ops::Range<usize>, Arc<dyn HistoryCell>)> {
    // The message's cells run from its first cell to the end. When another
    // cell cut into the stream, the first cell is not among the trailing
    // ones, and the whole source would repeat what is already above the cut.
    let end = transcript_cells.len();
    let mut start = end;
    let mut reached_first = false;
    while start > 0 && !reached_first {
        let cell = &transcript_cells[start - 1];
        if !cell.as_any().is::<AgentMessageCell>() {
            break;
        }
        start -= 1;
        reached_first = !cell.is_stream_continuation();
    }
    if !reached_first {
        return None;
    }

    let replacement = Arc::new(AgentMarkdownCell::new(source, cwd)) as Arc<dyn HistoryCell>;
    Some((start..end, replacement))
}

pub(crate) fn has_unconsolidated_agent_message(transcript_cells: &[Arc<dyn HistoryCell>]) -> bool {
    transcript_cells
        .last()
        .is_some_and(|cell| cell.as_any().is::<AgentMessageCell>())
}

pub(crate) fn render_transcript_tail(
    transcript_cells: &[Arc<dyn HistoryCell>],
    width: u16,
) -> Vec<Line<'static>> {
    render_transcript_tail_with_limits(transcript_cells, width, MAX_REFLOW_CELLS, MAX_REFLOW_ROWS)
}

fn render_transcript_tail_with_limits(
    transcript_cells: &[Arc<dyn HistoryCell>],
    width: u16,
    max_cells: usize,
    max_rows: usize,
) -> Vec<Line<'static>> {
    let start = transcript_cells.len().saturating_sub(max_cells);
    let mut truncated = start > 0;
    let mut rendered = Vec::new();
    let mut has_emitted = false;

    for cell in &transcript_cells[start..] {
        let mut lines = cell.display_lines(width);
        if lines.is_empty() {
            continue;
        }
        if !cell.is_stream_continuation() {
            if has_emitted {
                rendered.push(Line::default());
            } else {
                has_emitted = true;
            }
        }
        rendered.append(&mut lines);
    }
    let rendered = crate::insert_history::wrap_history_lines_for_width(&rendered, width);

    if physical_rows(&rendered, width) > max_rows {
        truncated = true;
    }
    if !truncated {
        return rendered;
    }

    let notice = Line::from(HISTORY_TRUNCATED_NOTICE);
    let notice_rows = physical_rows(std::slice::from_ref(&notice), width).saturating_add(1);
    let history_budget = max_rows.saturating_sub(notice_rows);
    let retained = retain_newest_rows(rendered, width, history_budget);
    if max_rows < notice_rows {
        return retained;
    }

    let mut result = Vec::with_capacity(retained.len() + 2);
    result.push(notice);
    result.push(Line::default());
    result.extend(retained);
    result
}

fn retain_newest_rows(
    lines: Vec<Line<'static>>,
    width: u16,
    max_rows: usize,
) -> Vec<Line<'static>> {
    let mut retained = VecDeque::new();
    let mut rows: usize = 0;
    for line in lines.into_iter().rev() {
        let line_rows = physical_rows(std::slice::from_ref(&line), width);
        if rows.saturating_add(line_rows) > max_rows {
            break;
        }
        rows += line_rows;
        retained.push_front(line);
    }
    retained.into_iter().collect()
}

fn physical_rows(lines: &[Line<'_>], width: u16) -> usize {
    let width = usize::from(width.max(1));
    lines
        .iter()
        .map(|line| line.width().max(1).div_ceil(width))
        .sum()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use pretty_assertions::assert_eq;
    use ratatui::text::Line;

    use super::*;
    use crate::history_cell::AgentMessageCell;
    use crate::history_cell::HistoryCell;
    use crate::history_cell::PlainHistoryCell;

    fn plain(lines: &[&str]) -> Arc<dyn HistoryCell> {
        Arc::new(PlainHistoryCell::new(
            lines
                .iter()
                .map(|line| Line::from((*line).to_string()))
                .collect(),
        ))
    }

    fn line_text(lines: &[Line<'_>]) -> Vec<String> {
        lines.iter().map(Line::to_string).collect()
    }

    fn agent(text: &str, continuation: bool) -> Arc<dyn HistoryCell> {
        Arc::new(AgentMessageCell::new(
            vec![Line::from(text.to_string())],
            !continuation,
        ))
    }

    #[test]
    fn a_reply_cut_by_another_cell_keeps_each_row_once() {
        let mut cells = vec![
            agent("## Synthetic heading", false),
            agent("first half", true),
            plain(&["Updated plan"]),
            agent("second half", true),
        ];
        let before: Vec<String> = cells
            .iter()
            .flat_map(|cell| line_text(&cell.display_lines(80)))
            .collect();

        let consolidated = consolidate_agent_message_cells(
            &mut cells,
            "## Synthetic heading\nfirst half\nsecond half\n".to_string(),
            Path::new("/"),
        );

        let after: Vec<String> = cells
            .iter()
            .flat_map(|cell| line_text(&cell.display_lines(80)))
            .collect();
        assert!(consolidated.is_none());
        assert_eq!(after, before);
    }

    #[test]
    fn an_uninterrupted_reply_becomes_one_cell() {
        let mut cells = vec![
            plain(&["Updated plan"]),
            agent("## Synthetic heading", false),
            agent("body", true),
        ];

        let consolidated = consolidate_agent_message_cells(
            &mut cells,
            "## Synthetic heading\nbody\n".to_string(),
            Path::new("/"),
        );

        assert_eq!(consolidated.map(|(range, _)| range), Some(1..3));
        assert_eq!(cells.len(), 2);
    }

    const WIDE: Size = Size::new(100, 24);

    #[test]
    fn the_first_size_does_not_schedule_a_reprint() {
        let mut state = TranscriptReflowState::default();

        assert!(!state.note_size(WIDE, true, Instant::now()));
        assert!(!state.has_pending_reflow());
    }

    #[test]
    fn width_changes_use_a_trailing_seventy_five_millisecond_debounce() {
        let started = Instant::now();
        let mut state = TranscriptReflowState::default();
        state.note_size(WIDE, false, started);

        assert!(state.note_size(Size::new(80, 24), true, started));
        assert!(!state.pending_is_due(started + Duration::from_millis(74)));

        let repeated = started + Duration::from_millis(50);
        assert!(state.note_size(Size::new(120, 24), true, repeated));
        assert!(!state.pending_is_due(started + Duration::from_millis(124)));
        assert!(state.pending_is_due(started + Duration::from_millis(125)));
    }

    #[test]
    fn a_width_that_comes_back_still_needs_a_reprint() {
        let now = Instant::now();
        let mut state = TranscriptReflowState::default();
        state.note_size(WIDE, false, now);
        state.note_size(Size::new(99, 24), true, now);

        assert!(state.note_size(WIDE, true, now));
        assert!(state.has_pending_reflow());
    }

    #[test]
    fn a_resize_that_ends_at_the_same_size_needs_a_reprint() {
        let now = Instant::now();
        let mut state = TranscriptReflowState::default();
        state.note_size(WIDE, false, now);

        assert!(!state.note_size(WIDE, false, now));
        assert!(!state.has_pending_reflow());
        assert!(state.note_size(WIDE, true, now));
        assert!(state.has_pending_reflow());
    }

    /// A reprint clears the terminal's scrollback, so a change that leaves the
    /// rows as they were must not cause one.
    #[test]
    fn a_new_height_does_not_reprint() {
        let now = Instant::now();
        let mut state = TranscriptReflowState::default();
        state.note_size(WIDE, false, now);

        assert!(!state.note_size(Size::new(100, 30), true, now));
        assert!(!state.has_pending_reflow());
    }

    /// The terminal moves its rows again while a frame for the first change is
    /// still being drawn, so the frame lands on the wrong rows.
    #[test]
    fn heights_that_change_in_quick_succession_need_a_reprint() {
        let now = Instant::now();
        let mut state = TranscriptReflowState::default();
        state.note_size(WIDE, false, now);
        state.note_size(Size::new(100, 23), true, now);

        let soon = now + Duration::from_millis(20);
        assert!(state.note_size(Size::new(100, 22), true, soon));
        assert!(state.has_pending_reflow());
        state.mark_reflowed();

        let later = soon + Duration::from_millis(200);
        assert!(!state.note_size(Size::new(100, 21), true, later));
        assert!(!state.has_pending_reflow());
    }

    /// A frame can be drawn at the new size before its resize event is read.
    #[test]
    fn the_late_event_of_a_new_height_does_not_reprint() {
        let now = Instant::now();
        let taller = Size::new(100, 30);
        let mut state = TranscriptReflowState::default();
        state.note_size(WIDE, false, now);

        assert!(!state.note_size(taller, false, now));
        assert!(!state.note_size(taller, true, now));
        assert!(!state.has_pending_reflow());
        assert!(state.note_size(taller, true, now));
    }

    #[test]
    fn row_cap_can_trim_inside_one_large_cell_and_counts_the_notice() {
        let cells = vec![plain(&["one", "two", "three", "four", "five", "six"])];

        let rendered = render_transcript_tail_with_limits(&cells, 80, 10, 5);

        assert_eq!(
            line_text(&rendered),
            vec!["… history truncated", "", "four", "five", "six",]
        );
    }

    #[test]
    fn row_cap_counts_the_same_word_wrapping_as_history_insertion() {
        let cells = vec![plain(&["aaaaa bbbbb ccccc ddddd eeeee"])];

        let rendered = render_transcript_tail_with_limits(&cells, 10, 10, 4);

        assert_eq!(
            line_text(&rendered),
            vec!["… history truncated", "", "eeeee"]
        );
    }

    #[test]
    fn default_cell_cap_keeps_the_newest_thousand_without_mutating_transcript() {
        let cells = (0..1_001)
            .map(|index| plain(&[&format!("cell {index}")]))
            .collect::<Vec<_>>();

        let rendered = line_text(&render_transcript_tail(&cells, 80));

        assert_eq!(cells.len(), 1_001);
        assert_eq!(&rendered[..2], &["… history truncated", ""]);
        assert!(rendered.iter().any(|line| line == "cell 1"));
        assert!(!rendered.iter().any(|line| line == "cell 0"));
        assert_eq!(rendered.last().map(String::as_str), Some("cell 1000"));
    }

    #[test]
    fn default_row_cap_includes_the_notice_and_keeps_the_newest_rows() {
        let source = (0..10_001)
            .map(|index| format!("row {index}"))
            .collect::<Vec<_>>();
        let cell: Arc<dyn HistoryCell> = Arc::new(PlainHistoryCell::new(
            source.iter().cloned().map(Line::from).collect(),
        ));

        let rendered = line_text(&render_transcript_tail(&[cell], 80));

        assert_eq!(rendered.len(), 10_000);
        assert_eq!(&rendered[..2], &["… history truncated", ""]);
        assert_eq!(rendered[2], "row 3");
        assert_eq!(rendered.last().map(String::as_str), Some("row 10000"));
    }

    #[test]
    fn message_ending_in_a_table_is_separated_from_the_next_cell_like_prose() {
        let transcript = |message: &str| {
            let cells: Vec<Arc<dyn HistoryCell>> = vec![
                Arc::new(crate::history_cell::AgentMarkdownCell::new(
                    message.to_string(),
                    Path::new("/tmp"),
                )),
                Arc::new(crate::history_cell::new_user_prompt(
                    "and again".to_string(),
                )),
            ];
            line_text(&render_transcript_tail(&cells, 60))
                .into_iter()
                .map(|line| line.trim_end().to_string())
                .collect::<Vec<_>>()
        };
        let gap_before_next_cell = |lines: &[String], last_message_line: &str| {
            let end = lines
                .iter()
                .position(|line| line.contains(last_message_line))
                .expect("message line present");
            lines[end + 1..].to_vec()
        };

        let table = transcript(
            "Here is the inventory:\n\n| Fruit | Color | Count |\n| --- | --- | --- |\n| Apple | Red | 3 |\n| Banana | Yellow | 5 |\n",
        );
        let prose = transcript("Here is the inventory:\n\nThat is all for today.\n");

        assert_eq!(
            gap_before_next_cell(&table, "Banana"),
            gap_before_next_cell(&prose, "That is all for today."),
        );
        insta::assert_snapshot!(table.join("\n"));
    }

    #[test]
    fn consolidation_preserves_neighbor_order_and_reflows_the_message_once() {
        let mut cells: Vec<Arc<dyn HistoryCell>> = vec![
            plain(&["tool"]),
            Arc::new(AgentMessageCell::new(vec![Line::from("first")], true)),
            Arc::new(AgentMessageCell::new(vec![Line::from("second")], false)),
        ];

        assert!(has_unconsolidated_agent_message(&cells));

        let consolidation = consolidate_agent_message_cells(
            &mut cells,
            "first paragraph with enough words to wrap at a narrow width\n\nsecond paragraph"
                .to_string(),
            Path::new("/tmp"),
        );

        assert!(consolidation.is_some());
        assert!(!has_unconsolidated_agent_message(&cells));
        assert_eq!(cells.len(), 2);
        let wide = line_text(&render_transcript_tail(&cells, 80));
        let narrow = line_text(&render_transcript_tail(&cells, 28));
        assert_eq!(wide.iter().filter(|line| line.contains("tool")).count(), 1);
        assert_eq!(wide.iter().filter(|line| line.contains("first")).count(), 1);
        assert_eq!(
            wide.iter().filter(|line| line.contains("second")).count(),
            1
        );
        assert_eq!(wide.first().map(String::as_str), Some("tool"));
        assert!(narrow.len() > wide.len());
    }
}
