//! The name a generic (`other`) ACP tool call is counted under.
//!
//! Adapters without a structured tool name put the tool's arguments in its
//! title, for example `Parallel Web Search: <query>`. Counting by the whole
//! title would give every call its own row and copy argument text into the
//! summary. The name is the title up to where the call's own argument text
//! begins, so calls of one tool share a row while unrelated tools that happen
//! to share a separator stay apart. The live tool cell keeps the full title.

/// Characters that may sit between a tool's name and its argument text.
const SEPARATORS: &[char] = &[
    '"', '\'', '“', '”', '‘', '’', '«', '»', '(', ')', '[', ']', '{', '}', ':', '=', ',', '–', '—',
];

enum Cut {
    /// No argument text was found in the title.
    Unchanged,
    /// The title is argument text only.
    Empty,
    /// The title up to where its argument text begins.
    Name(String),
}

impl Cut {
    /// The counted name, falling back to the whole `title` when nothing was cut.
    fn name_or(self, title: &str) -> Option<String> {
        match self {
            Cut::Unchanged => Some(title.trim().to_string()).filter(|name| !name.is_empty()),
            Cut::Empty => None,
            Cut::Name(name) => Some(name),
        }
    }
}

/// The counted name for a generic tool call, from the title it finished with,
/// its merged raw input, and the title it carried before it finished. `None`
/// means the title is only argument text, so the call counts under its kind.
pub(super) fn counted_name(
    title: &str,
    raw_input: Option<&serde_json::Value>,
    first_title: Option<&str>,
) -> Option<String> {
    let mut arguments = Vec::new();
    if let Some(raw_input) = raw_input {
        collect_strings(raw_input, &mut arguments);
    }
    match cut(title, &arguments) {
        Cut::Unchanged => match first_title.map(str::trim) {
            Some(first) if !first.is_empty() && first != title.trim() => {
                cut(first, &arguments).name_or(first)
            }
            Some(_) | None => Cut::Unchanged.name_or(title),
        },
        cut @ (Cut::Empty | Cut::Name(_)) => cut.name_or(title),
    }
}

/// Cut the title where the call's argument text begins. Argument text that
/// runs to the end of the title wins, so an argument that repeats a word of
/// the tool's name does not shorten it. Otherwise the earliest argument that
/// stands as whole words inside the title is cut.
///
/// Argument text may start after punctuation (`Search: q`, `Search "q"`). After
/// plain spaces only, it must be more than one word, so a one-word argument
/// that equals the last word of the name (`Weather Report` with `Report`) does
/// not cut the name.
fn cut(title: &str, arguments: &[&str]) -> Cut {
    let title = title.trim();
    let is_separator = |ch: char| ch.is_whitespace() || SEPARATORS.contains(&ch);
    let starts: Vec<usize> = std::iter::once(0)
        .chain(
            title
                .char_indices()
                .filter(|&(_, ch)| is_separator(ch))
                .map(|(index, ch)| index + ch.len_utf8()),
        )
        .collect();
    let after_punctuation = |start: usize| {
        title[..start]
            .chars()
            .rev()
            .take_while(|&ch| is_separator(ch))
            .any(|ch| !ch.is_whitespace())
    };
    let matched_rest = |start: usize| {
        arguments
            .iter()
            .filter(move |argument| {
                start == 0
                    || after_punctuation(start)
                    || argument.split_whitespace().nth(1).is_some()
            })
            .filter_map(move |argument| title[start..].strip_prefix(*argument))
    };
    let tail = starts
        .iter()
        .copied()
        .find(|&start| matched_rest(start).any(|rest| rest.chars().all(is_separator)));
    let inner = || {
        starts.iter().copied().find(|&start| {
            start > 0
                && matched_rest(start).any(|rest| rest.chars().next().is_none_or(is_separator))
        })
    };
    match tail.or_else(inner) {
        Some(start) => {
            let name = title[..start].trim_end_matches(is_separator);
            if name.is_empty() {
                Cut::Empty
            } else {
                Cut::Name(name.to_string())
            }
        }
        None => Cut::Unchanged,
    }
}

fn collect_strings<'a>(value: &'a serde_json::Value, strings: &mut Vec<&'a str>) {
    match value {
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {}
        serde_json::Value::String(text) => {
            let text = text.trim();
            if !text.is_empty() {
                strings.push(text);
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                collect_strings(value, strings);
            }
        }
        serde_json::Value::Object(map) => {
            for value in map.values() {
                collect_strings(value, strings);
            }
        }
    }
}
