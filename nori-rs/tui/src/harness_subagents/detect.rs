//! Recognizes harness-managed subagents in ACP session updates.
//!
//! Each shape below is a structured field set that one adapter writes for its
//! own subagents. Titles and transcript text are never read for detection.
//! An update that matches no shape is not a subagent signal.
//!
//! | Adapter | Shape |
//! |---|---|
//! | `claude-agent-acp` | `_meta.claudeCode.toolName` is `Agent` or `Task` (launch); `_meta.claudeCode.parentToolUseId` (child tool calls, message chunks, thought chunks); a child's `SubagentHandback` call (its end in hand-back mode) |
//! | `codex-acp`, subagent activity | `rawInput.{agentThreadId, agentPath, activityKind}` |
//! | `codex-acp`, collaboration call | `rawInput.{senderThreadId, receiverThreadIds, agentsStates}` |
//! | `opencode` 1.x `task` | `kind: think` with `rawInput.subagent_type` |
//! | `opencode` 2.x `subagent` | `kind: think` with `rawOutput.metadata.{sessionID, status: "running"}` (launch); `_meta["opencode/child-session"].id` (child tool calls, message chunks, thought chunks) |
//! | `agy` (`invoke_subagent`) | `kind: other` with `rawInput.{TypeName, Prompt}` (and optional `Role`); `"completed"` means launched, never finished |
//!
//! The fixtures in `tui/tests/fixtures/harness_subagents/` record each shape
//! and the adapter version it comes from.
//!
//! A Claude Agent/Task call that completes with an async-launch
//! acknowledgement started a background subagent; it is not finished. The
//! acknowledgement is recognized by the PostToolUse hook's
//! `_meta.claudeCode.toolResponse.status: "async_launched"` (or `isAsync`),
//! which usually arrives just after the result, or by the result text opening
//! with `Async agent launched`, the prefix `claude-agent-acp` itself matches
//! when it replays history. Such a subagent ends with its `SubagentHandback`
//! call or, failing that, when the parent turn that launched it ends: the
//! adapter holds that turn open until the subagents it launched settle.

use nori_protocol::acp::v1 as acp;
use serde_json::Value;

/// The outcome a subagent signal reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChildState {
    Working,
    /// Started by a harness that never reports how or when it ends.
    Launched,
    Done,
    Failed,
    Cancelled,
    /// Ended without any report of its outcome.
    Unreported,
}

impl ChildState {
    pub(crate) fn is_terminal(self) -> bool {
        match self {
            Self::Working | Self::Launched => false,
            Self::Done | Self::Failed | Self::Cancelled | Self::Unreported => true,
        }
    }
}

/// What one session update says about harness subagents.
#[derive(Debug, PartialEq)]
pub(super) enum Signal {
    /// A subagent started or changed state.
    Child(ChildReport),
    /// Several subagents reported their states at once.
    Children(Vec<ChildReport>),
    /// A subagent's `SubagentHandback` call. A delivered hand-back ends the
    /// subagent with `report`.
    Handback {
        child: String,
        delivered: bool,
        failed: bool,
        report: Option<String>,
    },
    /// A tool call or streamed chunk that a subagent made, attributed to it.
    Activity {
        child: String,
        title: String,
        /// The activity is new or still running, so its subagent is working.
        live: bool,
        /// Shown as the task when the subagent is first seen here.
        child_title: Option<String>,
        /// Whether this activity came from a streamed message delta (appendable
        /// within a single line) rather than a whole-line replacement.
        append_chunk: bool,
    },
    None,
}

#[derive(Debug, PartialEq)]
pub(super) struct ChildReport {
    pub(super) key: String,
    pub(super) label: Option<String>,
    pub(super) task: Option<String>,
    pub(super) state: ChildState,
    /// Explicitly launched to run in the background across parent turns.
    pub(super) background: bool,
    /// Ends at the latest when the parent turn that launched it ends.
    pub(super) settles_with_turn: bool,
    /// Final reply or error text carried by a terminal event.
    pub(super) reply: Option<String>,
}

/// What the event being classified said, as opposed to the merged call.
#[derive(Debug, Clone, Copy)]
pub(super) struct Event<'a> {
    /// The `tool_call` event that announced the call.
    pub(super) created: bool,
    /// The event carried `rawInput`, so input-derived states are current.
    pub(super) fresh_input: bool,
    /// The call is new or still running.
    pub(super) live: bool,
    /// Content blocks carried on this specific event (never retained in `calls`).
    pub(super) content: Option<&'a [acp::ToolCallContent]>,
    /// Raw output carried on this specific event (never retained in `calls`).
    pub(super) raw_output: Option<&'a Value>,
}

