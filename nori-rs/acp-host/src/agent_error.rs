//! What went wrong at an agent, in words a person can act on. Every error an
//! agent returns is read here and nowhere else.
//!
//! - The agent's own words are always shown. ACP gives `error.data` no fixed
//!   shape, so a shape this does not recognize is shown as it came.
//! - Only the error code says what kind of failure it was, with one exception:
//!   Nori Cloud's broker marks an error that came from the agent behind it, so
//!   a model provider's sign-in failure is not taken for Nori Cloud's own. An
//!   unknown code is a generic failure, as ACP requires.
//! - The text may add advice after the agent's words, or mark a failure as
//!   worth retrying. It never names the failure or replaces those words.

use std::sync::LazyLock;

use nori_protocol::acp::v1 as acp;
use regex::Regex;
use serde_json::Value;

use crate::registry::AcpAgentConfig;

/// JSON-RPC messages that name the error class but give no reason.
const GENERIC_MESSAGES: &[&str] = &[
    "Internal error",
    "Invalid params",
    "Invalid request",
    "Method not found",
    "Parse error",
];

/// Keys under which agents put a readable reason in `data`.
const REASON_KEYS: &[&str] = &["details", "detail", "message", "reason", "error", "data"];

/// Key of `data` under which Nori's broker classifies an error. It is for
/// programs, so its content is never shown.
const NORI_ERROR_KEY: &str = "nori/error";

/// Longest text shown from an agent, in characters. Some put a trace in
/// `data`.
const MAX_REASON_CHARS: usize = 1000;

/// Longest unrecognized `data` shown, in characters.
const MAX_RAW_DATA_CHARS: usize = 300;

/// Terminal control sequences: CSI, OSC, and two-character escapes.
#[expect(clippy::expect_used, reason = "the pattern is a literal")]
static ESCAPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-Z\\-_])")
        .expect("valid pattern")
});

/// The kind of failure an error code names.
///
/// `-32000` and `-32002` are ACP's. The rest are Nori's own, sent by
/// `nori-handroll acp` and the broker behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentErrorKind {
    SignInRequired,
    /// The agent is reachable, but the model provider it uses refused its
    /// credentials.
    ProviderSignInRequired,
    /// Something the request names, such as a session or a file, is missing.
    NotFound,
    /// The agent's backing service is unreachable.
    Unreachable,
    /// The agent is still finishing a turn from an earlier connection.
    Busy,
    /// The session exists but cannot be reattached.
    SessionNotResumable,
    NoActiveSession,
    SessionAlreadyActive,
    Other,
}

impl AgentErrorKind {
    pub fn of(error: &acp::Error) -> Self {
        let category = behind_the_agent(error);
        if let Some("authentication_required" | "authentication_rejected") = category {
            return Self::ProviderSignInRequired;
        }
        match i32::from(error.code) {
            -32000 if category.is_some() => Self::Other,
            -32000 => Self::SignInRequired,
            -32002 => Self::NotFound,
            -32010 => Self::Unreachable,
            -32011 => Self::Busy,
            -32012 => Self::SessionNotResumable,
            -32014 => Self::NoActiveSession,
            -32015 => Self::SessionAlreadyActive,
            _ => Self::Other,
        }
    }
}

/// An error an agent returned, beside the text that explains it. Displaying
/// it, alone or in a chain, never prints the raw payload.
#[derive(Debug, Clone)]
pub struct AgentError {
    message: String,
    error: acp::Error,
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AgentError {}

impl AgentError {
    /// `error`, with `message` as its explanation.
    pub fn explained(message: String, error: acp::Error) -> Self {
        Self { message, error }
    }

    /// `error` with only the agent's reason as its text.
    pub(crate) fn reason(error: acp::Error) -> Self {
        Self {
            message: agent_error_reason(&error),
            error,
        }
    }

