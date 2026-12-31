use std::path::PathBuf;

use ratatui::text::Line;

use crate::markdown;
use crate::markdown_render::committable_prefix_len;

mod settled;
mod split;

/// A point in the buffer up to which the render is final.
#[derive(Clone, Copy, Default)]
struct Checkpoint {
    /// Byte offset into the buffer; rendering resumes here.
    offset: usize,
    /// Number of lines `buffer[..offset]` renders to.
    line_count: usize,
    /// Whether the render places a blank line between `buffer[..offset]` and what follows.
    blank_after: bool,
    /// The checkpoint falls inside a paragraph that a setext underline could still rewrite.
    inside_paragraph: bool,
}

/// Where the lines waiting to settle render from: the source after a checkpoint, and how many of
/// its lines were already committed.
struct HeldSource {
    source: String,
    checkpoint: Checkpoint,
    committed_line_count: usize,
}

/// Newline-gated accumulator that renders markdown and commits only fully
/// completed logical lines.
///
/// Rendering resumes from the latest [`Checkpoint`] instead of the start of the buffer, so a
/// streamed message costs time linear in its length. See [`split`] for when a checkpoint is safe.
pub(crate) struct MarkdownStreamCollector {
    buffer: String,
    committed_line_count: usize,
    width: Option<usize>,
    cwd: Option<PathBuf>,
    checkpoint: Checkpoint,
    /// The latest checkpoint between blocks, which no later text can invalidate.
    block_checkpoint: Checkpoint,
    /// Cleared once the buffer may hold a link reference definition, which can change how text
    /// anywhere in the message renders. Rendering then always starts from the beginning.
    incremental: bool,
    /// Complete lines that arrived but are not settled yet (see [`settled`]): the source to render
    /// them from, kept until something asks for them so commits stay cheap.
    held: Option<HeldSource>,
    /// The render of `held`, made on first request after a commit.
    held_lines: std::cell::OnceCell<Vec<Line<'static>>>,
}

impl MarkdownStreamCollector {
    pub fn new(width: Option<usize>) -> Self {
        Self {
            buffer: String::new(),
            committed_line_count: 0,
            width,
            cwd: None,
            checkpoint: Checkpoint::default(),
            block_checkpoint: Checkpoint::default(),
            incremental: true,
            held: None,
            held_lines: std::cell::OnceCell::new(),
        }
    }

    #[allow(dead_code)]
    pub fn new_with_cwd(width: Option<usize>, cwd: PathBuf) -> Self {
        Self {
            cwd: Some(cwd),
            ..Self::new(width)
        }
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
        self.committed_line_count = 0;
        self.checkpoint = Checkpoint::default();
        self.block_checkpoint = Checkpoint::default();
        self.incremental = true;
        self.held = None;
        self.held_lines = std::cell::OnceCell::new();
    }

    /// Complete lines that are not committed yet because later text could
    /// still change them. They can be shown, but not written to history.
    pub(crate) fn held_lines(&self) -> &[Line<'static>] {
        self.held_lines.get_or_init(|| {
            let Some(held) = &self.held else {
                return Vec::new();
            };
            let mut rendered: Vec<Line<'static>> = Vec::new();
            if held.checkpoint.blank_after {
                rendered.push(Line::default());
            }
            markdown::append_markdown_with_cwd(
                &held.source,
                self.width,
                self.cwd.as_deref(),
                &mut rendered,
            );
            without_outer_blanks(
                rendered
                    .into_iter()
                    .skip(held.committed_line_count - held.checkpoint.line_count),
            )
        })
    }

