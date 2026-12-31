//! Failed Antigravity turns.
//!
//! `agy` reports a failed turn as a reply: it sends the error as the last
//! message chunk and answers the prompt with `end_turn`. It also records the
//! failure, with its HTTP status, as an error step in the conversation's
//! database, before it sends the chunk. [`TurnErrors`] sits between `agy` and
//! its client. When a turn ends on such a step, it drops the chunk and answers
//! the prompt with a JSON-RPC error that carries the recorded fields.
//!
//! The text of a chunk is never read. If the database cannot be read, the
//! client sees the reply as `agy` sent it.
//!
//! The database is private to `agy`. Its shape here is that of 1.5.13 to 1.6.6;
//! `tests/antigravity_live.rs` checks it against an installed `agy`.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use prost::Message;
use rusqlite::Connection;
use rusqlite::OpenFlags;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

use crate::registry::AgentKind;

/// Key in `error.data` for what the model provider said, as fields. See
/// `docs/acp-extensions.md` in the monorepo.
pub const MODEL_PROVIDER_ERROR: &str = "nori/modelProviderError";

const CONVERSATIONS: &str = ".gemini/antigravity-cli/conversations";

/// The last step, with its payload only when it is an error message (type 17).
const LAST_STEP: &str = "SELECT idx, CASE step_type WHEN 17 THEN step_payload END \
     FROM steps ORDER BY idx DESC LIMIT 1";

/// The parts of `agy`'s step payload read here.
#[derive(Clone, PartialEq, Message)]
struct Step {
    #[prost(message, optional, tag = "24")]
    error_message: Option<ErrorMessage>,
}

#[derive(Clone, PartialEq, Message)]
struct ErrorMessage {
    #[prost(message, optional, tag = "3")]
    error: Option<ErrorDetails>,
}

/// `CortexErrorDetails` in `agy`.
#[derive(Clone, PartialEq, Message)]
struct ErrorDetails {
    #[prost(string, tag = "2")]
    short_error: String,
    /// The body of Google's response. Not recorded for an API key.
    #[prost(string, tag = "5")]
    response_body: String,
    /// Google's HTTP status, or a gRPC code for a failure inside `agy`.
    #[prost(int64, tag = "7")]
    error_code: i64,
    /// `google.rpc` details, each as JSON.
    #[prost(string, repeated, tag = "10")]
    rpc_details: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelProviderError {
    #[serde(skip_serializing_if = "Option::is_none")]
    http_status: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    no_models: bool,
}

struct Turn {
    /// The last step before the prompt. A failure has a later one.
    before: Option<i64>,
    /// The latest chunk, if it arrived after the turn's error step.
    held: Option<Value>,
}

struct Request {
    session: Option<String>,
    turn: Option<Turn>,
}

#[derive(Default)]
struct State {
    /// `session/*` requests `agy` has not answered, by request ID.
    requests: HashMap<Value, Request>,
    /// Whether `agy` last offered a session any models.
    has_models: HashMap<String, bool>,
}

/// Turns the failures one `agy` process reports as replies into errors.
pub struct TurnErrors {
    conversations: PathBuf,
    state: Mutex<State>,
}

impl TurnErrors {
    /// `None` for every agent but Antigravity. `home` is that of the agent's
    /// process.
    pub fn for_agent(agent: Option<AgentKind>, home: &Path) -> Option<Self> {
        (agent == Some(AgentKind::Gemini)).then(|| Self {
            conversations: home.join(CONVERSATIONS),
            state: Mutex::default(),
        })
    }

    /// Note a frame before it goes to the agent.
    pub fn sent(&self, frame: &Value) {
        let Some(method) = frame["method"]
            .as_str()
            .filter(|method| method.starts_with("session/") && !frame["id"].is_null())
        else {
            return;
        };
        let session = frame["params"]["sessionId"].as_str().map(str::to_owned);
        let turn = (method == "session/prompt").then(|| Turn {
            before: session
                .as_deref()
                .and_then(|session| self.last_step(session))
                .map(|(index, _)| index),
            held: None,
        });
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .requests
            .insert(frame["id"].clone(), Request { session, turn });
    }

