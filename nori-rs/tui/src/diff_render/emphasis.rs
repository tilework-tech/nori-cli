//! Which words changed between a removed line and the added line that
//! replaced it.
//!
//! In a hunk, a run of removed lines followed by a run of added lines is an
//! edit. The removed and added lines are paired in order, and each pair is
//! diffed word by word. The changed words get a stronger tint so a small edit
//! inside a long line stands out. A pair that shares too little is a rewrite,
//! not an edit: it keeps the plain whole-line tint.

use std::ops::Range;

use ratatui::style::Style;
use ratatui::text::Span;
use similar::Algorithm;
use similar::DiffTag;
use similar::capture_diff_slices;

/// Below this share of unchanged text, a pair is treated as a rewrite.
const MIN_SHARED_FRACTION: f64 = 0.4;
/// Longer lines (minified code, data) keep the plain line tint.
const MAX_TOKENS: usize = 600;

/// Byte ranges of the changed words in a removed line and in the added line
/// paired with it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct PairEmphasis {
    pub(super) removed: Vec<Range<usize>>,
    pub(super) added: Vec<Range<usize>>,
}

/// For each line of a hunk (`Some(true)` added, `Some(false)` removed, `None`
/// context), the byte ranges to emphasize. Lines without a partner, and pairs
/// that are rewrites, get none.
pub(super) fn hunk_emphasis(lines: &[(Option<bool>, &str)]) -> Vec<Vec<Range<usize>>> {
    let mut emphasis = vec![Vec::new(); lines.len()];
    let mut index = 0;
    while index < lines.len() {
        let removed_start = index;
        while index < lines.len() && lines[index].0 == Some(false) {
            index += 1;
        }
        let added_start = index;
        while index < lines.len() && lines[index].0 == Some(true) {
            index += 1;
        }
        let removed = removed_start..added_start;
        let added = added_start..index;
        for (old, new) in removed.zip(added) {
            if let Some(pair) = pair_emphasis(lines[old].1, lines[new].1) {
                emphasis[old] = pair.removed;
                emphasis[new] = pair.added;
            }
        }
        if index == removed_start {
            index += 1;
        }
    }
    emphasis
}

/// Split a line into words (letters, digits, `_`), runs of whitespace, and
/// single other characters, as byte ranges.
fn tokens(text: &str) -> Vec<Range<usize>> {
    let mut tokens: Vec<Range<usize>> = Vec::new();
    let mut previous: Option<char> = None;
    for (at, ch) in text.char_indices() {
        let end = at + ch.len_utf8();
        let joins = match previous {
            Some(prev) => {
                (is_word_char(prev) && is_word_char(ch))
                    || (prev.is_whitespace() && ch.is_whitespace())
            }
            None => false,
        };
        match tokens.last_mut() {
            Some(last) if joins => last.end = end,
            Some(_) | None => tokens.push(at..end),
        }
        previous = Some(ch);
    }
    tokens
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// The changed words of `old` and `new`, or `None` when the two lines share
/// too little for word emphasis to help.
pub(super) fn pair_emphasis(old: &str, new: &str) -> Option<PairEmphasis> {
    let old_tokens = tokens(old);
    let new_tokens = tokens(new);
    if old_tokens.len().max(new_tokens.len()) > MAX_TOKENS {
        return None;
    }
    let old_words: Vec<&str> = old_tokens.iter().map(|r| &old[r.clone()]).collect();
    let new_words: Vec<&str> = new_tokens.iter().map(|r| &new[r.clone()]).collect();
    let span = |tokens: &[Range<usize>], range: Range<usize>| {
        tokens[range.start].start..tokens[range.end - 1].end
    };
    let mut pair = PairEmphasis::default();
    let mut shared = 0;
    for op in capture_diff_slices(Algorithm::Patience, &old_words, &new_words) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {
                shared += old_words[old_range]
                    .iter()
                    .filter(|word| !word.trim().is_empty())
                    .map(|word| word.len())
                    .sum::<usize>();
            }
            DiffTag::Delete => pair.removed.push(span(&old_tokens, old_range)),
            DiffTag::Insert => pair.added.push(span(&new_tokens, new_range)),
            DiffTag::Replace => {
                pair.removed.push(span(&old_tokens, old_range));
                pair.added.push(span(&new_tokens, new_range));
            }
        }
    }
    let visible = |text: &str| -> usize { text.split_whitespace().map(str::len).sum() };
    let longest = visible(old).max(visible(new));
    if longest == 0 || (shared as f64) < MIN_SHARED_FRACTION * longest as f64 {
        return None;
    }
    pair.removed = merge_across_spaces(trim_spaces(old, pair.removed), old);
    pair.added = merge_across_spaces(trim_spaces(new, pair.added), new);
    Some(pair)
}

/// Drop the whitespace at the edges of each range, and ranges that are only
/// whitespace.
fn trim_spaces(text: &str, ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges
        .into_iter()
        .filter_map(|range| {
            let slice = &text[range.clone()];
            let start = range.start + (slice.len() - slice.trim_start().len());
            let end = range.end - (slice.len() - slice.trim_end().len());
            (start < end).then_some(start..end)
        })
        .collect()
}