/// Classifies `call`, the merged state of one tool call, after `event`.
/// `remembered_parent` is the subagent an earlier event attributed it to.
pub(super) fn classify(
    call: &acp::ToolCall,
    event: Event<'_>,
    remembered_parent: Option<&str>,
) -> Signal {
    let live = event.live;
    let meta = call.meta.as_ref();
    if let Some(claude) = meta.and_then(|meta| meta.get("claudeCode")) {
        return classify_claude(call, claude, remembered_parent, event);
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
            append_chunk: false,
        };
    }
    let input = call.raw_input.as_ref();
    if let Some(signal) = input.and_then(|input| classify_codex(input, event)) {
        return signal;
    }
    if call.kind == acp::ToolKind::Think {
        return classify_opencode(call, event);
    }
    if call.kind == acp::ToolKind::Other
        && let Some(signal) = input.and_then(|input| classify_agy(call, input))
    {
        return signal;
    }
    Signal::None
}

/// Classifies a child-attributed message or thought chunk (`AgentMessageChunk`
/// or `AgentThoughtChunk`) for the live ticker.
pub(super) fn classify_chunk(chunk: &acp::ContentChunk, is_thought: bool) -> Signal {
    let Some(meta) = chunk.meta.as_ref() else {
        return Signal::None;
    };
    let (child, child_title) = if let Some(parent) = meta
        .get("claudeCode")
        .and_then(|claude| claude.get("parentToolUseId"))
        .and_then(Value::as_str)
    {
        (parent.to_string(), None)
    } else if let Some(oc) = meta.get("opencode/child-session")
        && let Some(id) = oc.get("id").and_then(Value::as_str)
    {
        let title = oc
            .get("title")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .map(str::to_string);
        (id.to_string(), title)
    } else {
        return Signal::None;
    };

    if is_thought {
        return Signal::Activity {
            child,
            title: "thinking…".to_string(),
            live: true,
            child_title,
            append_chunk: false,
        };
    }
    let text = match &chunk.content {
        acp::ContentBlock::Text(text) => text.text.as_str(),
        _ => "",
    };
    if text.trim().is_empty() {
        return Signal::None;
    }
    Signal::Activity {
        child,
        title: text.to_string(),
        live: true,
        child_title,
        append_chunk: true,
    }
}

fn classify_claude(
    call: &acp::ToolCall,
    claude: &Value,
    remembered_parent: Option<&str>,
    event: Event<'_>,
) -> Signal {
    let tool_name = claude.get("toolName").and_then(Value::as_str);
    if matches!(tool_name, Some("Agent" | "Task")) {
        let input = call.raw_input.as_ref();
        let description = string_field(input, "description");
        let tool_response = claude.get("toolResponse");
        let async_launched = string_field(tool_response, "status").as_deref()
            == Some("async_launched")
            || bool_field(tool_response, "isAsync")
            || (call.status == acp::ToolCallStatus::Completed
                && extract_reply(event.content, None)
                    .is_some_and(|text| text.starts_with("Async agent launched")));
        let background = bool_field(input, "run_in_background") || async_launched;
        let state = match call.status {
            acp::ToolCallStatus::Pending | acp::ToolCallStatus::InProgress => ChildState::Working,
            acp::ToolCallStatus::Completed => {
                if background {
                    ChildState::Working
                } else {
                    ChildState::Done
                }
            }
            acp::ToolCallStatus::Failed => {
                match claude.get("nonExecutionKind").and_then(Value::as_str) {
                    Some("interrupted" | "cancelled") => ChildState::Cancelled,
                    Some(_) | None => ChildState::Failed,
                }
            }
            _ => ChildState::Working,
        };
        let reply = state
            .is_terminal()
            .then(|| extract_reply(event.content, event.raw_output))
            .flatten();
        return Signal::Child(ChildReport {
            key: call.tool_call_id.to_string(),
            label: string_field(input, "subagent_type"),
            task: description,
            state,
            background,
            settles_with_turn: background,
            reply,
        });
    }
    let parent = claude
        .get("parentToolUseId")
        .and_then(Value::as_str)
        .or(remembered_parent);
    if tool_name == Some("SubagentHandback")
        && let Some(parent) = parent
    {
        return Signal::Handback {
            child: parent.to_string(),
            delivered: call.status == acp::ToolCallStatus::Completed,
            failed: call.status == acp::ToolCallStatus::Failed,
            report: string_field(call.raw_input.as_ref(), "message"),
        };
    }
    match parent {
        Some(parent) => Signal::Activity {
            child: parent.to_string(),
            title: call.title.clone(),
            live: event.live,
            child_title: None,
            append_chunk: false,
        },
        None => Signal::None,
    }
}

