//! Draws the strip: a header naming the harness with per-state counts, then
//! the task and latest activity of the most recently active subagent.
//!
//! ```text
//! • Claude Code subagents · 1 working · 1 done
//!   general-purpose  Summarize test layout — ls tests
//! ```
//!
//! It avoids the delegated-session marks (`↳`, session status glyphs,
//! breadcrumbs, switch-key hints) so it never reads as a session the user
//! can switch to.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;

use super::Child;
use super::ChildState;
use super::HarnessSubagentStrip;
use crate::bottom_pane::truncate_line;
use crate::render::renderable::Renderable;

const FRAME_INTERVAL: Duration = Duration::from_millis(32);

impl HarnessSubagentStrip {
    fn lines(&self, width: u16) -> Vec<Line<'static>> {
        if self.children.is_empty() {
            return Vec::new();
        }
        let width = usize::from(width);
        let mut lines = vec![truncate_line(&self.header(), width)];
        if let Some(preview) = self.preview() {
            lines.push(truncate_line(&preview, width));
        }
        lines
    }

    fn count(&self, state: ChildState) -> usize {
        self.children
            .iter()
            .filter(|child| child.state == state)
            .count()
    }

    fn header(&self) -> Line<'static> {
        let working = self.count(ChildState::Working);
        let failed = self.count(ChildState::Failed);
        let glyph = if working > 0 {
            crate::exec_cell::spinner(self.started, self.animations_enabled)
        } else if failed > 0 {
            "✕".red()
        } else if self.count(ChildState::Done) == self.children.len() {
            "✓".green()
        } else {
            "✕".dim()
        };
        let mut spans = vec![
            glyph,
            " ".into(),
            format!("{} subagents", self.harness).bold(),
        ];
        let counts = [
            (working, "working", ChildState::Working),
            (self.count(ChildState::Done), "done", ChildState::Done),
            (failed, "failed", ChildState::Failed),
            (
                self.count(ChildState::Cancelled),
                "cancelled",
                ChildState::Cancelled,
            ),
        ];
        for (count, word, state) in counts {
            if count == 0 {
                continue;
            }
            spans.push(" · ".dim());
            let text = format!("{count} {word}");
            spans.push(match state {
                ChildState::Working => text.cyan(),
                ChildState::Done => text.green(),
                ChildState::Failed => text.red(),
                ChildState::Cancelled => text.dim(),
            });
        }
        spans.into()
    }

    /// The working subagent that acted last, or else the last one to change.
    fn preview(&self) -> Option<Line<'static>> {
        let latest = |child: &&Child| child.touched;
        let child = self
            .children
            .iter()
            .filter(|child| child.state == ChildState::Working)
            .max_by_key(latest)
            .or_else(|| self.children.iter().max_by_key(latest))?;
        if child.label.is_none() && child.task.is_none() && child.activity.is_none() {
            return None;
        }
        let mut spans: Vec<Span<'static>> = vec!["  ".into()];
        if let Some(label) = &child.label {
            spans.push(label.clone().cyan());
            spans.push("  ".into());
        }
        if let Some(task) = &child.task {
            spans.push(single_line(task).into());
        }
        if let Some(activity) = &child.activity {
            if child.task.is_some() {
                spans.push(" — ".dim());
            }
            spans.push(single_line(activity).dim());
        }
        Some(spans.into())
    }
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Renderable for HarnessSubagentStrip {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        if self.count(ChildState::Working) > 0 && self.animations_enabled {
            self.frame_requester.schedule_frame_in(FRAME_INTERVAL);
        }
        Paragraph::new(self.lines(area.width)).render(area, buf);
    }

    fn desired_height(&self, width: u16) -> u16 {
        u16::try_from(self.lines(width).len()).unwrap_or(u16::MAX)
    }
}
