//! Agent thought text as its own history block.
//!
//! An ACP agent server streams its thoughts as `agent_thought_chunk` updates.
//! Consecutive chunks form one thought block, joined exactly as supplied; any
//! other agent output ends it. Live updates, replayed history, the transcript
//! overlay, and `nori attach` all render the block with [`ThoughtCell`], so
//! they show the same text once.

use super::HistoryCell;
use crate::markdown::append_markdown;
use crate::render::renderable::Renderable;
use crate::wrapping::RtOptions;
use crate::wrapping::word_wrap_lines;
use ratatui::prelude::*;
use ratatui::style::Stylize;
use std::cell::Ref;
use std::cell::RefCell;
use unicode_width::UnicodeWidthStr;

/// The gutter that sets thought text apart from the answer.
const THOUGHT_GUTTER: &str = "│ ";

/// One complete thought block, rendered as dim italic Markdown behind a
/// vertical-bar gutter so it reads as an aside rather than as the answer.
#[derive(Debug, Default)]
pub(crate) struct ThoughtCell {
    text: String,
}

impl ThoughtCell {
    /// Returns `None` for a block with no visible text.
    pub(crate) fn new(text: String) -> Option<Self> {
        (!text.trim().is_empty()).then_some(Self { text })
    }
}

impl HistoryCell for ThoughtCell {
    fn display_lines(&self, width: u16) -> Vec<Line<'static>> {
        let mut markdown = Vec::new();
        append_markdown(
            self.text.trim(),
            Some(usize::from(width).saturating_sub(THOUGHT_GUTTER.width())),
            &mut markdown,
        );
        let thought_style = Style::default().dim().italic();
        let styled = markdown
            .into_iter()
            .map(|mut line| {
                line.spans = line
                    .spans
                    .into_iter()
                    .map(|span| span.patch_style(thought_style))
                    .collect();
                line
            })
            .collect::<Vec<_>>();
        let mut lines = word_wrap_lines(
            &styled,
            RtOptions::new(usize::from(width))
                .initial_indent(THOUGHT_GUTTER.dim().into())
                .subsequent_indent(THOUGHT_GUTTER.dim().into()),
        );
        for line in &mut lines {
            if line
                .spans
                .iter()
                .skip(1)
                .all(|span| span.content.is_empty())
            {
                *line = Line::from(THOUGHT_GUTTER.trim_end().dim());
            }
        }
        lines
    }
}

/// A live block stays outside scrollback until the next output boundary.
/// Layout, cursor placement and repaint can all request the same Markdown.
#[derive(Default)]
pub(crate) struct PendingThought {
    cell: ThoughtCell,
    layout: RefCell<Option<(u16, Vec<Line<'static>>)>>,
}

impl PendingThought {
    pub(crate) fn push(&mut self, delta: &str) {
        self.cell.text.push_str(delta);
        self.layout.get_mut().take();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.cell.text.is_empty()
    }

    pub(crate) fn finish(&mut self) -> Option<ThoughtCell> {
        self.layout.get_mut().take();
        ThoughtCell::new(std::mem::take(&mut self.cell.text))
    }

    fn lines(&self, width: u16) -> Ref<'_, [Line<'static>]> {
        if self
            .layout
            .borrow()
            .as_ref()
            .is_none_or(|(w, _)| *w != width)
        {
            self.layout
                .replace(Some((width, self.cell.display_lines(width))));
        }
        Ref::map(self.layout.borrow(), |layout| {
            layout
                .as_ref()
                .map_or(&[][..], |(_, lines)| lines.as_slice())
        })
    }
}

impl Renderable for PendingThought {
    fn desired_height(&self, width: u16) -> u16 {
        self.lines(width).len().try_into().unwrap_or(u16::MAX)
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        let lines = self.lines(area.width);
        let start = lines.len().saturating_sub(usize::from(area.height));
        for (line, row) in lines[start..].iter().zip(area.rows()) {
            Widget::render(line, row, buf);
        }
    }
}
