//! Which lifecycle hooks a reduction step asks for.
//!
//! Only user and goal-continuation turns run turn hooks. Loading, compaction
//! and updates outside a prompt run none, and neither does a turn the user is
//! cancelling until it ends.
//!
//! - `pre_agent_response`: the first non-empty agent text of a turn.
//! - `pre_tool_call`: the first time the turn sees a tool call id, from a
//!   tool call, a tool call update, or a permission request. The agent may
//!   already be running the tool; the hook cannot stop it.
//! - `post_tool_call`: once per tool call that had `pre_tool_call`, when it
//!   is reported completed or failed. When the user cancels the turn, it runs
//!   as the turn ends: with the status the agent reported, or `cancelled`.

use super::super::lifecycle_hooks::HookEvent;
use super::super::lifecycle_hooks::HookRun;
use crate::normalized::session_runtime::ActiveRequestState;
use crate::normalized::session_runtime::HookedTool;
use crate::normalized::session_runtime::QueuedPromptKind;
use nori_protocol::acp::v1 as acp;

fn runs_turn_hooks(active: &ActiveRequestState) -> bool {
    active
        .prompt
        .as_ref()
        .is_some_and(|prompt| match prompt.kind {
            QueuedPromptKind::User | QueuedPromptKind::GoalContinuation => true,
            QueuedPromptKind::Compact | QueuedPromptKind::NativeCompact => false,
        })
}

pub(super) fn agent_text(
    active: &mut ActiveRequestState,
    cancelling: bool,
    chunk: &acp::ContentChunk,
) -> Vec<HookRun> {
    let acp::ContentBlock::Text(text) = &chunk.content else {
        return Vec::new();
    };
    if cancelling
        || !runs_turn_hooks(active)
        || active.hooks.agent_response_started
        || text.text.is_empty()
    {
        return Vec::new();
    }
    active.hooks.agent_response_started = true;
    vec![HookRun {
        event: HookEvent::PreAgentResponse,
        env: Vec::new(),
    }]
}

pub(super) fn tool_call(
    active: &mut ActiveRequestState,
    cancelling: bool,
    call: &acp::ToolCall,
) -> Vec<HookRun> {
    let mut fields = acp::ToolCallUpdateFields::new()
        .title(call.title.clone())
        .kind(call.kind)
        .status(call.status);
    fields.raw_input = call.raw_input.clone();
    fields.raw_output = call.raw_output.clone();
    tool_update(active, cancelling, &call.tool_call_id.to_string(), &fields)
}

pub(super) fn tool_update(
    active: &mut ActiveRequestState,
    cancelling: bool,
    call_id: &str,
    fields: &acp::ToolCallUpdateFields,
) -> Vec<HookRun> {
    if !runs_turn_hooks(active) {
        return Vec::new();
    }
    let tools = &mut active.hooks.tools;
    let (index, first_seen) = match tools.iter().position(|tool| tool.call_id == call_id) {
        Some(index) => (index, false),
        // A tool first seen while the turn is cancelling gets no hooks.
        None if cancelling => return Vec::new(),
        None => {
            tools.push(HookedTool {
                call_id: call_id.to_string(),
                title: String::new(),
                kind: acp::ToolKind::default(),
                raw_input: None,
                raw_output: None,
                status: None,
                finished: false,
            });
            (tools.len() - 1, true)
        }
    };
    let tool = &mut tools[index];
    if let Some(title) = &fields.title {
        tool.title.clone_from(title);
    }
    if let Some(kind) = fields.kind {
        tool.kind = kind;
    }
    if let Some(raw_input) = &fields.raw_input {
        tool.raw_input = Some(raw_input.clone());
    }
    if let Some(raw_output) = &fields.raw_output {
        tool.raw_output = Some(raw_output.clone());
    }
    if tool.status.is_none() {
        tool.status = match fields.status {
            Some(acp::ToolCallStatus::Completed) => Some("completed"),
            Some(acp::ToolCallStatus::Failed) => Some("failed"),
            Some(acp::ToolCallStatus::Pending | acp::ToolCallStatus::InProgress) | None => None,
            Some(_) => None,
        };
    }

    let mut runs = Vec::new();
    if cancelling {
        return runs;
    }
    if first_seen {
        runs.push(run(HookEvent::PreToolCall, tool, None));
    }
    if let Some(status) = tool.status
        && !tool.finished
    {
        tool.finished = true;
        runs.push(run(HookEvent::PostToolCall, tool, Some(status)));
    }
    runs
}

/// The end of a turn the user cancelled: `post_tool_call` for each tool that
/// had `pre_tool_call` but not yet `post_tool_call`.
pub(super) fn cancelled_turn_ended(active: &mut ActiveRequestState) -> Vec<HookRun> {
    if !runs_turn_hooks(active) {
        return Vec::new();
    }
    active
        .hooks
        .tools
        .iter_mut()
        .filter(|tool| !tool.finished)
        .map(|tool| {
            tool.finished = true;
            let status = tool.status.unwrap_or("cancelled");
            run(HookEvent::PostToolCall, tool, Some(status))
        })
        .collect()
}

fn run(event: HookEvent, tool: &HookedTool, status: Option<&str>) -> HookRun {
    let json = |value: &serde_json::Value| value.to_string();
    let kind = serde_json::to_value(tool.kind)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string));
    let mut env = vec![
        ("NORI_HOOK_TOOL_CALL_ID", Some(tool.call_id.clone())),
        ("NORI_HOOK_TOOL_NAME", Some(tool.title.clone())),
        ("NORI_HOOK_TOOL_KIND", kind),
        ("NORI_HOOK_TOOL_ARGS", tool.raw_input.as_ref().map(json)),
    ];
    if let Some(status) = status {
        env.push(("NORI_HOOK_TOOL_STATUS", Some(status.to_string())));
        env.push(("NORI_HOOK_TOOL_OUTPUT", tool.raw_output.as_ref().map(json)));
    }
    HookRun {
        event,
        env: env
            .into_iter()
            .filter_map(|(key, value)| {
                value
                    .filter(|value| !value.is_empty())
                    .map(|value| (key.to_string(), value))
            })
            .collect(),
    }
}