    /// The frames to pass on, in order, for one the agent sent.
    pub fn received(&self, frame: Value) -> Vec<Value> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if frame["method"].is_null() {
            return self.answered(&mut state, frame);
        }
        if frame["method"] != "session/update" {
            return vec![frame];
        }
        let Some(session) = frame["params"]["sessionId"].as_str() else {
            return vec![frame];
        };
        let update = &frame["params"]["update"];
        let kind = update["sessionUpdate"].as_str();
        // Other updates, such as token usage, do not continue the reply.
        if !matches!(
            kind,
            Some(
                "agent_message_chunk"
                    | "agent_thought_chunk"
                    | "tool_call"
                    | "tool_call_update"
                    | "plan"
            )
        ) {
            if kind == Some("config_option_update") {
                state.note_models(session, &update["configOptions"]);
            }
            return vec![frame];
        }
        let Some(turn) = state
            .requests
            .values_mut()
            .filter(|request| request.session.as_deref() == Some(session))
            .find_map(|request| request.turn.as_mut())
        else {
            return vec![frame];
        };
        let released = turn.held.take();
        if kind == Some("agent_message_chunk") && self.failure(session, turn).is_some() {
            turn.held = Some(frame);
            released.into_iter().collect()
        } else {
            released.into_iter().chain([frame]).collect()
        }
    }

    fn answered(&self, state: &mut State, frame: Value) -> Vec<Value> {
        let Some(request) = state.requests.remove(&frame["id"]) else {
            return vec![frame];
        };
        let result = &frame["result"];
        let Some(session) = request.session.as_deref().or(result["sessionId"].as_str()) else {
            return vec![frame];
        };
        state.note_models(session, &result["configOptions"]);
        let Some(turn) = request.turn else {
            return vec![frame];
        };
        match self.failure(session, &turn) {
            Some(failure) if result["stopReason"] == "end_turn" => {
                let has_models = state.has_models.get(session).copied().unwrap_or(true);
                vec![json!({
                    "jsonrpc": "2.0",
                    "id": frame["id"],
                    "error": failure.into_json_rpc(has_models),
                })]
            }
            Some(_) | None => turn.held.into_iter().chain([frame]).collect(),
        }
    }

    /// The error the turn has now ended on, if it has.
    fn failure(&self, session: &str, turn: &Turn) -> Option<ErrorDetails> {
        let (index, payload) = self.last_step(session)?;
        if Some(index) <= turn.before {
            return None;
        }
        Step::decode(payload?.as_slice()).ok()?.error_message?.error
    }

    /// The index of the conversation's last step, and its payload if it is an
    /// error.
    fn last_step(&self, session: &str) -> Option<(i64, Option<Vec<u8>>)> {
        let database = Connection::open_with_flags(
            self.conversations.join(format!("{session}.db")),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()?;
        database.busy_timeout(Duration::from_millis(100)).ok()?;
        database
            .query_row(LAST_STEP, [], |row| Ok((row.get(0)?, row.get(1)?)))
            .ok()
    }
}

impl State {
    fn note_models(&mut self, session: &str, config_options: &Value) {
        if let Some(options) = config_options.as_array() {
            let has_models = options.iter().any(|option| option["category"] == "model");
            self.has_models.insert(session.to_owned(), has_models);
        }
    }
}

impl ErrorDetails {
    fn into_json_rpc(self, has_models: bool) -> Value {
        let body: Value = serde_json::from_str(&self.response_body).unwrap_or_default();
        let info = self
            .rpc_details
            .iter()
            .filter_map(|detail| serde_json::from_str::<Value>(detail).ok())
            .find(|detail| detail["@type"] == "type.googleapis.com/google.rpc.ErrorInfo")
            .unwrap_or_default();
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let http_status = (100..600)
            .contains(&self.error_code)
            .then_some(self.error_code);
        let no_models = !has_models && http_status.is_none();
        let message = if no_models {
            "Google returned no models. Check your sign-in and quota.".to_string()
        } else {
            text(&body["error"]["message"]).unwrap_or(self.short_error)
        };
        json!({
            // ACP's code for a missing sign-in, or else an internal error.
            "code": if http_status == Some(401) { -32000 } else { -32603 },
            "message": message,
            "data": {
                MODEL_PROVIDER_ERROR: ModelProviderError {
                    http_status,
                    reason: text(&info["reason"]),
                    no_models,
                },
            },
        })
    }
}
