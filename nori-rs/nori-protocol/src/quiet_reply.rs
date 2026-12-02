//! Presentation of the agent's trailing no-response marker. ACP events and
//! transcript records keep the original text.

/// The displayable prefix of one assistant message. During streaming, hold
/// a possible marker until its next characters distinguish it from normal
/// text. The caller keeps the original buffer so a mid-message example can
/// still appear as soon as more text arrives.
pub fn visible_reply(text: &str, streaming: bool) -> &str {
    const TAG: &str = "<no-response";
    let trimmed = text.trim_end();
    let Some((start, _)) = trimmed
        .char_indices()
        .rev()
        .take(216)
        .find(|(_, c)| *c == '<')
    else {
        return text;
    };
    let candidate = &trimmed[start..];
    let quiet = if let Some(suffix) = candidate.strip_prefix(TAG) {
        let (attributes, closed) = match suffix.strip_suffix('>') {
            Some(body) => (body.strip_suffix('/').unwrap_or(body), true),
            None => (suffix.strip_suffix('/').unwrap_or(suffix), false),
        };
        (closed || streaming)
            && (attributes.is_empty()
                || (attributes.starts_with(char::is_whitespace)
                    && !attributes.contains('>')
                    && attributes
                        .chars()
                        .skip(1)
                        .map(char::len_utf16)
                        .sum::<usize>()
                        <= 200))
    } else {
        streaming && TAG.starts_with(candidate)
    };
    if quiet {
        let prefix = &text[..start];
        if prefix.trim().is_empty() { "" } else { prefix }
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::visible_reply;
    use pretty_assertions::assert_eq;

    #[test]
    fn quiet_reply_only_consumes_a_trailing_marker() {
        for tag in [
            "<no-response/>",
            "<no-response emoji=\"wave\"/>",
            "<no-response>",
        ] {
            let reply = format!("text\n{tag}\n");
            assert_eq!(visible_reply(&reply, false), "text\n");
            for (end, _) in tag.char_indices().skip(1) {
                assert_eq!(visible_reply(&tag[..end], true), "");
                assert_eq!(visible_reply(&tag[..end], false), &tag[..end]);
            }
            let example = format!("Use `{tag}` to keep quiet.");
            assert_eq!(visible_reply(&example, false), example);
        }
    }
}