    /// `error` as the reason `action` failed.
    pub(crate) fn during(action: &str, error: acp::Error) -> Self {
        Self {
            message: format!("{action}: {}", agent_error_reason(&error)),
            error,
        }
    }
}

/// The error the agent returned, when `error` came from one.
pub fn agent_error(error: &anyhow::Error) -> Option<&acp::Error> {
    error.chain().find_map(|cause| {
        cause
            .downcast_ref::<AgentError>()
            .map(|refused| &refused.error)
            .or_else(|| cause.downcast_ref())
    })
}

/// `error` with text for a caller that already says what failed, such as
/// "Failed to start ACP session: ...".
pub fn explain(error: anyhow::Error, agent: &AcpAgentConfig) -> anyhow::Error {
    let Some(refusal) = agent_error(&error) else {
        return anyhow::Error::msg(failure_message(&error, agent));
    };
    let message = match AgentErrorKind::of(refusal) {
        AgentErrorKind::Other => with_advice(
            agent_error_reason(refusal),
            &advice_for(refusal, &agent.auth_hint),
        ),
        AgentErrorKind::SignInRequired
        | AgentErrorKind::ProviderSignInRequired
        | AgentErrorKind::NotFound
        | AgentErrorKind::Unreachable
        | AgentErrorKind::Busy
        | AgentErrorKind::SessionNotResumable
        | AgentErrorKind::NoActiveSession
        | AgentErrorKind::SessionAlreadyActive => failure_message(&error, agent),
    };
    AgentError::explained(message, refusal.clone()).into()
}

/// What to tell the user about a failure at `agent`: an error it returned, or
/// one from starting or reaching it.
pub fn failure_message(error: &anyhow::Error, agent: &AcpAgentConfig) -> String {
    if let Some(error) = agent_error(error) {
        return agent_error_message(error, &agent.display_name, &agent.auth_hint);
    }
    let missing = error
        .chain()
        .filter_map(|cause| cause.downcast_ref::<std::io::Error>())
        .any(|error| error.kind() == std::io::ErrorKind::NotFound);
    if missing {
        return format!(
            "Could not find the {} CLI. Suggested fix: {}",
            agent.display_name, agent.install_hint
        );
    }
    let text = format!("{error:#}");
    let advice = advice(&text, &agent.auth_hint);
    with_advice(text, &advice)
}

/// What to tell the user about an error `agent_name` returned.
pub fn agent_error_message(error: &acp::Error, agent_name: &str, auth_hint: &str) -> String {
    let (lead, next_step) = match AgentErrorKind::of(error) {
        AgentErrorKind::SignInRequired => (
            format!("{agent_name} is not signed in"),
            // The agent's own instructions fit this machine better.
            if data_text(error).is_some() {
                String::new()
            } else {
                auth_hint.to_string()
            },
        ),
        AgentErrorKind::ProviderSignInRequired => (
            format!("{agent_name}'s model provider is not signed in"),
            "Check the provider's connection on the dashboard's Integrations page.".to_string(),
        ),
        AgentErrorKind::NotFound => (
            format!("{agent_name} couldn't find the session or file"),
            "If the session is gone, pick another from /resume or start a new one.".to_string(),
        ),
        AgentErrorKind::Unreachable => (
            format!("{agent_name} couldn't reach its backing service"),
            "Check your network, then try again.".to_string(),
        ),
        AgentErrorKind::Busy => (
            format!("{agent_name} is still finishing an earlier turn"),
            "Wait a moment, then try again.".to_string(),
        ),
        AgentErrorKind::SessionNotResumable => (
            format!("{agent_name} can't reattach that session"),
            "Start a new session instead.".to_string(),
        ),
        AgentErrorKind::NoActiveSession => (
            format!("{agent_name} has no active session"),
            "Start a new chat with /new.".to_string(),
        ),
        AgentErrorKind::SessionAlreadyActive => (
            format!("{agent_name} already has an active session"),
            "Close it with /close first.".to_string(),
        ),
        AgentErrorKind::Other => (
            format!("{agent_name} couldn't complete the request"),
            advice_for(error, auth_hint),
        ),
    };
    with_advice(format!("{lead}: {}", agent_error_reason(error)), &next_step)
}

/// The agent's own words, on one line, or a note that it gave none.
pub fn agent_error_reason(error: &acp::Error) -> String {
    let message = one_line(&error.message);
    let is_generic = GENERIC_MESSAGES
        .iter()
        .any(|generic| message.trim_end_matches('.').eq_ignore_ascii_case(generic));
    let message = (!message.is_empty() && !is_generic).then_some(message);
    let detail = data_text(error).or_else(|| raw_data(error));
    let reason = match (message, detail) {
        (Some(message), Some(detail)) if detail.contains(&message) => detail,
        (Some(message), Some(detail)) if !message.contains(&detail) => {
            format!("{}: {detail}", message.trim_end_matches('.'))
        }
        (Some(message), Some(_) | None) => message,
        (None, Some(detail)) => detail,
        (None, None) => {
            return format!("the agent gave no reason (error {})", i32::from(error.code));
        }
    };
    shorten(&reason, MAX_REASON_CHARS)
}

/// Whether trying again may help, for a loop nobody is watching.
pub fn is_retryable(error: &anyhow::Error) -> bool {
    let Some(error) = agent_error(error) else {
        return looks_transient(&format!("{error:#}"));
    };
    match AgentErrorKind::of(error) {
        AgentErrorKind::Unreachable | AgentErrorKind::Busy => true,
        AgentErrorKind::SignInRequired
        | AgentErrorKind::ProviderSignInRequired
        | AgentErrorKind::NotFound
        | AgentErrorKind::SessionNotResumable
        | AgentErrorKind::NoActiveSession
        | AgentErrorKind::SessionAlreadyActive => false,
        AgentErrorKind::Other => looks_transient(&searchable_text(error)),
    }
}

/// The category Nori Cloud's broker gave an error that came from the agent it
/// runs. Signing in to Nori Cloud does not help with one.
fn behind_the_agent(error: &acp::Error) -> Option<&str> {
    error
        .data
        .as_ref()?
        .get(NORI_ERROR_KEY)?
        .get("category")?
        .as_str()
}

/// `data` as the agent sent it, without what Nori's broker added.
fn sent_data(error: &acp::Error) -> Option<Value> {
    let mut data = error.data.clone()?;
    if let Value::Object(fields) = &mut data {
        fields.remove(NORI_ERROR_KEY);
    }
    Some(data)
}

/// The readable text in `data`: the whole value, or the first under a key
/// agents use for it, at any depth.
fn data_text(error: &acp::Error) -> Option<String> {
    fn find(data: &Value) -> Option<String> {
        match data {
            Value::String(text) => Some(one_line(text)).filter(|text| !text.is_empty()),
            Value::Object(fields) => REASON_KEYS
                .iter()
                .filter_map(|key| fields.get(*key))
                .find_map(find),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => None,
        }
    }
    find(&sent_data(error)?)
}

/// `data` as it came, for an error whose code Nori does not know. A known
/// code explains itself, and its `data` holds IDs for programs, as do the
/// `nori/*` keys.
fn raw_data(error: &acp::Error) -> Option<String> {
    let data = sent_data(error).filter(|data| match data {
        Value::Null => false,
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.keys().all(|key| key.starts_with("nori/")),
        Value::Bool(_) | Value::Number(_) => true,
    })?;
    (AgentErrorKind::of(error) == AgentErrorKind::Other)
        .then(|| shorten(&one_line(&data.to_string()), MAX_RAW_DATA_CHARS))
}

fn searchable_text(error: &acp::Error) -> String {
    let data = sent_data(error).map(|data| data.to_string());
    format!("{} {}", error.message, data.unwrap_or_default())
}

/// A next step suggested by what an agent's error says, or nothing.
fn advice_for(error: &acp::Error, auth_hint: &str) -> String {
    let auth_hint = if behind_the_agent(error).is_some() {
        ""
    } else {
        auth_hint
    };
    advice(&searchable_text(error), auth_hint)
}

/// A next step suggested by what the text says, or nothing.
fn advice(text: &str, auth_hint: &str) -> String {
    if looks_like_sign_in(text) {
        if auth_hint.is_empty() || text.contains(auth_hint) {
            String::new()
        } else {
            format!("If this is a sign-in problem: {auth_hint}")
        }
    } else if looks_too_long(text) {
        "Use /compact to reduce the context, or start a new session.".to_string()
    } else if looks_like_server_trouble(text) {
        "This is usually temporary, so try again.".to_string()
    } else {
        String::new()
    }
}

fn with_advice(text: String, advice: &str) -> String {
    if advice.is_empty() {
        text
    } else if text.ends_with(['.', '!', '?']) {
        format!("{text} {advice}")
    } else {
        format!("{text}. {advice}")
    }
}

fn looks_like_sign_in(text: &str) -> bool {
    mentions(
        text,
        &[
            "api key",
            "api_key",
            "unauthorized",
            "401",
            "authenticate",
            "authenticated",
            "authentication",
            "log in",
            "login",
            "not logged in",
            "not signed in",
        ],
    )
}

fn looks_too_long(text: &str) -> bool {
    mentions(text, &["prompt is too long"])
}

fn looks_like_server_trouble(text: &str) -> bool {
    mentions(
        text,
        &[
            "500",
            "502",
            "503",
            "504",
            "529",
            "server error",
            "server_error",
            "api_error",
            "overloaded",
            "overloaded_error",
        ],
    )
}

fn looks_transient(text: &str) -> bool {
    let is_limited = mentions(
        text,
        &[
            "429",
            "quota",
            "rate limit",
            "rate_limit",
            "rate_limit_error",
            "too many requests",
            "out of extra usage",
            "usage limit",
            "exceeded your usage",
        ],
    );
    !looks_like_sign_in(text)
        && !looks_too_long(text)
        && (is_limited || looks_like_server_trouble(text))
}

/// Whether `text` has one of `phrases` as whole words, in any case.
fn mentions(text: &str, phrases: &[&str]) -> bool {
    let text = text.to_lowercase();
    let is_word = |character: char| character.is_alphanumeric() || character == '_';
    phrases.iter().any(|phrase| {
        text.match_indices(phrase).any(|(start, found)| {
            !text[..start].ends_with(is_word) && !text[start + found.len()..].starts_with(is_word)
        })
    })
}

/// `text` without terminal escapes, with every run of whitespace, line breaks
/// included, as one space.
fn one_line(text: &str) -> String {
    ESCAPES
        .replace_all(text, "")
        .split(|character: char| character.is_whitespace() || character.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn shorten(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    fn reason(code: i32, message: &str, data: Value) -> String {
        agent_error_reason(&acp::Error::new(code, message).data(data))
    }

    #[test]
    fn a_reason_that_repeats_the_message_is_shown_once() {
        assert_eq!(
            reason(
                -32603,
                "Rate limit",
                json!("Rate limit reached; retry in 20s")
            ),
            "Rate limit reached; retry in 20s"
        );
    }

    #[test]
    fn generic_messages_are_left_out_whatever_their_case() {
        assert_eq!(
            reason(-32603, "internal error.", json!({"reason": "Quota spent"})),
            "Quota spent"
        );
    }

    #[test]
    fn long_text_is_cut() {
        let long = "x".repeat(4000);
        for data in [json!(long), json!({"unknown": long})] {
            let shown = reason(-32603, "Internal error", data);
            assert!(shown.ends_with('…'), "{shown}");
            assert!(shown.chars().count() < 1100, "{shown}");
        }
    }

    #[test]
    fn escape_sequences_never_reach_the_terminal() {
        assert_eq!(
            reason(
                -32603,
                "Internal error",
                json!("\u{1b}]0;title\u{7}\u{1b}[1;31mred\u{1b}[0m \u{1b}Mtext\u{8}")
            ),
            "red text"
        );
    }

    #[test]
    fn an_empty_payload_counts_as_no_reason() {
        for data in [json!(null), json!({}), json!([]), json!(" ")] {
            assert_eq!(
                reason(-32603, "Internal error", data),
                "the agent gave no reason (error -32603)"
            );
        }
    }

    #[test]
    fn a_local_failure_keeps_its_text_beside_the_sign_in_suggestion() {
        let agent = AcpAgentConfig {
            auth_hint: "run: example login".to_string(),
            ..crate::registry::get_agent_config("claude-code").expect("built-in agent")
        };
        assert_eq!(
            failure_message(
                &anyhow::anyhow!("agent exited (exit code 1): Error: not authenticated"),
                &agent
            ),
            "agent exited (exit code 1): Error: not authenticated. \
             If this is a sign-in problem: run: example login"
        );
        let already_said = "Error: not authenticated - run: example login";
        assert_eq!(
            failure_message(&anyhow::anyhow!(already_said), &agent),
            already_said
        );
    }
}