fn classify_codex(input: &Value, event: Event<'_>) -> Option<Signal> {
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
        let reply = state
            .is_terminal()
            .then(|| extract_reply(event.content, event.raw_output))
            .flatten();
        return Some(Signal::Child(ChildReport {
            key: thread.to_string(),
            label: name.map(str::to_string),
            task: None,
            state,
            background: false,
            settles_with_turn: false,
            reply,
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
        .filter_map(|(thread, entry)| {
            let state = match entry.get("status").and_then(Value::as_str)? {
                "pendingInit" | "running" => ChildState::Working,
                "completed" => ChildState::Done,
                "errored" => ChildState::Failed,
                "interrupted" | "shutdown" => ChildState::Cancelled,
                _ => return None,
            };
            let addressed = receivers
                .iter()
                .any(|receiver| receiver.as_str() == Some(thread.as_str()));
            let reply = state
                .is_terminal()
                .then(|| string_field(Some(entry), "message"))
                .flatten();
            Some(ChildReport {
                key: thread.clone(),
                label: None,
                task: prompt.clone().filter(|_| addressed),
                state,
                background: false,
                settles_with_turn: false,
                reply,
            })
        })
        .collect();
    Some(Signal::Children(reports))
}

fn classify_opencode(call: &acp::ToolCall, event: Event<'_>) -> Signal {
    let input = call.raw_input.as_ref();
    let task = string_field(input, "description");
    let metadata = call
        .raw_output
        .as_ref()
        .and_then(|output| output.get("metadata"));
    if let Some(subagent_type) = string_field(input, "subagent_type") {
        let background = bool_field(input, "background") || bool_field(metadata, "background");
        let state = match call.status {
            acp::ToolCallStatus::Completed => {
                if background {
                    ChildState::Working
                } else {
                    ChildState::Done
                }
            }
            acp::ToolCallStatus::Failed => ChildState::Failed,
            _ => ChildState::Working,
        };
        let reply = state
            .is_terminal()
            .then(|| {
                extract_reply(event.content, event.raw_output)
                    .map(|text| strip_opencode_task_result(&text))
            })
            .flatten()
            .filter(|text| !text.is_empty());
        return Signal::Child(ChildReport {
            key: call.tool_call_id.to_string(),
            label: Some(subagent_type),
            task,
            state,
            background,
            settles_with_turn: false,
            reply,
        });
    }
    if let Some(session) = string_field(metadata, "sessionID")
        && string_field(metadata, "status").as_deref() == Some("running")
    {
        return Signal::Child(ChildReport {
            key: session,
            label: string_field(input, "agent"),
            task,
            state: ChildState::Working,
            background: true,
            settles_with_turn: false,
            reply: None,
        });
    }
    Signal::None
}

/// Antigravity (`agy acp`) emits `invoke_subagent` with `kind: other` and
/// structured `rawInput.{TypeName, Prompt}` (plus optional `Role`). Its
/// `"completed"` update arrives ~20 ms after launch with no output and means
/// "launched", never "finished".
fn classify_agy(call: &acp::ToolCall, input: &Value) -> Option<Signal> {
    let type_name = string_field(Some(input), "TypeName")?;
    let prompt = string_field(Some(input), "Prompt")?;
    let role = string_field(Some(input), "Role");
    let task = role.or_else(|| {
        prompt
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_string)
    });
    let state = match call.status {
        acp::ToolCallStatus::Failed => ChildState::Failed,
        _ => ChildState::Launched,
    };
    Some(Signal::Child(ChildReport {
        key: call.tool_call_id.to_string(),
        label: Some(type_name),
        task,
        state,
        background: false,
        settles_with_turn: false,
        reply: None,
    }))
}

fn string_field(value: Option<&Value>, key: &str) -> Option<String> {
    value?
        .get(key)?
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn bool_field(value: Option<&Value>, key: &str) -> bool {
    value
        .and_then(|value| value.get(key))
        .and_then(Value::as_bool)
        == Some(true)
}

fn extract_reply(
    content: Option<&[acp::ToolCallContent]>,
    raw_output: Option<&Value>,
) -> Option<String> {
    if let Some(blocks) = content {
        let joined: Vec<&str> = blocks
            .iter()
            .filter_map(|block| match block {
                acp::ToolCallContent::Content(item) => match &item.content {
                    acp::ContentBlock::Text(text) if !text.text.trim().is_empty() => {
                        Some(text.text.as_str())
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        if !joined.is_empty() {
            return Some(joined.join("\n").trim().to_string());
        }
    }
    let output = raw_output?;
    if let Some(text) = output.as_str().filter(|t| !t.trim().is_empty()) {
        return Some(text.trim().to_string());
    }
    if let Some(array) = output.as_array() {
        let joined: Vec<&str> = array
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .filter(|t| !t.trim().is_empty())
            .collect();
        if !joined.is_empty() {
            return Some(joined.join("\n").trim().to_string());
        }
    }
    for key in ["output", "error", "message"] {
        if let Some(text) = string_field(Some(output), key)
            && !text.trim().is_empty()
        {
            return Some(text.trim().to_string());
        }
    }
    None
}

fn strip_opencode_task_result(text: &str) -> String {
    if let Some(start) = text.find("<task_result>")
        && let Some(end) = text[start + "<task_result>".len()..].find("</task_result>")
    {
        let inner = &text[start + "<task_result>".len()..start + "<task_result>".len() + end];
        return inner.trim().to_string();
    }
    text.trim().to_string()
}
