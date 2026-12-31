use crate::history_cell::HistoryCell;
use crate::history_cell::{self};
use crate::render::Insets;
use crate::render::renderable::Renderable;
use crate::render::renderable::RenderableExt;
use crate::render::renderable::RenderableItem;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;
use std::time::Duration;
use std::time::Instant;

use super::StreamState;

/// How long an answer must be silent before its unfinished text shows. Longer
/// than the gaps in a normal stream, whose lines show once they are complete.
pub(crate) const QUIET_AFTER: Duration = Duration::from_secs(1);

/// Controller that manages newline-gated streaming, header emission, and
/// commit animation across streams.
pub(crate) struct StreamController {
    state: StreamState,
    finishing_after_drain: bool,
    header_emitted: bool,
    /// A newline arrived since the last render. Lines only become visible
    /// on a commit tick or at finalize, so rendering waits for those: a
    /// burst of chunks between ticks renders once instead of once a chunk.
    unrendered_lines: bool,
    last_delta: Instant,
    /// The end of the text that is not in the history yet, shown once the
    /// answer went quiet and until a line of it reaches the history. The agent
    /// may never send more, nor say that it is done.
    unfinished: Option<Vec<Line<'static>>>,
    /// Text arrived since `unfinished` was rendered.
    unfinished_is_stale: bool,
}

impl StreamController {
    pub(crate) fn new(width: Option<usize>) -> Self {
        Self {
            state: StreamState::new(width),
            finishing_after_drain: false,
            header_emitted: false,
            unrendered_lines: false,
            last_delta: Instant::now(),
            unfinished: None,
            unfinished_is_stale: false,
        }
    }

    /// Push a delta; true when it finished a line, so the commit animation
    /// should run to show it.
    pub(crate) fn push(&mut self, delta: &str) -> bool {
        let state = &mut self.state;
        if !delta.is_empty() {
            state.has_seen_delta = true;
        }
        state.collector.push_delta(delta);
        let finished_a_line = delta.contains('\n');
        self.unrendered_lines |= finished_a_line;
        self.last_delta = Instant::now();
        self.unfinished_is_stale = true;
        finished_a_line
    }

    /// Finalize the active stream. Drain and emit now.
    pub(crate) fn finalize(&mut self) -> (Option<Box<dyn HistoryCell>>, Option<String>) {
        // Finalize collector first.
        let (remaining, source) = {
            let state = &mut self.state;
            state.collector.finalize_and_drain()
        };
        // Collect all output first to avoid emitting headers when there is no content.
        let mut out_lines = Vec::new();
        {
            let state = &mut self.state;
            if !remaining.is_empty() {
                state.enqueue(remaining);
            }
            let step = state.drain_all();
            out_lines.extend(step);
        }

        // Cleanup
        self.state.clear();
        self.finishing_after_drain = false;
        self.unrendered_lines = false;
        self.unfinished = None;
        let cell = self.emit(out_lines);
        let source = (!source.is_empty()).then_some(source);
        (cell, source)
    }

    /// Step animation: commit at most one queued line and handle end-of-drain cleanup.
    pub(crate) fn on_commit_tick(&mut self) -> (Option<Box<dyn HistoryCell>>, bool) {
        if std::mem::take(&mut self.unrendered_lines) {
            let newly_completed = self.state.collector.commit_complete_lines();
            self.state.enqueue(newly_completed);
        }
        let step = self.state.step();
        (self.emit(step), self.state.is_idle())
    }

    /// Before a draw: show the unfinished text too once the answer has been
    /// silent for [`QUIET_AFTER`], and keep it up to date from then on. Returns
    /// how long until then, if it is not due yet.
    pub(crate) fn refresh_unfinished(&mut self, now: Instant) -> Option<Duration> {
        if self.unrendered_lines || !self.state.is_idle() {
            // Finished lines go first. The commit animation draws again.
            return None;
        }
        if self.unfinished.is_none() {
            let wait = QUIET_AFTER.saturating_sub(now.saturating_duration_since(self.last_delta));
            if !wait.is_zero() {
                return Some(wait);
            }
        } else if !self.unfinished_is_stale {
            return None;
        }
        let mut lines = self.state.collector.uncommitted_lines();
        let most = usize::from(MAX_PREVIEW_ROWS);
        if lines.len() > most {
            // This may be the only place the text ever shows, so say that it is cut.
            let above = lines.len() - (most - 1);
            lines.splice(..above, [format!("… {above} lines above").dim().into()]);
        }
        self.unfinished = Some(lines);
        self.unfinished_is_stale = false;
        None
    }

