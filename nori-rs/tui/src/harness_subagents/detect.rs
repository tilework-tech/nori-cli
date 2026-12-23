//! Recognizes harness-managed subagents in ACP tool calls.
//!
//! Each shape below is a structured field set that one adapter writes for its
//! own subagents. Titles and transcript text are never read for detection.
//! A tool call that matches no shape is not a subagent signal.
//!
//! | Adapter | Shape |
//! |---|---|
//! | `claude-agent-acp` | `_meta.claudeCode.toolName` is `Agent` or `Task` (launch); `_meta.claudeCode.parentToolUseId` (child activity) |
//! | `codex-acp`, subagent activity | `rawInput.{agentThreadId, agentPath, activityKind}` |
//! | `codex-acp`, collaboration call | `rawInput.{senderThreadId, receiverThreadIds, agentsStates}` |
//! | `opencode` 1.x `task` | `kind: think` with `rawInput.subagent_type` |
//! | `opencode` 2.x `subagent` | `kind: think` with `rawOutput.metadata.{sessionID, status: "running"}` (launch); `_meta["opencode/child-session"].id` (child activity) |
//!
//! The fixtures in `tui/tests/fixtures/harness_subagents/` record each shape
//! and the adapter version it comes from.

use nori_protocol::acp::v1 as acp;
use serde_json::Value;

/// The outcome a subagent signal reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChildState {
    Working,
    Done,
    Failed,
    Cancelled,
}

/// What one tool call event says about harness subagents.
#[derive(Debug, PartialEq)]
pub(super) enum Signal {
    /// A subagent started or changed state.
    Child(ChildReport),
    /// Several subagents reported their states at once.
    Children(Vec<ChildReport>),
    /// A tool call that a subagent made, attributed to it.
    Activity {
        child: String,
        title: String,
        /// The activity is new or still running, so its subagent is working.
        live: bool,
        /// Shown as the task when the subagent is first seen here.
        child_title: Option<String>,
    },
    None,
}

#[derive(Debug, PartialEq)]
pub(super) struct ChildReport {
    pub(super) key: String,
    pub(super) label: Option<String>,
    pub(super) task: Option<String>,
    pub(super) state: ChildState,
}

/// What the event being classified said, as opposed to the merged call.
#[derive(Debug, Clone, Copy)]
pub(super) struct Event {
    /// The `tool_call` event that announced the call.
    pub(super) created: bool,
    /// The event carried `rawInput`, so input-derived states are current.
    pub(super) fresh_input: bool,
    /// The call is new or still running.
    pub(super) live: bool,
}

/// Classifies `call`, the merged state of one tool call, after `event`.
/// `remembered_parent` is the subagent an earlier event attributed it to.
pub(super) fn classify(
    call: &acp::ToolCall,
    event: Event,
    remembered_parent: Option<&str>,
) -> Signal {
    let live = event.live;
    let meta = call.meta.as_ref();
    if let Some(claude) = meta.and_then(|meta| meta.get("claudeCode")) {
        return classify_claude(call, claude, remembered_parent, live);
    }
    if let Some(child) = meta.and_then(|meta| meta.get("opencode/child-session"))
        && let Some(id) = child.get("id").and_then(Value::as_str)
    {
        let child_title = child.get("title").and_then(Value::as_str);
        let title = child_title
            .and_then(|prefix| call.title.strip_prefix(prefix))
            .and_then(|rest| rest.strip_prefix(": "))
            .unwrap_or(&call.title);
        return Signal::Activity {
            child: id.to_string(),
            title: title.to_string(),
            live,
            child_title: child_title.map(str::to_string),
        };
    }
    let input = call.raw_input.as_ref();
    if let Some(signal) = input.and_then(|input| classify_codex(input, event)) {
        return signal;
    }
    if call.kind == acp::ToolKind::Think {
        return classify_opencode(call);
    }
    Signal::None
}

