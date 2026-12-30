//! Draws the per-subagent live rows under one header per harness:
//!
//! ```text
//! Claude Code subagents · 2 working · 1 done
//! ⠋ Explore   Find ACP subagent wiring        1:12  Read harness/src/runtime.rs
//! ⠙ general   Draft the migration plan        0:41  thinking…
//! +2 more
//! ```
//!
//! A subagent whose harness reports only its launch has a still dot and no
//! elapsed time, and counts as `launched` in the header.
//!
//! Row cap: up to 5 live subagents show every row; 6 or more show the 4
//! oldest (longest-running) rows plus `+N more`.
//! Narrow widths drop the ticker first, then shorten the task, then shorten
//! the type. Lines never wrap.

use std::time::Duration;
use std::time::Instant;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;
use unicode_width::UnicodeWidthChar;
use unicode_width::UnicodeWidthStr;

use super::Child;
use super::HarnessSubagentStrip;
use super::detect::ChildState;
use crate::bottom_pane::truncate_line;
use crate::render::renderable::Renderable;

const FRAME_INTERVAL: Duration = Duration::from_millis(32);
const MAX_UNTRUNCATED_ROWS: usize = 5;
const CAPPED_VISIBLE_ROWS: usize = 4;
const MAX_LABEL_COL: usize = 16;
const MIN_LABEL_COL: usize = 4;
const MAX_TASK_COL_WITH_TICKER: usize = 32;
const MIN_TASK_COL: usize = 8;
const MIN_TICKER_ROOM: usize = 8;

pub(super) fn format_elapsed(elapsed: Duration) -> String {
    let total_secs = elapsed.as_secs();
    let minutes = total_secs / 60;
    let seconds = total_secs % 60;
    format!("{minutes}:{seconds:02}")
}

impl HarnessSubagentStrip {
    fn lines(&self, width: u16) -> Vec<Line<'static>> {
        if self.children.is_empty() || width == 0 {
            return Vec::new();
        }
        let width = usize::from(width);
        let now = self.clock.now();
        let (visible, hidden) = if self.children.len() <= MAX_UNTRUNCATED_ROWS {
            (&self.children[..], 0)
        } else {
            (
                &self.children[..CAPPED_VISIBLE_ROWS],
                self.children.len() - CAPPED_VISIBLE_ROWS,
            )
        };

        let natural_label_col = visible
            .iter()
            .filter_map(|child| child.label.as_deref())
            .map(UnicodeWidthStr::width)
            .max()
            .unwrap_or(0)
            .min(MAX_LABEL_COL);
        let natural_task_col = visible
            .iter()
            .filter_map(|child| child.task.as_deref())
            .map(|task| single_line(task).width())
            .max()
            .unwrap_or(0);

