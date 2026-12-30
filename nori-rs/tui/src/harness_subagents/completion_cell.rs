//! Transcript history cell emitted when a harness-managed subagent reaches a
//! final state (done, failed, or cancelled), or ends without a reported
//! outcome. An unreported outcome shows no `✓` and no elapsed time, since
//! neither is known.
//!
//! Visually distinct from CLI-managed `/delegate` cards (`DelegationCell`):
//! uses `✓`/`✕`, elapsed `m:ss`, and no `↳` or session-switch hints because
//! harness subagents are not CLI sessions.

use std::time::Duration;

use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::text::Span;

use super::CompletedSubagent;
use super::detect::ChildState;
use super::render::format_elapsed;
use crate::history_cell::HistoryCell;

/// Maximum reply lines shown inline before the rest stays in the full transcript.
const RESULT_PREVIEW_LINES: i32 = 6;

#[derive(Debug)]
pub(crate) struct SubagentCompletionCell {
    completed: CompletedSubagent,
}

impl SubagentCompletionCell {
    pub(crate) fn new(completed: CompletedSubagent) -> Self {
        Self { completed }
    }

    fn header(&self) -> Line<'static> {
        let mut spans: Vec<Span<'static>> = match self.completed.state {
            ChildState::Done => vec!["✓ ".green()],
            ChildState::Failed => vec!["✕ ".red()],
            ChildState::Cancelled => vec!["✕ ".dim()],
            ChildState::Working | ChildState::Launched | ChildState::Unreported => {
                vec!["• ".dim()]
            }
        };
        if let Some(label) = &self.completed.label {
            spans.push(label.clone().cyan());
            if self.completed.task.is_some() {
                spans.push("  ".into());
            }
        }
        if let Some(task) = &self.completed.task {
            let single = task.split_whitespace().collect::<Vec<_>>().join(" ");
            spans.push(single.into());
        } else if self.completed.label.is_none() {
            spans.push("subagent".into());
        }
        if self.completed.state == ChildState::Unreported {
            spans.push(" · no report when the turn ended".dim());
            return Line::from(spans);
        }
        spans.push(" · ".dim());
        spans.push(format_elapsed(self.completed.elapsed).dim());
        match self.completed.state {
            ChildState::Cancelled => spans.push(" · cancelled".dim()),
            ChildState::Failed if self.completed.reply.is_none() => {
                spans.push(" · failed".red());
            }
            ChildState::Done
            | ChildState::Failed
            | ChildState::Working
            | ChildState::Launched
            | ChildState::Unreported => {}
        }
        Line::from(spans)
    }

    fn reply_lines(&self, width: u16, limit: Option<i32>) -> Vec<Line<'static>> {
        let Some(reply) = self
            .completed
            .reply
            .as_deref()
            .map(str::trim_end)
            .filter(|text| !text.is_empty())
        else {
            return Vec::new();
        };
        let lines: Vec<&str> = reply.lines().collect();
        let shown = limit
            .and_then(|limit| usize::try_from(limit).ok())
            .map_or(lines.len(), |limit| limit.min(lines.len()));
        let rail = || Line::from("  ▏ ".dim());
        let mut out: Vec<Line<'static>> = lines[..shown]
            .iter()
            .flat_map(|line| {
                let content = match self.completed.state {
                    ChildState::Failed => Line::from((*line).to_owned().red()),
                    ChildState::Done
                    | ChildState::Cancelled
                    | ChildState::Working
                    | ChildState::Launched
                    | ChildState::Unreported => Line::from((*line).to_owned()),
                };
                crate::wrapping::word_wrap_lines(
                    [content],
                    crate::wrapping::RtOptions::new(usize::from(width.max(1)))
                        .initial_indent(rail())
                        .subsequent_indent(rail()),
                )
            })
            .collect();
        if shown < lines.len() {
            let more = lines.len() - shown;
            out.push(Line::from(format!("  ▏ … {more} more lines").dim()));
        }
        out
    }
}

impl HistoryCell for SubagentCompletionCell {
    fn display_lines(&self, width: u16) -> Vec<Line<'static>> {
        let mut lines = vec![self.header()];
        lines.extend(self.reply_lines(width, Some(RESULT_PREVIEW_LINES)));
        wrap_each(&lines, width)
    }

    fn transcript_lines(&self, width: u16) -> Vec<Line<'static>> {
        let mut lines = vec![self.header()];
        lines.extend(self.reply_lines(width, None));
        wrap_each(&lines, width)
    }
}

fn wrap_each(lines: &[Line<'static>], width: u16) -> Vec<Line<'static>> {
    lines
        .iter()
        .flat_map(|line| {
            crate::wrapping::word_wrap_lines(
                [line],
                crate::wrapping::RtOptions::new(usize::from(width.max(1)))
                    .subsequent_indent("  ".into()),
            )
        })
        .collect()
}

pub(super) fn elapsed_since(now: std::time::Instant, started_at: std::time::Instant) -> Duration {
    now.saturating_duration_since(started_at)
}
