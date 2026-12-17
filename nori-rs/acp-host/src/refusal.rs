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

/// The agent's reason for refusing a request, or a note that it gave none.
pub(crate) fn refusal_reason(error: &acp::Error) -> String {
    let message = error.message.trim();
    let message = (!message.is_empty() && !GENERIC_MESSAGES.contains(&message)).then_some(message);
    let detail = error.data.as_ref().and_then(data_reason);
    match (message, detail) {
        (Some(message), Some(detail)) if !message.contains(&detail) => {
            format!("{message}: {detail}")
        }
        (Some(message), Some(_) | None) => message.to_string(),
        (None, Some(detail)) => detail,
        (None, None) => format!("the agent gave no reason (error {})", i32::from(error.code)),
    }
}

fn data_reason(data: &Value) -> Option<String> {
    let text = match data {
        Value::String(text) => Some(text.as_str()),
        Value::Object(fields) => REASON_KEYS
            .iter()
            .find_map(|key| fields.get(*key).and_then(Value::as_str)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => None,
    };
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(ToString::to_string)
}
