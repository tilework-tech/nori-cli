//! How much of a streamed message is settled: no later text can change how it
//! renders.
//!
//! While a paragraph is the last block, its next line may continue it
//! (closing an emphasis, a code span or a link opened on an earlier line) or
//! underline it into a setext heading. So its last [`HELD_LINES`] lines wait.
//! The same holds for the text of the last tight list item and the last
//! paragraph in a quote. Once a blank line or a new block follows, the
//! paragraph is closed and everything before it is final.
//!
//! Earlier lines of a longer paragraph settle as they arrive, whatever they
//! hold, so streaming stays incremental and its cost linear. Two rules keep
//! them as the final render shows them:
//! - A construct whose closer has already arrived settles whole: the cut
//!   moves back to the line it opens on.
//! - A line ending in a backslash settles once the next line continues the
//!   paragraph, which makes the backslash a hard break. It is rendered without
//!   the backslash ([`render_source`]), as the final render draws it.
//!
//! An emphasis, code span or link that closes more than [`HELD_LINES`] lines
//! after it opens, or an underline after more lines than that, leaves those
//! lines as streamed until the message is reflowed.
//!
//! A link reference definition can change text anywhere before it. Lines
//! already committed are not rewritten, so a `[label]` used before its
//! definition arrives stays literal until the message is reflowed. When the
//! resolved link wraps onto more rows than the literal text did (at a narrow
//! width), the lines after it shift, and a line already committed can be
//! committed again.

use std::borrow::Cow;

use pulldown_cmark::Event;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;

use crate::markdown_render::scan_segments;

/// The prefix of a streamed source that later text cannot change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Settled {
    /// Length of the prefix of the source (which ends at a line end).
    pub(super) len: usize,
    /// The prefix ends inside a paragraph, after a line whose trailing
    /// backslash the next line has made a hard break. Rendered on its own,
    /// that backslash would show; see [`render_source`].
    pub(super) ends_in_hard_break: bool,
}

/// The prefix of `source` (which ends at a line end) that later text cannot
/// change: everything before the lines of a still-open trailing paragraph,
/// tight list item or quoted paragraph that could still change.
pub(super) fn settled_prefix(source: &str) -> Settled {
    let whole = Settled {
        len: source.len(),
        ends_in_hard_break: false,
    };
    // Rendering splits tables from the prose around them, so only the last
    // prose segment can hold the open paragraph.
    let segment_start = match scan_segments(source).segments.last() {
        Some(segment) if segment.is_table => return whole,
        Some(segment) => segment.range.start,
        None => return whole,
    };
    let settled = open_paragraph_cut(&source[segment_start..]);
    Settled {
        len: segment_start + settled.len,
        ..settled
    }
}

/// Whether `prefix`, which ends at a line end, ends in a line whose last
/// backslash is not escaped.
pub(super) fn ends_in_backslash_line(prefix: &str) -> bool {
    let Some(text) = prefix.strip_suffix('\n') else {
        return false;
    };
    let line = &text[text.rfind('\n').map_or(0, |newline| newline + 1)..];
    (line.len() - line.trim_end_matches('\\').len()) % 2 == 1
}

/// The source to render `prefix` from when the line after it continues its
/// paragraph: a trailing hard-break backslash is dropped, since the renderer
/// draws a hard break and a soft break alike, as a new line.
pub(super) fn render_source(prefix: &str, continues_paragraph: bool) -> Cow<'_, str> {
    if continues_paragraph && ends_in_backslash_line(prefix) {
        let text = &prefix[..prefix.len() - 1];
        Cow::Owned(format!("{}\n", &text[..text.len() - 1]))
    } else {
        Cow::Borrowed(prefix)
    }
}