    /// Everything that arrived and is not committed yet, as if the message
    /// ended here: the [`Self::held_lines`], an open table and the unfinished
    /// last line. To show, not to write to history.
    pub(crate) fn uncommitted_lines(&mut self) -> Vec<Line<'static>> {
        let mut source = nori_protocol::visible_reply(&self.buffer, true).to_string();
        if source.len() <= self.checkpoint.offset {
            return Vec::new();
        }
        self.revalidate_checkpoint(&source);
        source.push('\n');
        let (first_index, rendered) =
            self.render_after_checkpoint(&source[self.checkpoint.offset..]);
        without_outer_blanks(
            rendered
                .into_iter()
                .skip(self.committed_line_count - first_index),
        )
    }

    pub fn push_delta(&mut self, delta: &str) {
        tracing::trace!("push_delta: {delta:?}");
        self.buffer.push_str(delta);
    }

    /// Render the buffer and return only the newly completed logical lines
    /// since the last commit. When the buffer does not end with a newline, the
    /// final rendered line is considered incomplete and is not emitted.
    ///
    /// Committing by line prefix assumes rendering is append-only, which markdown tables violate:
    /// every body row feeds the column widths, so a new row rewrites the header, the header rule,
    /// and each separator already emitted. An unfinished trailing table is therefore withheld until
    /// it closes (see [`committable_prefix_len`]) rather than committed row by row.
    pub fn commit_complete_lines(&mut self) -> Vec<Line<'static>> {
        let Some(last_newline_idx) = nori_protocol::visible_reply(&self.buffer, true).rfind('\n')
        else {
            return Vec::new();
        };
        if last_newline_idx < self.checkpoint.offset {
            return Vec::new();
        }
        let source = std::mem::take(&mut self.buffer);
        self.revalidate_checkpoint(&source);
        let tail = &source[self.checkpoint.offset..=last_newline_idx];
        let full_tail = &tail[..committable_prefix_len(tail)];
        let settled = settled::settled_prefix(full_tail);
        let tail = &full_tail[..settled.len];
        let render_tail = settled::render_source(tail, settled.ends_in_hard_break);
        let (first_index, rendered) = self.render_after_checkpoint(&render_tail);
        let mut complete_line_count = first_index + rendered.len();
        if rendered
            .last()
            .is_some_and(crate::render::line_utils::is_blank_line_spaces_only)
        {
            complete_line_count -= 1;
        }

        let out = if self.committed_line_count >= complete_line_count {
            Vec::new()
        } else {
            let out = rendered
                [self.committed_line_count - first_index..complete_line_count - first_index]
                .to_vec();
            self.committed_line_count = complete_line_count;
            out
        };

        self.held = (tail.len() < full_tail.len()).then(|| HeldSource {
            source: full_tail.to_string(),
            checkpoint: self.checkpoint,
            committed_line_count: self.committed_line_count,
        });
        self.held_lines = std::cell::OnceCell::new();

        let joint_len = usize::from(self.checkpoint.blank_after && !rendered.is_empty());
        if self.incremental
            && let Some(split) = split::latest_split(
                &render_tail,
                &rendered[joint_len..],
                self.width,
                self.cwd.as_deref(),
            )
        {
            let checkpoint = Checkpoint {
                offset: self.checkpoint.offset + split.offset,
                line_count: first_index + joint_len + split.line_count,
                blank_after: split.blank_between,
                inside_paragraph: split.inside_paragraph,
            };
            self.checkpoint = checkpoint;
            if !checkpoint.inside_paragraph {
                self.block_checkpoint = checkpoint;
            }
        }
        self.buffer = source;
        out
    }

    /// Move the checkpoint back when text after it may have changed how earlier text renders.
    fn revalidate_checkpoint(&mut self, source: &str) {
        let after = &source[self.checkpoint.offset..];
        if self.incremental && after.contains("]:") {
            self.incremental = false;
            self.checkpoint = Checkpoint::default();
            self.block_checkpoint = Checkpoint::default();
        }
        if self.checkpoint.inside_paragraph && split::contains_setext_underline(after) {
            self.checkpoint = self.block_checkpoint;
        }
    }

    /// Render `tail`, the source after the checkpoint. Returns the index in the full render of the
    /// first returned line, and the lines from there on: the blank line joining the checkpoint to
    /// `tail`, when there is one, followed by the render of `tail`.
    fn render_after_checkpoint(&self, tail: &str) -> (usize, Vec<Line<'static>>) {
        let mut rendered: Vec<Line<'static>> = Vec::new();
        if self.checkpoint.blank_after {
            rendered.push(Line::default());
        }
        let joint = rendered.len();
        markdown::append_markdown_with_cwd(tail, self.width, self.cwd.as_deref(), &mut rendered);
        if rendered.len() == joint {
            rendered.clear();
        }
        (self.checkpoint.line_count, rendered)
    }

    /// Finalize the stream: emit all remaining lines beyond the last commit.
    /// If the buffer does not end with a newline, a temporary one is appended
    /// for rendering. Optionally unwraps ```markdown language fences in
    /// non-test builds.
    pub fn finalize_and_drain(&mut self) -> (Vec<Line<'static>>, String) {
        let mut raw_buffer = std::mem::take(&mut self.buffer);
        raw_buffer.truncate(nori_protocol::visible_reply(&raw_buffer, false).len());
        if raw_buffer.is_empty() {
            self.clear();
            return (Vec::new(), raw_buffer);
        }
        self.revalidate_checkpoint(&raw_buffer);
        let mut source = raw_buffer[self.checkpoint.offset..].to_string();
        if !raw_buffer.ends_with('\n') {
            source.push('\n');
        }
        tracing::debug!(
            raw_len = raw_buffer.len(),
            source_len = self.checkpoint.offset + source.len(),
            "markdown finalize (raw length: {}, rendered length: {})",
            raw_buffer.len(),
            self.checkpoint.offset + source.len()
        );
        tracing::trace!("markdown finalize (raw source):\n---\n{raw_buffer}\n---");

        let (first_index, rendered) = self.render_after_checkpoint(&source);
        let out = if self.committed_line_count >= first_index + rendered.len() {
            Vec::new()
        } else {
            rendered[self.committed_line_count - first_index..].to_vec()
        };

        // Reset collector state for next stream.
        self.clear();
        (out, raw_buffer)
    }
}