    /// The answer's lines that arrived but may still change, to show below
    /// the history until they settle: at most a few rows, the newest ones.
    /// Shown only once every settled line is in the history, so the order on
    /// screen stays the order of the answer.
    pub(crate) fn preview(&self) -> Option<RenderableItem<'static>> {
        let held = match &self.unfinished {
            Some(unfinished) => unfinished,
            None => self.state.collector.held_lines(),
        };
        if !self.state.is_idle() || held.is_empty() {
            return None;
        }
        let cell = history_cell::AgentMessageCell::new(held.to_vec(), !self.header_emitted);
        let top = u16::from(!cell.is_stream_continuation());
        Some(HeldPreview(Box::new(cell)).inset(Insets::tlbr(top, 0, 0, 0)))
    }

    /// Every line of the answer that is final so far, emitted at once, so a
    /// cell from outside the answer can follow them without splitting a
    /// paragraph. The stream carries on.
    pub(crate) fn drain_settled(&mut self) -> Option<Box<dyn HistoryCell>> {
        if std::mem::take(&mut self.unrendered_lines) {
            let newly_completed = self.state.collector.commit_complete_lines();
            self.state.enqueue(newly_completed);
        }
        let lines = self.state.drain_all();
        self.emit(lines)
    }

    fn emit(&mut self, lines: Vec<Line<'static>>) -> Option<Box<dyn HistoryCell>> {
        if lines.is_empty() {
            return None;
        }
        self.unfinished = None;
        Some(Box::new(history_cell::AgentMessageCell::new(lines, {
            let header_emitted = self.header_emitted;
            self.header_emitted = true;
            !header_emitted
        })))
    }
}

/// Rows of held lines shown at most; a longer held paragraph shows its end.
const MAX_PREVIEW_ROWS: u16 = 10;

struct HeldPreview(Box<dyn HistoryCell>);

