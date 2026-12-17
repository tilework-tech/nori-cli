//! A streamed message must read the same as the finished one: every line
//! committed while streaming is the line the final render puts there, at any
//! width and however the text is split into chunks.

use pretty_assertions::assert_eq;
use ratatui::text::Line;

use super::MarkdownStreamCollector;
use crate::markdown;

fn plain(lines: &[Line<'_>]) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect()
}

fn styled(lines: &[Line<'_>]) -> Vec<String> {
    lines.iter().map(|line| format!("{line:?}")).collect()
}

fn final_render(source: &str, width: Option<usize>) -> Vec<Line<'static>> {
    let mut rendered = Vec::new();
    markdown::append_markdown(source, width, &mut rendered);
    rendered
}

/// Stream `chunks`, checking after every commit that what has been committed
/// so far is the start of the final render. Returns everything committed,
/// including what finalizing drains.
fn stream_checking_prefixes(chunks: &[&str], width: Option<usize>) -> Vec<Line<'static>> {
    let source: String = chunks.concat();
    let expected = styled(&final_render(&source, width));
    let mut collector = MarkdownStreamCollector::new(width);
    let mut committed: Vec<Line<'static>> = Vec::new();
    for chunk in chunks {
        collector.push_delta(chunk);
        committed.extend(collector.commit_complete_lines());
        let so_far = styled(&committed);
        assert!(
            so_far.len() <= expected.len() && so_far == expected[..so_far.len()],
            "after {chunk:?}, committed lines differ from the final render\nsource:\n{source}\ncommitted:\n{:#?}\nfinal:\n{:#?}",
            plain(&committed),
            plain(&final_render(&source, width)),
        );
    }
    committed.extend(collector.finalize_and_drain().0);
    committed
}

fn assert_streams_like_final(chunks: &[&str], width: Option<usize>) {
    let source: String = chunks.concat();
    let streamed = stream_checking_prefixes(chunks, width);
    assert_eq!(
        styled(&streamed),
        styled(&final_render(&source, width)),
        "source:\n{source}"
    );
}

#[test]
fn emphasis_across_a_line_break_streams_as_it_finishes() {
    assert_streams_like_final(&["Some *emphasis\n", "that ends* here.\n"], None);
    assert_streams_like_final(&["a **bold\n", "still** end\n", "\n", "next\n"], Some(30));
}

#[test]
fn a_setext_heading_streams_as_a_heading() {
    assert_streams_like_final(&["Text\n", "---\n", "\n", "after\n"], None);
    assert_streams_like_final(&["Title\n", "===\n"], Some(20));
}

#[test]
fn a_backslash_hard_break_streams_without_the_backslash() {
    assert_streams_like_final(&["first line\\\n", "second line\n"], None);
}

#[test]
fn a_tight_list_item_continued_lazily_streams_as_one_item() {
    assert_streams_like_final(&["- one *start\n", "end* of one\n", "- two\n"], Some(24));
}

#[test]
fn quoted_lines_stream_as_one_quote() {
    assert_streams_like_final(
        &["> quoted *start\n", "> end* here\n", "\n", "plain\n"],
        None,
    );
}

const CORPUS: &[&str] = &[
    "Intro paragraph with *emphasis\nacross lines* and `code\nspan` too.\n\n- tight one\n- tight *two\n  continued* item\n- three\n\nTitle\n=====\n\nA line with a hard break\\\nafter it.\n\n> quoted *start\n> end* here\n\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n\n1. first\n2. second with a long tail that wraps at narrow widths\n\nDone.\n",
    "The quick brown fox jumps over the lazy dog and keeps running far away (into the woods) now.\n\nSub\n---\n\n* a\n* b\n\n  loose para in b\n* c\n\nlast **bold\nacross** words\n",
    "| a | b |\n|---|---|\n| 1 | 2 |\n\ntext after table *with\nemphasis*\n",
];

/// Deterministic chunk boundaries for a seed.
fn chunks_for(source: &str, seed: u64) -> Vec<&str> {
    let mut state = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < source.len() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let mut end = (start + 1 + (state % 12) as usize).min(source.len());
        while !source.is_char_boundary(end) {
            end += 1;
        }
        chunks.push(&source[start..end]);
        start = end;
    }
    chunks
}

#[test]
fn any_chunking_at_any_width_streams_like_the_final_render() {
    for source in CORPUS {
        for width in [None, Some(16), Some(24), Some(80)] {
            for seed in 0..40 {
                assert_streams_like_final(&chunks_for(source, seed), width);
            }
        }
    }
}