fn without_outer_blanks(lines: impl Iterator<Item = Line<'static>>) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = lines
        .skip_while(crate::render::line_utils::is_blank_line_spaces_only)
        .collect();
    while lines
        .last()
        .is_some_and(crate::render::line_utils::is_blank_line_spaces_only)
    {
        lines.pop();
    }
    lines
}

#[cfg(test)]
mod incremental_tests;
#[cfg(test)]
mod settled_tests;

#[cfg(test)]
pub(crate) fn simulate_stream_markdown_for_tests(
    deltas: &[&str],
    finalize: bool,
) -> Vec<Line<'static>> {
    let mut collector = MarkdownStreamCollector::new(None);
    let mut out = Vec::new();
    for d in deltas {
        collector.push_delta(d);
        if d.contains('\n') {
            out.extend(collector.commit_complete_lines());
        }
    }
    if finalize {
        out.extend(collector.finalize_and_drain().0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    #[test]
    fn quiet_reply_stream_hides_a_split_marker_from_commits_and_the_final_source() {
        let mut c = MarkdownStreamCollector::new(None);
        for delta in ["A normal answer.\n", "<no-res", "ponse emoji=\"wave\"/>\n"] {
            c.push_delta(delta);
            for line in c.commit_complete_lines() {
                assert!(!line.to_string().contains("no-res"));
            }
        }
        let (_, source) = c.finalize_and_drain();
        insta::assert_snapshot!(source.trim_end(), @"A normal answer.");
    }

    #[tokio::test]
    async fn no_commit_until_newline() {
        let mut c = super::MarkdownStreamCollector::new(None);
        c.push_delta("Hello, world");
        let out = c.commit_complete_lines();
        assert!(out.is_empty(), "should not commit without newline");
        c.push_delta("!\n");
        assert!(
            c.commit_complete_lines().is_empty(),
            "a trailing paragraph waits: an underline could still follow it"
        );
        c.push_delta("\n");
        let out2 = c.commit_complete_lines();
        assert_eq!(
            out2.len(),
            1,
            "one completed line once the paragraph closes"
        );
    }

    #[tokio::test]
    async fn finalize_commits_partial_line() {
        let mut c = super::MarkdownStreamCollector::new(None);
        c.push_delta("Line without newline");
        let (out, _source) = c.finalize_and_drain();
        assert_eq!(out.len(), 1);
    }

    #[tokio::test]
    async fn e2e_stream_blockquote_simple_is_green() {
        let out = super::simulate_stream_markdown_for_tests(&["> Hello\n"], true);
        assert_eq!(out.len(), 1);
        let l = &out[0];
        assert_eq!(
            l.style.fg,
            Some(Color::Green),
            "expected blockquote line fg green, got {:?}",
            l.style.fg
        );
    }

    #[tokio::test]
    async fn e2e_stream_blockquote_nested_is_green() {
        let out = super::simulate_stream_markdown_for_tests(&["> Level 1\n>> Level 2\n"], true);
        // Filter out any blank lines that may be inserted at paragraph starts.
        let non_blank: Vec<_> = out
            .into_iter()
            .filter(|l| {
                let s = l
                    .spans
                    .iter()
                    .map(|sp| sp.content.clone())
                    .collect::<Vec<_>>()
                    .join("");
                let t = s.trim();
                // Ignore quote-only blank lines like ">" inserted at paragraph boundaries.
                !(t.is_empty() || t == ">")
            })
            .collect();
        assert_eq!(non_blank.len(), 2);
        assert_eq!(non_blank[0].style.fg, Some(Color::Green));
        assert_eq!(non_blank[1].style.fg, Some(Color::Green));
    }

    #[tokio::test]
    async fn e2e_stream_blockquote_with_list_items_is_green() {
        let out = super::simulate_stream_markdown_for_tests(&["> - item 1\n> - item 2\n"], true);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].style.fg, Some(Color::Green));
        assert_eq!(out[1].style.fg, Some(Color::Green));
    }

    #[tokio::test]
    async fn e2e_stream_nested_mixed_lists_ordered_marker_is_light_blue() {
        let md = [
            "1. First\n",
            "   - Second level\n",
            "     1. Third level (ordered)\n",
            "        - Fourth level (bullet)\n",
            "          - Fifth level to test indent consistency\n",
        ];
        let out = super::simulate_stream_markdown_for_tests(&md, true);
        // Find the line that contains the third-level ordered text
        let find_idx = out.iter().position(|l| {
            l.spans
                .iter()
                .map(|s| s.content.clone())
                .collect::<String>()
                .contains("Third level (ordered)")
        });
        let idx = find_idx.expect("expected third-level ordered line");
        let line = &out[idx];
        // Expect at least one span on this line to be styled light blue
        let has_light_blue = line
            .spans
            .iter()
            .any(|s| s.style.fg == Some(ratatui::style::Color::LightBlue));
        assert!(
            has_light_blue,
            "expected an ordered-list marker span with light blue fg on: {line:?}"
        );
    }

    #[tokio::test]
    async fn e2e_stream_blockquote_wrap_preserves_green_style() {
        let long = "> This is a very long quoted line that should wrap across multiple columns to verify style preservation.";
        let out = super::simulate_stream_markdown_for_tests(&[long, "\n"], true);
        // Wrap to a narrow width to force multiple output lines.
        let wrapped =
            crate::wrapping::word_wrap_lines(out.iter(), crate::wrapping::RtOptions::new(24));
        // Filter out purely blank lines
        let non_blank: Vec<_> = wrapped
            .into_iter()
            .filter(|l| {
                let s = l
                    .spans
                    .iter()
                    .map(|sp| sp.content.clone())
                    .collect::<Vec<_>>()
                    .join("");
                !s.trim().is_empty()
            })
            .collect();
        assert!(
            non_blank.len() >= 2,
            "expected wrapped blockquote to span multiple lines"
        );
        for (i, l) in non_blank.iter().enumerate() {
            assert_eq!(
                l.spans[0].style.fg,
                Some(Color::Green),
                "wrapped line {} should preserve green style, got {:?}",
                i,
                l.spans[0].style.fg
            );
        }
    }

    #[tokio::test]
    async fn heading_starts_on_new_line_when_following_paragraph() {
        // Stream a paragraph line, then a heading on the next line.
        // Expect two distinct rendered lines: "Hello." and "Heading".
        let mut c = super::MarkdownStreamCollector::new(None);
        c.push_delta("Hello.\n");
        let out1 = c.commit_complete_lines();
        let s1: Vec<String> = out1
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.clone())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .collect();
        assert!(
            out1.is_empty(),
            "the paragraph waits until the next block arrives, got {s1:?}"
        );

        c.push_delta("## Heading\n");
        let out2 = c.commit_complete_lines();
        let s2: Vec<String> = out2
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.clone())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .collect();
        assert_eq!(
            s2,
            vec!["Hello.", "", "## Heading"],
            "expected the paragraph, a blank separator, then the heading line"
        );

        let line_to_string = |l: &ratatui::text::Line<'_>| -> String {
            l.spans
                .iter()
                .map(|s| s.content.clone())
                .collect::<Vec<_>>()
                .join("")
        };

        assert_eq!(line_to_string(&out2[0]), "Hello.");
        assert_eq!(line_to_string(&out2[2]), "## Heading");
    }

    #[tokio::test]
    async fn heading_not_inlined_when_split_across_chunks() {
        // Paragraph without trailing newline, then a chunk that starts with the newline
        // and the heading text, then a final newline. The collector should first commit
        // only the paragraph line, and later commit the heading as its own line.
        let mut c = super::MarkdownStreamCollector::new(None);
        c.push_delta("Sounds good!");
        // No commit yet
        assert!(c.commit_complete_lines().is_empty());

        // Introduce the newline that completes the paragraph and the start of the heading.
        c.push_delta("\n## Adding Bird subcommand");
        let out1 = c.commit_complete_lines();
        let s1: Vec<String> = out1
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.clone())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .collect();
        assert!(
            s1.is_empty(),
            "the paragraph waits until the heading line completes, got {s1:?}"
        );

        // Now finish the heading line with the trailing newline.
        c.push_delta("\n");
        let out2 = c.commit_complete_lines();
        let s2: Vec<String> = out2
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.clone())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .collect();
        assert_eq!(
            s2,
            vec!["Sounds good!", "", "## Adding Bird subcommand"],
            "expected the paragraph, then the heading on its own line"
        );

        // Sanity check raw markdown rendering for a simple line does not produce spurious extras.
        let mut rendered: Vec<ratatui::text::Line<'static>> = Vec::new();
        crate::markdown::append_markdown("Hello.\n", None, &mut rendered);
        let rendered_strings: Vec<String> = rendered
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.clone())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .collect();
        assert_eq!(
            rendered_strings,
            vec!["Hello."],
            "unexpected markdown lines: {rendered_strings:?}"
        );
    }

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

    #[tokio::test]
    async fn lists_and_fences_commit_without_duplication() {
        // List case
        assert_streamed_equals_full(&["- a\n- ", "b\n- c\n"]).await;

        // Fenced code case: stream in small chunks
        assert_streamed_equals_full(&["```", "\nco", "de 1\ncode 2\n", "```\n"]).await;
    }

    #[tokio::test]
    async fn utf8_boundary_safety_and_wide_chars() {
        // Emoji (wide), CJK, control char, digit + combining macron sequences
        let input = "🙂🙂🙂\n汉字漢字\nA\u{0003}0\u{0304}\n";
        let deltas = vec![
            "🙂",
            "🙂",
            "🙂\n汉",
            "字漢",
            "字\nA",
            "\u{0003}",
            "0",
            "\u{0304}",
            "\n",
        ];

        let streamed = simulate_stream_markdown_for_tests(&deltas, true);
        let streamed_str = lines_to_plain_strings(&streamed);

        let mut rendered_all: Vec<ratatui::text::Line<'static>> = Vec::new();
        crate::markdown::append_markdown(input, None, &mut rendered_all);
        let rendered_all_str = lines_to_plain_strings(&rendered_all);

        assert_eq!(
            streamed_str, rendered_all_str,
            "utf8/wide-char streaming should equal full render without duplication or truncation"
        );
    }

    #[tokio::test]
    async fn e2e_stream_deep_nested_third_level_marker_is_light_blue() {
        let md = "1. First\n   - Second level\n     1. Third level (ordered)\n        - Fourth level (bullet)\n          - Fifth level to test indent consistency\n";
        let streamed = super::simulate_stream_markdown_for_tests(&[md], true);
        let streamed_strs = lines_to_plain_strings(&streamed);

        // Locate the third-level line in the streamed output; avoid relying on exact indent.
        let target_suffix = "1. Third level (ordered)";
        let mut found = None;
        for line in &streamed {
            let s: String = line.spans.iter().map(|sp| sp.content.clone()).collect();
            if s.contains(target_suffix) {
                found = Some(line.clone());
                break;
            }
        }
        let line = found.unwrap_or_else(|| {
            panic!("expected to find the third-level ordered list line; got: {streamed_strs:?}")
        });

        // The marker (including indent and "1.") is expected to be in the first span
        // and colored LightBlue; following content should be default color.
        assert!(
            !line.spans.is_empty(),
            "expected non-empty spans for the third-level line"
        );
        let marker_span = &line.spans[0];
        assert_eq!(
            marker_span.style.fg,
            Some(Color::LightBlue),
            "expected LightBlue 3rd-level ordered marker, got {:?}",
            marker_span.style.fg
        );
        // Find the first non-empty non-space content span and verify it is default color.
        let mut content_fg = None;
        for sp in &line.spans[1..] {
            let t = sp.content.trim();
            if !t.is_empty() {
                content_fg = Some(sp.style.fg);
                break;
            }
        }
        assert_eq!(
            content_fg.flatten(),
            None,
            "expected default color for 3rd-level content, got {content_fg:?}"
        );
    }

    #[tokio::test]
    async fn empty_fenced_block_is_dropped_and_separator_preserved_before_heading() {
        // An empty fenced code block followed by a heading should not render the fence,
        // but should preserve a blank separator line so the heading starts on a new line.
        let deltas = vec!["```bash\n```\n", "## Heading\n"]; // empty block and close in same commit
        let streamed = simulate_stream_markdown_for_tests(&deltas, true);
        let texts = lines_to_plain_strings(&streamed);
        assert!(
            texts.iter().all(|s| !s.contains("```")),
            "no fence markers expected: {texts:?}"
        );
        // Expect the heading and no fence markers. A blank separator may or may not be rendered at start.
        assert!(
            texts.iter().any(|s| s == "## Heading"),
            "expected heading line: {texts:?}"
        );
    }

    #[tokio::test]
    async fn paragraph_then_empty_fence_then_heading_keeps_heading_on_new_line() {
        let deltas = vec!["Para.\n", "```\n```\n", "## Title\n"]; // empty fence block in one commit
        let streamed = simulate_stream_markdown_for_tests(&deltas, true);
        let texts = lines_to_plain_strings(&streamed);
        let para_idx = match texts.iter().position(|s| s == "Para.") {
            Some(i) => i,
            None => panic!("para present"),
        };
        let head_idx = match texts.iter().position(|s| s == "## Title") {
            Some(i) => i,
            None => panic!("heading present"),
        };
        assert!(
            head_idx > para_idx,
            "heading should not merge with paragraph: {texts:?}"
        );
    }

    #[tokio::test]
    async fn loose_list_with_split_dashes_matches_full_render() {
        // Minimized failing sequence discovered by the helper: two chunks
        // that still reproduce the mismatch.
        let deltas = vec!["- item.\n\n", "-"];

        let streamed = simulate_stream_markdown_for_tests(&deltas, true);
        let streamed_strs = lines_to_plain_strings(&streamed);

        let full: String = deltas.iter().copied().collect();
        let mut rendered_all: Vec<ratatui::text::Line<'static>> = Vec::new();
        crate::markdown::append_markdown(&full, None, &mut rendered_all);
        let rendered_all_strs = lines_to_plain_strings(&rendered_all);

        assert_eq!(
            streamed_strs, rendered_all_strs,
            "streamed output should match full render without dangling '-' lines"
        );
    }

    #[tokio::test]
    async fn loose_vs_tight_list_items_streaming_matches_full() {
        // Deltas extracted from the session log around 2025-08-27T00:33:18.216Z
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

        let streamed = simulate_stream_markdown_for_tests(&deltas, true);
        let streamed_strs = lines_to_plain_strings(&streamed);

        // Compute a full render for diagnostics only.
        let full: String = deltas.iter().copied().collect();
        let mut rendered_all: Vec<ratatui::text::Line<'static>> = Vec::new();
        crate::markdown::append_markdown(&full, None, &mut rendered_all);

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
            streamed_strs, expected,
            "expected exact rendered lines for loose/tight section"
        );
    }

    // Targeted tests derived from fuzz findings. Each asserts streamed == full render.
    async fn assert_streamed_equals_full(deltas: &[&str]) {
        let streamed = simulate_stream_markdown_for_tests(deltas, true);
        let streamed_strs = lines_to_plain_strings(&streamed);
        let full: String = deltas.iter().copied().collect();
        let mut rendered: Vec<ratatui::text::Line<'static>> = Vec::new();
        crate::markdown::append_markdown(&full, None, &mut rendered);
        let rendered_strs = lines_to_plain_strings(&rendered);
        assert_eq!(streamed_strs, rendered_strs, "full:\n---\n{full}\n---");
    }

    #[tokio::test]
    async fn fuzz_class_bullet_duplication_variant_1() {
        assert_streamed_equals_full(&[
            "aph.\n- let one\n- bull",
            "et two\n\n  second paragraph \n",
        ])
        .await;
    }

    #[tokio::test]
    async fn fuzz_class_bullet_duplication_variant_2() {
        assert_streamed_equals_full(&[
            "- e\n  c",
            "e\n- bullet two\n\n  second paragraph in bullet two\n",
        ])
        .await;
    }

    #[tokio::test]
    async fn streaming_html_block_then_text_matches_full() {
        assert_streamed_equals_full(&[
            "HTML block:\n",
            "<div>inline block</div>\n",
            "more stuff\n",
        ])
        .await;
    }

    /// Stream `source` one character at a time and return the committed lines.
    ///
    /// Character-at-a-time is the worst case for a table: every row arrives in its own commit, so
    /// any line committed before the table closes is a line the final table would have rewritten.
    fn stream_char_by_char(source: &str, width: Option<usize>) -> Vec<Line<'static>> {
        let mut collector = MarkdownStreamCollector::new(width);
        let mut out = Vec::new();
        for character in source.chars() {
            let mut delta = [0u8; 4];
            let delta = character.encode_utf8(&mut delta);
            collector.push_delta(delta);
            if character == '\n' {
                out.extend(collector.commit_complete_lines());
            }
        }
        out.extend(collector.finalize_and_drain().0);
        out
    }

    fn assert_streamed_table_equals_full(source: &str, width: Option<usize>) {
        let streamed = lines_to_plain_strings(&stream_char_by_char(source, width));
        let mut rendered: Vec<Line<'static>> = Vec::new();
        crate::markdown::append_markdown(source, width, &mut rendered);
        assert_eq!(
            streamed,
            lines_to_plain_strings(&rendered),
            "streamed table should match the full render at width {width:?}"
        );
    }

    const STREAMED_TABLE: &str = concat!(
        "Here is a table:\n",
        "\n",
        "| Situation | Commit strategy |\n",
        "| --- | --- |\n",
        "| Streaming/tail append | Existing incremental insertion |\n",
        "| Width changes | Debounced full replay |\n",
        "| Height-only changes | Replay only when viewport bookkeeping requires it |\n",
        "| Rollback/session replacement/resume | Full replay |\n",
        "| Change above writable viewport | Full replay |\n",
    );

    #[tokio::test]
    async fn streamed_table_matches_full_render() {
        for width in [Some(60), Some(80), Some(120), None] {
            assert_streamed_table_equals_full(STREAMED_TABLE, width);
        }
    }

    #[tokio::test]
    async fn streamed_table_followed_by_prose_matches_full() {
        let source = format!("{STREAMED_TABLE}\nAnd some trailing prose.\n");
        assert_streamed_table_equals_full(&source, Some(80));
    }

    #[tokio::test]
    async fn streamed_table_spacing_matches_full_render() {
        const TABLE: &str = "| Fruit | Color | Count |\n| --- | --- | --- |\n| Apple | Red | 3 |\n| Banana | Yellow | 5 |\n";
        let sources = [
            format!("Here is the inventory:\n{TABLE}That is all for today.\n"),
            format!("Here is the inventory:\n\n{TABLE}\nThat is all for today.\n"),
            format!("Here is the inventory:\n\n{TABLE}"),
            format!("Here is the inventory:\n\n{TABLE}\n\n"),
            format!("{TABLE}That is all for today.\n"),
            format!("{TABLE}\n{TABLE}"),
        ];
        for source in &sources {
            for width in [Some(40), Some(80), None] {
                assert_streamed_table_equals_full(source, width);
            }
        }
    }

    #[tokio::test]
    async fn streamed_fenced_pipe_table_matches_full_render() {
        let source = "Example:\n\n```\n| A | B |\n| - | - |\n| 1 | 2 |\n```\n\nDone.\n";
        assert_streamed_table_equals_full(source, Some(80));
    }

    #[tokio::test]
    async fn streamed_table_never_commits_raw_pipe_syntax() {
        let streamed = lines_to_plain_strings(&stream_char_by_char(STREAMED_TABLE, Some(80)));
        assert!(
            !streamed.iter().any(|line| line.contains('|')),
            "raw markdown pipe syntax leaked into the transcript: {streamed:?}"
        );
        assert!(
            streamed.iter().any(|line| line.contains('━')),
            "expected a grid header rule in the transcript: {streamed:?}"
        );
    }

    #[tokio::test]
    async fn streamed_table_snapshot() {
        let transcript = lines_to_plain_strings(&stream_char_by_char(STREAMED_TABLE, Some(80)))
            .into_iter()
            .map(|line| line.trim_end().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        insta::assert_snapshot!("streamed_markdown_table", transcript);
    }

    #[tokio::test]
    async fn streamed_table_commits_column_rules_of_one_width() {
        let streamed = lines_to_plain_strings(&stream_char_by_char(STREAMED_TABLE, Some(80)));
        let rules = streamed
            .iter()
            .filter(|line| line.contains('─'))
            .map(|line| line.trim_end().to_string())
            .collect::<Vec<_>>();
        let distinct = rules.iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            distinct.len(),
            1,
            "column widths drifted mid-table across commits: {rules:?}"
        );
    }
}
