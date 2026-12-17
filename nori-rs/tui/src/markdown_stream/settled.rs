//! How much of a streamed message is settled: no later text can change how it
//! renders.
//!
//! While a paragraph is the last block, its next line may continue it
//! (closing an emphasis, a code span or a link opened on an earlier line, or
//! turning a trailing backslash into a hard break) or underline it into a
//! setext heading. So its last lines wait, and so does everything from the
//! first line holding a character that could open an inline construct or
//! ending in a backslash. The same holds for the text of the last tight list
//! item and the last paragraph in a quote. Once a blank line or a new block
//! follows, the paragraph is closed and everything before it is final.
//!
//! The last [`SETEXT_LINES`] lines of an open paragraph wait, so an underline
//! can still make them a heading. A paragraph longer than that keeps
//! streaming: its earlier plain lines settle, and an underline after it would
//! leave them plain until the message is reflowed.
//!
//! A link reference definition can change text anywhere before it. Lines
//! already committed are not rewritten, so a `[label]` used before its
//! definition arrives stays literal until the message is reflowed.

use pulldown_cmark::Event;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;

use crate::markdown_render::scan_segments;

/// Length of the prefix of `source` (which ends at a line end) that later
/// text cannot change: everything before the lines of a still-open trailing
/// paragraph, tight list item or quoted paragraph that could still change.
pub(super) fn settled_prefix_len(source: &str) -> usize {
    // Rendering splits tables from the prose around them, so only the last
    // prose segment can hold the open paragraph.
    let segment_start = match scan_segments(source).segments.last() {
        Some(segment) if segment.is_table => return source.len(),
        Some(segment) => segment.range.start,
        None => return source.len(),
    };
    segment_start + open_paragraph_cut(&source[segment_start..])
}

fn open_paragraph_cut(source: &str) -> usize {
    let mut open_start: Option<usize> = None;
    // Whether the latest event is inline content, so an item ending right
    // after it ends in its own text (a tight item) rather than in a block.
    let mut after_inline = false;
    // The options the renderer parses prose with.
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        let reaches_end = range.end >= source.len();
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
        return source.len();
    };
    // Earlier lines of the open paragraph are settled when nothing before
    // them could be closed later: no inline opener and no trailing backslash.
    // The last SETEXT_LINES lines always wait, since an underline could turn
    // them, with the rest of the paragraph, into a heading.
    let paragraph_start = source[..content_start]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    let paragraph_lines = source[paragraph_start..].split_inclusive('\n').count();
    let settled_lines = paragraph_lines.saturating_sub(SETEXT_LINES);
    let mut cut = paragraph_start;
    let mut text_start = content_start;
    for line in source[paragraph_start..]
        .split_inclusive('\n')
        .take(settled_lines)
    {
        let line_start = cut;
        let line_end = line_start + line.len();
        let text = source[text_start.max(line_start)..line_end].trim_end_matches('\n');
        if text.contains(INLINE_OPENERS) || text.ends_with('\\') {
            break;
        }
        cut = line_end;
        text_start = line_end;
    }
    cut
}

/// Lines at the end of an open paragraph that wait for a possible setext
/// underline. A heading written over more lines than this streams as plain
/// lines; it is shown as a heading once the reply is reflowed.
pub(super) const SETEXT_LINES: usize = 8;

/// Characters that can open an inline construct a later line could close.
/// A trailing backslash (a hard break) is checked on its own.
const INLINE_OPENERS: &[char] = &['*', '_', '`', '[', ']', '<', '~'];

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn settled(source: &str) -> &str {
        &source[..settled_prefix_len(source)]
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
    fn the_last_quoted_paragraph_waits() {
        assert_eq!(settled("> one\n>\n> two *x\n"), "> one\n>\n");
    }
}
