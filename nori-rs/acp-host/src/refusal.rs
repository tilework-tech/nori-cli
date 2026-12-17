//! Why an agent refused a request, in words a person can act on.
//!
//! Agents put the reason in different places: some in the JSON-RPC
//! `message`, some behind a generic message ("Internal error") in `data`,
//! either as a string or under a key such as `details`. This reads both and
//! never shows the raw envelope.

use nori_protocol::acp::v1 as acp;
use serde_json::Value;

/// JSON-RPC messages that name the error class but give no reason.
const GENERIC_MESSAGES: &[&str] = &[
    "Internal error",
    "Invalid params",
    "Invalid request",
    "Method not found",
    "Parse error",
];

/// Keys under which agents put a readable reason in `data`.
const REASON_KEYS: &[&str] = &["details", "detail", "message", "reason", "error"];

/// Longest reason shown, in characters; agents sometimes put a trace in `data`.
const MAX_REASON_CHARS: usize = 300;

/// The agent's reason for refusing a request, on one line, or a note that it
/// gave none.
pub(crate) fn refusal_reason(error: &acp::Error) -> String {
    let message = one_line(&error.message);
    let message = (!message.is_empty()
        && !GENERIC_MESSAGES
            .iter()
            .any(|generic| message.trim_end_matches('.').eq_ignore_ascii_case(generic)))
    .then_some(message);
    let detail = error
        .data
        .as_ref()
        .and_then(|data| match data {
            Value::String(text) => Some(text.as_str()),
            Value::Object(fields) => REASON_KEYS
                .iter()
                .find_map(|key| fields.get(*key).and_then(Value::as_str)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => None,
        })
        .map(one_line)
        .filter(|detail| !detail.is_empty());
    let reason = match (message, detail) {
        (Some(message), Some(detail)) if detail.contains(&message) => detail,
        (Some(message), Some(detail)) if !message.contains(&detail) => {
            format!("{message}: {detail}")
        }
        (Some(message), Some(_) | None) => message,
        (None, Some(detail)) => detail,
        (None, None) => {
            return format!("the agent gave no reason (error {})", i32::from(error.code));
        }
    };
    match reason.char_indices().nth(MAX_REASON_CHARS) {
        Some((cut, _)) => format!("{}…", &reason[..cut]),
        None => reason,
    }
}

/// `text` with every run of whitespace, line breaks included, as one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn reason(code: i32, message: &str, data: Option<Value>) -> String {
        let mut error = acp::Error::new(code, message.to_string());
        if let Some(data) = data {
            error = error.data(data);
        }
        refusal_reason(&error)
    }

    #[test]
    fn a_reason_that_repeats_the_message_is_shown_once() {
        assert_eq!(
            reason(
                -32603,
                "Rate limit",
                Some(serde_json::json!("Rate limit reached; retry in 20s"))
            ),
            "Rate limit reached; retry in 20s"
        );
    }

    #[test]
    fn generic_messages_are_left_out_whatever_their_case() {
        assert_eq!(
            reason(
                -32603,
                "internal error.",
                Some(serde_json::json!({"reason": "Quota spent"}))
            ),
            "Quota spent"
        );
    }

    #[test]
    fn a_multi_line_reason_reads_as_one_line() {
        assert_eq!(
            reason(-32602, "Bad model\n  try another", None),
            "Bad model try another"
        );
        let long = "x".repeat(400);
        assert_eq!(
            reason(-32602, &long, None).chars().count(),
            MAX_REASON_CHARS + 1
        );
    }
}