impl Renderable for HeldPreview {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        self.0.render(area, buf);
    }

    fn desired_height(&self, width: u16) -> u16 {
        Renderable::desired_height(&self.0, width).min(MAX_PREVIEW_ROWS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn lines_to_plain_strings(lines: &[ratatui::text::Line<'_>]) -> Vec<String> {
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.clone())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .collect()
    }

    fn shown(ctrl: &StreamController) -> String {
        let Some(preview) = ctrl.preview() else {
            return String::new();
        };
        let area = Rect::new(0, 0, 40, preview.desired_height(40));
        let mut buf = Buffer::empty(area);
        preview.render(area, &mut buf);
        (0..area.height)
            .map(|y| {
                let row: String = (0..area.width).map(|x| buf[(x, y)].symbol()).collect();
                format!("{}\n", row.trim_end())
            })
            .collect()
    }

    fn commit_all(ctrl: &mut StreamController) -> Vec<String> {
        let mut lines = Vec::new();
        while let (Some(cell), _) = ctrl.on_commit_tick() {
            lines.extend(lines_to_plain_strings(&cell.transcript_lines(u16::MAX)));
        }
        lines
    }

    #[test]
    fn unfinished_text_shows_only_after_a_quiet_moment() {
        let mut ctrl = StreamController::new(None);
        ctrl.push("Pick one:\n\n1. First\n2. Sec");
        let mut history = commit_all(&mut ctrl);
        let arrived = Instant::now();

        assert!(ctrl.refresh_unfinished(arrived).is_some());
        assert!(!shown(&ctrl).contains("2. Sec"));
        assert_eq!(ctrl.refresh_unfinished(arrived + QUIET_AFTER), None);
        insta::assert_snapshot!(shown(&ctrl), @"
        1. First
        2. Sec
        ");

        ctrl.push("ond");
        ctrl.refresh_unfinished(Instant::now());
        assert!(shown(&ctrl).contains("2. Second"), "it grows with the text");

        history.extend(lines_to_plain_strings(
            &ctrl.finalize().0.unwrap().transcript_lines(u16::MAX),
        ));
        assert_eq!(
            history,
            ["• Pick one:", "  ", "  1. First", "  2. Second"],
            "what was shown is written to history once"
        );
    }

    #[test]
    fn a_quiet_answer_shows_its_open_table() {
        let mut ctrl = StreamController::new(None);
        ctrl.push("| Mark | Step |\n|---|---|\n| done | Tests pass |");
        commit_all(&mut ctrl);
        ctrl.refresh_unfinished(Instant::now() + QUIET_AFTER);

        insta::assert_snapshot!(shown(&ctrl), @"
        • Mark  Step
          ━━━━  ━━━━━━━━━━
          done  Tests pass
        ");
    }

    #[test]
    fn a_quiet_answer_does_not_show_a_no_response_marker() {
        let mut ctrl = StreamController::new(None);
        ctrl.push("<no-res");
        ctrl.refresh_unfinished(Instant::now() + QUIET_AFTER);
        assert_eq!(shown(&ctrl), "");
        ctrl.push("ponse/>");
        ctrl.refresh_unfinished(Instant::now());
        assert_eq!(shown(&ctrl), "");
    }

    #[test]
    fn long_unfinished_text_says_that_it_is_cut() {
        let mut ctrl = StreamController::new(None);
        ctrl.push("| Row |\n|---|\n");
        for row in 1..=20 {
            ctrl.push(&format!("| {row} |\n"));
        }
        commit_all(&mut ctrl);
        ctrl.refresh_unfinished(Instant::now() + QUIET_AFTER);

        insta::assert_snapshot!(shown(&ctrl), @"
        • … 32 lines above
          16
          ───
          17
          ───
          18
          ───
          19
          ───
          20
        ");
    }

    /// Otherwise it would show, go away with the commit, and come back.
    #[test]
    fn text_after_a_finished_line_waits_for_its_own_quiet_moment() {
        let mut ctrl = StreamController::new(None);
        ctrl.push("Alpha unfin");
        ctrl.refresh_unfinished(Instant::now() + QUIET_AFTER);
        assert!(shown(&ctrl).contains("Alpha unfin"));

        ctrl.push("ished.\n\nBeta");
        for _ in 0..2 {
            ctrl.refresh_unfinished(Instant::now());
            assert!(!shown(&ctrl).contains("Beta"));
            commit_all(&mut ctrl);
        }
        ctrl.refresh_unfinished(Instant::now() + QUIET_AFTER);
        assert!(shown(&ctrl).contains("Beta"));
    }

    #[tokio::test]
    async fn controller_loose_vs_tight_with_commit_ticks_matches_full() {
        let mut ctrl = StreamController::new(None);
        let mut lines = Vec::new();

        // Exact deltas from the session log (section: Loose vs. tight list items)
        let deltas = vec![
            "\n\n",
            "Loose",
            " vs",
            ".",
            " tight",
            " list",
            " items",
            ":\n",
            "1",
            ".",
            " Tight",
            " item",
            "\n",
            "2",
            ".",
            " Another",
            " tight",
            " item",
            "\n\n",
            "1",
            ".",
            " Loose",
            " item",
            " with",
            " its",
            " own",
            " paragraph",
            ".\n\n",
            "  ",
            " This",
            " paragraph",
            " belongs",
            " to",
            " the",
            " same",
            " list",
            " item",
            ".\n\n",
            "2",
            ".",
            " Second",
            " loose",
            " item",
            " with",
            " a",
            " nested",
            " list",
            " after",
            " a",
            " blank",
            " line",
            ".\n\n",
            "  ",
            " -",
            " Nested",
            " bullet",
            " under",
            " a",
            " loose",
            " item",
            "\n",
            "  ",
            " -",
            " Another",
            " nested",
            " bullet",
            "\n\n",
        ];

        // Simulate streaming with a commit tick attempt after each delta.
        for d in deltas.iter() {
            ctrl.push(d);
            while let (Some(cell), idle) = ctrl.on_commit_tick() {
                lines.extend(cell.transcript_lines(u16::MAX));
                if idle {
                    break;
                }
            }
        }
        // Finalize and flush remaining lines now.
        if let Some(cell) = ctrl.finalize().0 {
            lines.extend(cell.transcript_lines(u16::MAX));
        }

        let streamed: Vec<_> = lines_to_plain_strings(&lines)
            .into_iter()
            // skip • and 2-space indentation
            .map(|s| s.chars().skip(2).collect::<String>())
            .collect();

        // Full render of the same source
        let source: String = deltas.iter().copied().collect();
        let mut rendered: Vec<ratatui::text::Line<'static>> = Vec::new();
        crate::markdown::append_markdown(&source, None, &mut rendered);
        let rendered_strs = lines_to_plain_strings(&rendered);

        assert_eq!(streamed, rendered_strs);

        // Also assert exact expected plain strings for clarity.
        let expected = vec![
            "Loose vs. tight list items:".to_string(),
            "".to_string(),
            "1. Tight item".to_string(),
            "2. Another tight item".to_string(),
            "3. Loose item with its own paragraph.".to_string(),
            "".to_string(),
            "   This paragraph belongs to the same list item.".to_string(),
            "4. Second loose item with a nested list after a blank line.".to_string(),
            "    - Nested bullet under a loose item".to_string(),
            "    - Another nested bullet".to_string(),
        ];
        assert_eq!(
            streamed, expected,
            "expected exact rendered lines for loose/tight section"
        );
    }

    fn plain(cell: Option<Box<dyn HistoryCell>>) -> Vec<String> {
        cell.map(|cell| lines_to_plain_strings(&cell.transcript_lines(u16::MAX)))
            .unwrap_or_default()
            .into_iter()
            .map(|line| line.chars().skip(2).collect())
            .collect()
    }

    #[test]
    fn each_tick_shows_the_next_settled_line_and_finalize_shows_the_rest_once() {
        let mut controller = StreamController::new(None);
        controller.push("first synthetic line\n\nsecond synthetic line\n\nthird synthetic ");
        assert_eq!(
            plain(controller.on_commit_tick().0),
            vec!["first synthetic line"]
        );
        controller.push("line\n\nfourth");
        let mut shown = Vec::new();
        loop {
            let (cell, idle) = controller.on_commit_tick();
            shown.extend(plain(cell));
            if idle {
                break;
            }
        }
        assert_eq!(
            shown,
            vec!["", "second synthetic line", "", "third synthetic line"],
            "one settled line per tick; the unfinished line waits for its newline"
        );
        assert_eq!(plain(controller.finalize().0), vec!["", "fourth"]);
    }

    #[test]
    fn a_reply_finished_before_any_tick_shows_whole_at_finalize() {
        let mut controller = StreamController::new(None);
        for chunk in [
            "```rust\n",
            "fn synthetic() {}\n",
            "```\n",
            "closing words\n",
        ] {
            controller.push(chunk);
        }
        let shown = plain(controller.finalize().0);
        let mut rendered = Vec::new();
        crate::markdown::append_markdown(
            "```rust\nfn synthetic() {}\n```\nclosing words\n",
            None,
            &mut rendered,
        );
        let expected: Vec<String> = lines_to_plain_strings(&rendered);
        assert_eq!(
            shown.iter().map(|line| line.trim_end()).collect::<Vec<_>>(),
            expected
                .iter()
                .map(|line| line.trim_end())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_tick_inside_a_code_fence_still_shows_every_line_once() {
        let source = "```rust\nfn synthetic() {}\nlet value = 7;\n```\nclosing words\n";
        let mut controller = StreamController::new(None);
        let mut shown = Vec::new();
        for chunk in [
            "```rust\nfn synthetic() {}\n",
            "let value",
            " = 7;\n```\n",
            "closing words\n",
        ] {
            controller.push(chunk);
            shown.extend(plain(controller.on_commit_tick().0));
        }
        shown.extend(plain(controller.finalize().0));
        let mut rendered = Vec::new();
        crate::markdown::append_markdown(source, None, &mut rendered);
        assert_eq!(
            shown.iter().map(|line| line.trim_end()).collect::<Vec<_>>(),
            lines_to_plain_strings(&rendered)
                .iter()
                .map(|line| line.trim_end())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn finalize_returns_the_complete_raw_markdown_source() {
        let mut controller = StreamController::new(Some(20));
        controller.push("A **formatted** line\n");
        let _ = controller.on_commit_tick();
        controller.push("and a final fragment");

        let (_cell, source) = controller.finalize();

        assert_eq!(
            source.as_deref(),
            Some("A **formatted** line\nand a final fragment")
        );
    }
}