#[test]
fn a_setext_heading_over_several_lines_streams_as_one_heading() {
    assert_streams_like_final(
        &["First line\n", "second line\n", "third line\n", "---\n"],
        None,
    );
    assert_streams_like_final(
        &[
            "Alpha plain\nbeta plain\n",
            "gamma plain\ndelta plain\n",
            "===\n\nafter\n",
        ],
        Some(24),
    );
}

#[test]
fn a_long_plain_paragraph_still_streams_before_it_ends() {
    let mut collector = MarkdownStreamCollector::new(None);
    let mut committed = Vec::new();
    for n in 0..40 {
        collector.push_delta(&format!("plain line {n:02}\n"));
        committed.extend(collector.commit_complete_lines());
    }
    assert!(
        plain(&committed).contains(&"plain line 00".to_string()),
        "early lines of a long paragraph are committed while it streams"
    );
}

#[test]
fn a_long_paragraph_with_an_unclosed_marker_still_streams_before_it_ends() {
    for first_line in [
        "the pallet_count field\n",
        "a total of 4*6 boxes\n",
        "an *unclosed emphasis\n",
    ] {
        let mut collector = MarkdownStreamCollector::new(Some(40));
        collector.push_delta(first_line);
        let mut committed = collector.commit_complete_lines();
        for n in 0..40 {
            collector.push_delta(&format!("plain line {n:02}\n"));
            committed.extend(collector.commit_complete_lines());
        }
        assert!(
            plain(&committed).contains(&"plain line 00".to_string()),
            "after {first_line:?}, early lines are committed while the paragraph streams: {:?}",
            plain(&committed)
        );
    }
}

/// A long paragraph whose short emphasis and code span each close on the
/// next line, so the held window slides past their first line while their
/// closer has already arrived.
const SHORT_SPANS_IN_A_LONG_PARAGRAPH: &str = "Restock plan for the synthetic depot
row two of the restock plan text
row three starts *a brief highlight that
ends on row four* just after it and
row five starts `a quick code note that
ends on row six` right after that
row seven of the restock plan text
row eight of the restock plan text
row nine of the restock plan text
row ten of the restock plan text
row eleven of the restock plan text
row twelve of the restock plan text
row thirteen of the restock plan text
row fourteen closes the restock plan.
";

#[test]
fn a_short_span_crossing_the_held_window_streams_like_the_final_render() {
    let lines: Vec<&str> = SHORT_SPANS_IN_A_LONG_PARAGRAPH
        .split_inclusive('\n')
        .collect();
    for width in [None, Some(24), Some(40)] {
        assert_streams_like_final(&lines, width);
        for seed in 0..10 {
            assert_streams_like_final(&chunks_for(SHORT_SPANS_IN_A_LONG_PARAGRAPH, seed), width);
        }
    }
}

fn hard_break_rows(count: usize) -> String {
    (0..count)
        .map(|n| format!("pallet {n:03} checked in\\\n"))
        .chain(std::iter::once("all pallets counted.\n".to_string()))
        .collect()
}

#[test]
fn a_long_run_of_hard_breaks_streams_like_the_final_render() {
    let source = hard_break_rows(30);
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    for width in [None, Some(16), Some(40)] {
        assert_streams_like_final(&lines, width);
        for seed in 0..10 {
            assert_streams_like_final(&chunks_for(&source, seed), width);
        }
    }
}

#[test]
fn a_long_run_of_hard_breaks_reaches_history_while_it_streams() {
    let source = hard_break_rows(40);
    let mut collector = MarkdownStreamCollector::new(Some(40));
    let mut committed = Vec::new();
    for line in source.split_inclusive('\n').take(40) {
        collector.push_delta(line);
        committed.extend(collector.commit_complete_lines());
    }
    assert!(
        plain(&committed).contains(&"pallet 000 checked in".to_string()),
        "early hard-break lines are committed, without their backslash, while the run streams: {:?}",
        plain(&committed)
    );
}

/// Streamed lines are never rewritten, so text that uses a reference before
/// its definition arrives stays literal in the scrollback, and at a narrow
/// width, where the resolved link takes more rows, a later line is committed
/// twice. Parity would mean holding every paragraph with a `[label]` until
/// the reply ends.
#[test]
#[ignore = "late reference definitions: trade-off awaiting a product decision"]
fn a_reference_defined_after_its_use_streams_like_the_final_render() {
    assert_streams_like_final(
        &[
            "See [the guide] for setup.\n\n",
            "More text.\n\n",
            "[the guide]: https://example.test/guide\n",
        ],
        None,
    );
    assert_streams_like_final(
        &[
            "See [the guide] for setup.\n\n",
            "Run the installer next.\n\n",
            "[the guide]: https://example.test/guide\n\nDone.\n",
        ],
        Some(30),
    );
}