/// Join neighbouring ranges separated only by whitespace, so a changed phrase
/// reads as one mark.
fn merge_across_spaces(ranges: Vec<Range<usize>>, text: &str) -> Vec<Range<usize>> {
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        match merged.last_mut() {
            Some(last) if text[last.end..range.start].trim().is_empty() => last.end = range.end,
            Some(_) | None => merged.push(range),
        }
    }
    merged
}

/// Split `spans` (covering one line's text in order) at the `ranges` byte
/// boundaries and patch `emphasis` onto the pieces inside them.
pub(super) fn emphasize_spans(
    spans: Vec<Span<'static>>,
    ranges: &[Range<usize>],
    emphasis: Style,
) -> Vec<Span<'static>> {
    let covered: usize = spans.iter().map(|span| span.content.len()).sum();
    if ranges.is_empty() || ranges.iter().any(|range| range.end > covered) {
        return spans;
    }
    let mut out = Vec::new();
    let mut at = 0;
    for span in spans {
        let content = span.content.into_owned();
        let span_end = at + content.len();
        let mut cut = at;
        let mut pieces = Vec::new();
        for range in ranges {
            let start = range.start.clamp(at, span_end);
            let end = range.end.clamp(at, span_end);
            if start >= end {
                continue;
            }
            if cut < start {
                pieces.push((cut..start, false));
            }
            pieces.push((start..end, true));
            cut = end;
        }
        if cut < span_end {
            pieces.push((cut..span_end, false));
        }
        for (piece, emphasized) in pieces {
            let text = content[piece.start - at..piece.end - at].to_string();
            let style = if emphasized {
                span.style.patch(emphasis)
            } else {
                span.style
            };
            out.push(Span::styled(text, style));
        }
        at = span_end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn marked(text: &str, ranges: &[Range<usize>]) -> String {
        let mut out = String::new();
        let mut at = 0;
        for range in ranges {
            out.push_str(&text[at..range.start]);
            out.push('[');
            out.push_str(&text[range.clone()]);
            out.push(']');
            at = range.end;
        }
        out.push_str(&text[at..]);
        out
    }

    fn marked_pair(old: &str, new: &str) -> Option<(String, String)> {
        pair_emphasis(old, new).map(|pair| (marked(old, &pair.removed), marked(new, &pair.added)))
    }

    #[test]
    fn a_changed_word_is_marked_on_both_sides() {
        assert_eq!(
            marked_pair("let total = price * 2;", "let total = price * 3;"),
            Some((
                "let total = price * [2];".to_string(),
                "let total = price * [3];".to_string()
            ))
        );
    }

    #[test]
    fn neighbouring_changed_words_read_as_one_mark() {
        assert_eq!(
            marked_pair(
                "the quick brown fox jumps over the dog",
                "the slow red fox jumps over the dog"
            ),
            Some((
                "the [quick brown] fox jumps over the dog".to_string(),
                "the [slow red] fox jumps over the dog".to_string()
            ))
        );
    }

    #[test]
    fn an_insertion_inside_a_line_marks_only_the_new_words() {
        assert_eq!(
            marked_pair("fn load(path)", "fn load(path, retries)"),
            Some((
                "fn load(path)".to_string(),
                "fn load(path[, retries])".to_string()
            ))
        );
        assert_eq!(
            marked_pair("call one two three", "call one two extra three"),
            Some((
                "call one two three".to_string(),
                "call one two [extra] three".to_string()
            ))
        );
    }

    #[test]
    fn a_rewritten_line_is_not_word_marked() {
        assert_eq!(marked_pair("alpha beta gamma", "one two three four"), None);
    }

    #[test]
    fn removed_and_added_runs_pair_in_order_and_leftovers_stay_plain() {
        let lines = [
            (None, "context"),
            (Some(false), "value = 1"),
            (Some(false), "other = 2"),
            (Some(true), "value = 10"),
            (None, "context"),
            (Some(true), "brand new line"),
        ];
        let emphasis = hunk_emphasis(&lines);
        let rendered: Vec<String> = lines
            .iter()
            .zip(&emphasis)
            .map(|((_, text), ranges)| marked(text, ranges))
            .collect();
        assert_eq!(
            rendered,
            vec![
                "context",
                "value = [1]",
                "other = 2",
                "value = [10]",
                "context",
                "brand new line",
            ]
        );
    }

    #[test]
    fn emphasis_splits_styled_spans_at_word_edges() {
        let bold = Style::default().add_modifier(ratatui::style::Modifier::BOLD);
        let spans = vec![Span::raw("let x"), Span::raw(" = 42;")];
        let out = emphasize_spans(spans, &[4..5, 8..10], bold);
        let pieces: Vec<(String, bool)> = out
            .iter()
            .map(|span| {
                (
                    span.content.to_string(),
                    span.style
                        .add_modifier
                        .contains(ratatui::style::Modifier::BOLD),
                )
            })
            .collect();
        assert_eq!(
            pieces,
            vec![
                ("let ".to_string(), false),
                ("x".to_string(), true),
                (" = ".to_string(), false),
                ("42".to_string(), true),
                (";".to_string(), false),
            ]
        );
    }
}