fn classify_claude(
    call: &acp::ToolCall,
    claude: &Value,
    remembered_parent: Option<&str>,
    live: bool,
) -> Signal {
    let tool_name = claude.get("toolName").and_then(Value::as_str);
    if matches!(tool_name, Some("Agent" | "Task")) {
        let input = call.raw_input.as_ref();
        let description = input
            .and_then(|input| input.get("description"))
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        let state = match call.status {
            acp::ToolCallStatus::Pending | acp::ToolCallStatus::InProgress => ChildState::Working,
            acp::ToolCallStatus::Completed => ChildState::Done,
            acp::ToolCallStatus::Failed => {
                match claude.get("nonExecutionKind").and_then(Value::as_str) {
                    Some("interrupted" | "cancelled") => ChildState::Cancelled,
                    Some(_) | None => ChildState::Failed,
                }
            }
            _ => ChildState::Working,
        };
        return Signal::Child(ChildReport {
            key: call.tool_call_id.to_string(),
            label: string_field(input, "subagent_type"),
            task: description,
            state,
        });
    }
    let parent = claude
        .get("parentToolUseId")
        .and_then(Value::as_str)
        .or(remembered_parent);
    match parent {
        Some(parent) => Signal::Activity {
            child: parent.to_string(),
            title: call.title.clone(),
            live,
            child_title: None,
        },
        None => Signal::None,
    }
}

fn classify_codex(input: &Value, event: Event) -> Option<Signal> {
    if let (Some(thread), Some(path), Some(kind)) = (
        input.get("agentThreadId").and_then(Value::as_str),
        input.get("agentPath").and_then(Value::as_str),
        input.get("activityKind").and_then(Value::as_str),
    ) {
        let state = match kind {
            "started" | "interacted" => ChildState::Working,
            "completed" => ChildState::Done,
            "interrupted" => ChildState::Cancelled,
            _ => return Some(Signal::None),
        };
        // Each activity is its own tool call; later updates to it repeat the
        // same activity and must not undo a newer one.
        if !event.created {
            return Some(Signal::None);
        }
        let name = path.rsplit('/').find(|segment| !segment.is_empty());
        return Some(Signal::Child(ChildReport {
            key: thread.to_string(),
            label: name.map(str::to_string),
            task: None,
            state,
        }));
    }
    let states = input.get("agentsStates").and_then(Value::as_object)?;
    let receivers = input.get("receiverThreadIds").and_then(Value::as_array)?;
    input.get("senderThreadId").and_then(Value::as_str)?;
    // States come from the input; an event without input repeats stale ones.
    if !event.fresh_input {
        return Some(Signal::None);
    }
    let prompt = string_field(Some(input), "prompt");
    let reports = states
        .iter()
        .filter_map(|(thread, state)| {
            let state = match state.get("status").and_then(Value::as_str)? {
                "pendingInit" | "running" => ChildState::Working,
                "completed" => ChildState::Done,
                "errored" => ChildState::Failed,
                "interrupted" | "shutdown" => ChildState::Cancelled,
                _ => return None,
            };
            let addressed = receivers
                .iter()
                .any(|receiver| receiver.as_str() == Some(thread.as_str()));
            Some(ChildReport {
                key: thread.clone(),
                label: None,
                task: prompt.clone().filter(|_| addressed),
                state,
            })
        })
        .collect();
    Some(Signal::Children(reports))
}

fn classify_opencode(call: &acp::ToolCall) -> Signal {
    let input = call.raw_input.as_ref();
    let task = string_field(input, "description");
    if let Some(subagent_type) = string_field(input, "subagent_type") {
        let state = match call.status {
            acp::ToolCallStatus::Completed => ChildState::Done,
            acp::ToolCallStatus::Failed => ChildState::Failed,
            _ => ChildState::Working,
        };
        return Signal::Child(ChildReport {
            key: call.tool_call_id.to_string(),
            label: Some(subagent_type),
            task,
            state,
        });
    }
    let metadata = call
        .raw_output
        .as_ref()
        .and_then(|output| output.get("metadata"));
    if let Some(session) = string_field(metadata, "sessionID")
        && string_field(metadata, "status").as_deref() == Some("running")
    {
        return Signal::Child(ChildReport {
            key: session,
            label: string_field(input, "agent"),
            task,
            state: ChildState::Working,
        });
    }
    Signal::None
}

fn string_field(value: Option<&Value>, key: &str) -> Option<String> {
    value?
        .get(key)?
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}