        let mut lines = Vec::with_capacity(visible.len() + 2);
        lines.push(truncate_line(&self.header(), width));
        for child in visible {
            lines.push(self.row(child, now, width, natural_label_col, natural_task_col));
        }
        if hidden > 0 {
            lines.push(truncate_line(
                &Line::from(format!("+{hidden} more").dim()),
                width,
            ));
        }
        lines
    }

    fn header(&self) -> Line<'static> {
        let count = |state: ChildState| {
            let children = self.children.iter().filter(|child| child.state == state);
            i32::try_from(children.count()).unwrap_or(i32::MAX)
        };
        let mut spans: Vec<Span<'static>> = vec![format!("{} subagents", self.harness).bold()];
        let counts = [
            (count(ChildState::Working), "working", true, false, false),
            (count(ChildState::Launched), "launched", false, false, false),
            (self.settled_done, "done", false, true, false),
            (self.settled_failed, "failed", false, false, true),
            (self.settled_cancelled, "cancelled", false, false, false),
        ];
        for (count, word, is_working, is_done, is_failed) in counts {
            if count == 0 {
                continue;
            }
            spans.push(" · ".dim());
            let text = format!("{count} {word}");
            spans.push(if is_working {
                text.cyan()
            } else if is_done {
                text.green()
            } else if is_failed {
                text.red()
            } else {
                text.dim()
            });
        }
        spans.into()
    }

    fn row(
        &self,
        child: &Child,
        now: Instant,
        width: usize,
        natural_label_col: usize,
        natural_task_col: usize,
    ) -> Line<'static> {
        let (glyph, elapsed_str) = if child.state == ChildState::Launched {
            ("•".dim(), String::new())
        } else {
            (
                crate::exec_cell::spinner(Some(child.started_at), self.animations_enabled),
                format_elapsed(now.saturating_duration_since(child.started_at)),
            )
        };
        let label_raw = child.label.as_deref().map(single_line);
        let task_raw = child.task.as_deref().map(single_line);
        let ticker_raw = child
            .activity
            .as_deref()
            .map(single_line)
            .filter(|t| !t.is_empty());

        // Fixed widths: "{glyph} " (2) and "  {elapsed}" (2 + elapsed.width()),
        // or nothing without an elapsed time.
        let prefix_w = 2;
        let elapsed_w = elapsed_str.width();
        let has_label_col = natural_label_col > 0;
        let has_task_col = natural_task_col > 0;

        // Budget priority: drop ticker first, then shorten task, then shorten type.
        let mut label_w = natural_label_col;
        let label_sep = if has_label_col && has_task_col { 2 } else { 0 };
        let elapsed_sep = if elapsed_str.is_empty() { 0 } else { 2 };

        // Check if we can show the ticker while keeping full label and a readable task.
        let desired_task_w = if has_task_col {
            natural_task_col.min(MAX_TASK_COL_WITH_TICKER)
        } else {
            0
        };
        let base_with_ticker =
            prefix_w + label_w + label_sep + desired_task_w + elapsed_sep + elapsed_w;
        let (task_w, ticker_w) = if ticker_raw.is_some()
            && base_with_ticker + 2 + MIN_TICKER_ROOM <= width
        {
            // Give the task its full natural width if it still leaves MIN_TICKER_ROOM.
            let expanded_task_w = if has_task_col {
                let max_for_task = width.saturating_sub(
                    prefix_w + label_w + label_sep + elapsed_sep + elapsed_w + 2 + MIN_TICKER_ROOM,
                );
                natural_task_col.min(max_for_task.max(desired_task_w))
            } else {
                0
            };
            let used =
                prefix_w + label_w + label_sep + expanded_task_w + elapsed_sep + elapsed_w + 2;
            (expanded_task_w, width.saturating_sub(used))
        } else {
            // Drop ticker first.
            let avail_after_fixed = width.saturating_sub(prefix_w + elapsed_sep + elapsed_w);
            if has_label_col && has_task_col {
                if label_w + label_sep + MIN_TASK_COL <= avail_after_fixed {
                    // Type fits in full; shorten task to remaining room.
                    let task_room = avail_after_fixed.saturating_sub(label_w + label_sep);
                    (natural_task_col.min(task_room), 0)
                } else {
                    // Shorten type too, keeping room for a short task.
                    let min_label = MIN_LABEL_COL.min(label_w);
                    let target_label = avail_after_fixed
                        .saturating_sub(label_sep + MIN_TASK_COL)
                        .clamp(min_label, label_w);
                    label_w = target_label;
                    let task_room = avail_after_fixed.saturating_sub(label_w + label_sep);
                    (natural_task_col.min(task_room), 0)
                }
            } else if has_task_col {
                (natural_task_col.min(avail_after_fixed), 0)
            } else if has_label_col {
                label_w = label_w.min(avail_after_fixed);
                (0, 0)
            } else {
                (0, 0)
            }
        };

        let mut spans: Vec<Span<'static>> = vec![glyph, " ".into()];
        if has_label_col && label_w > 0 {
            let text = label_raw.as_deref().unwrap_or("");
            let fitted = fit_cell(text, label_w);
            let pad = label_w.saturating_sub(fitted.width());
            spans.push(fitted.cyan());
            if pad > 0 {
                spans.push(" ".repeat(pad).into());
            }
            if has_task_col && task_w > 0 {
                spans.push("  ".into());
            }
        }
        if has_task_col && task_w > 0 {
            let text = task_raw.as_deref().unwrap_or("");
            let fitted = fit_cell(text, task_w);
            let pad = task_w.saturating_sub(fitted.width());
            spans.push(fitted.into());
            if pad > 0 {
                spans.push(" ".repeat(pad).into());
            }
        }
        if !elapsed_str.is_empty() {
            spans.push("  ".into());
            spans.push(elapsed_str.dim());
        }
        if ticker_w > 0
            && let Some(ticker) = ticker_raw
        {
            spans.push("  ".into());
            spans.push(fit_cell(&ticker, ticker_w).dim());
        }
        truncate_line(&Line::from(spans), width)
    }
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fit_cell(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if text.width() <= max_width {
        return text.to_string();
    }
    if max_width == 1 {
        return "…".to_string();
    }
    let budget = max_width - 1;
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > budget {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

impl Renderable for HarnessSubagentStrip {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        let any_working = self
            .children
            .iter()
            .any(|child| child.state == ChildState::Working);
        if any_working && self.animations_enabled {
            self.frame_requester.schedule_frame_in(FRAME_INTERVAL);
        }
        Paragraph::new(self.lines(area.width)).render(area, buf);
    }

    fn desired_height(&self, width: u16) -> u16 {
        u16::try_from(self.lines(width).len()).unwrap_or(u16::MAX)
    }
}