fn open_paragraph_cut(source: &str) -> Settled {
    let mut open_start: Option<usize> = None;
    // Inline constructs (emphasis, code spans, links) whose closer has
    // arrived: the cut must not fall inside one.
    let mut spans: Vec<std::ops::Range<usize>> = Vec::new();
    // Whether the latest event is inline content, so an item ending right
    // after it ends in its own text (a tight item) rather than in a block.
    let mut after_inline = false;
    // The options the renderer parses prose with.
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        let reaches_end = range.end >= source.len();
        if matches!(
            event,
            Event::Code(_)
                | Event::InlineHtml(_)
                | Event::Start(
                    Tag::Emphasis
                        | Tag::Strong
                        | Tag::Strikethrough
                        | Tag::Link { .. }
                        | Tag::Image { .. }
                )
        ) {
            spans.push(range.clone());
        }
        match event {
            Event::Start(Tag::Paragraph | Tag::Item) => after_inline = false,
            Event::End(TagEnd::Paragraph) => {
                if reaches_end {
                    open_start = open_start.max(Some(range.start));
                }
                after_inline = false;
            }
            Event::End(TagEnd::Item) => {
                if reaches_end && after_inline {
                    // The item's text starts after its marker (`-`, `*`, `1.`).
                    let line = &source[range.start..];
                    let marker = line.trim_start().find(char::is_whitespace).unwrap_or(0);
                    let indent = line.len() - line.trim_start().len();
                    let text = &line[indent + marker..];
                    let content = range.start
                        + indent
                        + marker
                        + (text.len() - text.trim_start_matches([' ', '\t']).len());
                    open_start = open_start.max(Some(content));
                }
                after_inline = false;
            }
            Event::Text(_)
            | Event::Code(_)
            | Event::InlineHtml(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::FootnoteReference(_)
            | Event::TaskListMarker(_)
            | Event::End(
                TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            ) => after_inline = true,
            Event::Start(_) | Event::End(_) | Event::Html(_) | Event::Rule => {
                after_inline = false;
            }
        }
    }
    let Some(content_start) = open_start else {
        return Settled {
            len: source.len(),
            ends_in_hard_break: false,
        };
    };
    // The last HELD_LINES lines of the open paragraph wait: a later line could
    // close an emphasis, code span or link they open, or underline them into
    // a setext heading. Earlier lines settle, together with the rest of any
    // construct already closed in the waiting lines.
    let paragraph_start = source[..content_start]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    let lines: Vec<&str> = source[paragraph_start..].split_inclusive('\n').collect();
    let mut cut = paragraph_start
        + lines[..lines.len().saturating_sub(HELD_LINES)]
            .iter()
            .map(|line| line.len())
            .sum::<usize>();
    while let Some(span) = spans.iter().find(|span| span.start < cut && cut < span.end) {
        cut = source[..span.start]
            .rfind('\n')
            .map_or(0, |newline| newline + 1)
            .max(paragraph_start);
    }
    Settled {
        len: cut,
        ends_in_hard_break: cut > paragraph_start && ends_in_backslash_line(&source[..cut]),
    }
}

/// Lines at the end of an open paragraph that wait for the text that could
/// still change them. An emphasis, code span or link spanning more lines than
/// this, or a setext heading written over more, streams as plain text; it is
/// shown resolved once the reply is reflowed.
pub(super) const HELD_LINES: usize = 8;

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn settled(source: &str) -> &str {
        &source[..settled_prefix(source).len]
    }

    #[test]
    fn a_trailing_paragraph_waits_until_a_blank_line_or_a_new_block() {
        assert_eq!(settled("Done.\n\nStill *going\n"), "Done.\n\n");
        assert_eq!(settled("Done.\n\nClosed.\n\n"), "Done.\n\nClosed.\n\n");
        assert_eq!(settled("Lead in\n- item\n"), "Lead in\n");
    }

    #[test]
    fn only_the_last_tight_list_item_waits() {
        assert_eq!(settled("- one\n- two\n"), "- one\n");
        assert_eq!(settled("- a\n  - b\n"), "- a\n");
        assert_eq!(
            settled("* one\n  two\n"),
            "",
            "the item's lines could be underlined"
        );
    }

    #[test]
    fn closed_blocks_and_code_do_not_wait() {
        assert_eq!(settled("# Heading\n"), "# Heading\n");
        assert_eq!(settled("```\nlet x = 1;\n"), "```\nlet x = 1;\n");
        assert_eq!(settled("Title\n---\n"), "Title\n---\n");
    }

    #[test]
    fn plain_lines_of_a_long_paragraph_settle_before_its_last_line() {
        let plain: String = (1..=12).map(|n| format!("line {n}\n")).collect();
        let settled_part: String = (1..=4).map(|n| format!("line {n}\n")).collect();
        assert_eq!(settled(&plain), settled_part);
        assert_eq!(settled("one\ntwo\nthree\n"), "");
        assert_eq!(settled("one\\\ntwo\n"), "");
    }

    #[test]
    fn the_cut_never_splits_a_construct_whose_closer_has_arrived() {
        let source: String = std::iter::once("opens *a brief\n".to_string())
            .chain(std::iter::once("highlight* here\n".to_string()))
            .chain((1..=7).map(|n| format!("row {n}\n")))
            .collect();
        assert_eq!(
            settled(&source),
            "",
            "the opener's line waits with its closer"
        );
    }

    #[test]
    fn a_hard_break_line_settles_once_the_next_line_continues_it() {
        let source: String = (1..=10).map(|n| format!("row {n}\\\n")).collect();
        let settled = settled_prefix(&source);
        assert_eq!(&source[..settled.len], "row 1\\\nrow 2\\\n");
        assert!(settled.ends_in_hard_break);
        assert_eq!(
            render_source(&source[..settled.len], true),
            "row 1\\\nrow 2\n"
        );
        assert_eq!(
            render_source("an escaped backslash \\\\\n", true),
            "an escaped backslash \\\\\n",
            "an escaped backslash is text, not a break"
        );
        assert_eq!(render_source("row\\\n", false), "row\\\n");
    }

    #[test]
    fn the_last_quoted_paragraph_waits() {
        assert_eq!(settled("> one\n>\n> two *x\n"), "> one\n>\n");
    }
}
