use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;

use nori_protocol::acp::v1 as acp;
use serde::Deserialize;
use serde::Serialize;

use super::AgentCommandInfo;
use super::PlanSnapshot;
use super::ToolSnapshot;

// ---------------------------------------------------------------------------
// Session phase
// ---------------------------------------------------------------------------

/// The phase of the ACP session. This is the single source of truth for
/// whether a prompt is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionPhase {
    /// No ACP request currently owns streamed content.
    Idle,
    /// `session/load` owns replay content until its response arrives.
    Loading { request_id: acp::RequestId },
    /// `session/prompt` owns turn content until its response arrives.
    /// `cancelling` means `session/cancel` has been sent but the response
    /// has not yet arrived.
    Prompt {
        request_id: acp::RequestId,
        cancelling: bool,
    },
}

/// Flattened view of session phase for TUI consumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPhaseView {
    Idle,
    Loading,
    Prompt,
    Cancelling,
}

impl From<&SessionPhase> for SessionPhaseView {
    fn from(phase: &SessionPhase) -> Self {
        match phase {
            SessionPhase::Idle => Self::Idle,
            SessionPhase::Loading { .. } => Self::Loading,
            SessionPhase::Prompt {
                cancelling: true, ..
            } => Self::Cancelling,
            SessionPhase::Prompt {
                cancelling: false, ..
            } => Self::Prompt,
        }
    }
}

// ---------------------------------------------------------------------------
// Active request state
// ---------------------------------------------------------------------------

/// In-flight request state. Exists only while a `session/prompt` or
/// `session/load` is active. Cleared when the response arrives.
#[derive(Debug, Clone)]
pub struct ActiveRequestState {
    pub request_id: acp::RequestId,
    pub prompt: Option<QueuedPrompt>,
    pub open_agent_message: Option<OpenMessage>,
    pub open_thought_message: Option<OpenMessage>,
    pub open_user_message: Option<OpenMessage>,
    pub last_agent_message: Option<String>,
    /// Tool call IDs created during this request, in insertion order.
    pub tool_call_ids: Vec<String>,
    /// Permission request IDs pending for this request.
    pub pending_permission_requests: HashSet<String>,
    /// What this request's lifecycle hooks have been told so far.
    pub hooks: TurnHookState,
}

/// Per-request lifecycle hook progress: whether the answer has started and
/// the tool calls seen, merged across their updates.
#[derive(Debug, Clone, Default)]
pub struct TurnHookState {
    pub agent_response_started: bool,
    /// In the order they were first seen.
    pub tools: Vec<HookedTool>,
}

/// A tool call as its lifecycle hooks describe it.
#[derive(Debug, Clone)]
pub struct HookedTool {
    pub call_id: String,
    pub title: String,
    pub kind: acp::ToolKind,
    pub raw_input: Option<serde_json::Value>,
    pub raw_output: Option<serde_json::Value>,
    /// The first terminal status the agent reported: `completed` or `failed`.
    pub status: Option<&'static str>,
    /// `post_tool_call` has been asked for.
    pub finished: bool,
}

impl ActiveRequestState {
    pub fn new_loading(request_id: acp::RequestId) -> Self {
        Self {
            request_id,
            prompt: None,
            open_agent_message: None,
            open_thought_message: None,
            open_user_message: None,
            last_agent_message: None,
            tool_call_ids: Vec::new(),
            pending_permission_requests: HashSet::new(),
            hooks: TurnHookState::default(),
        }
    }

    pub fn new_prompt(request_id: acp::RequestId, prompt: QueuedPrompt) -> Self {
        Self {
            prompt: Some(prompt),
            ..Self::new_loading(request_id)
        }
    }
}

// ---------------------------------------------------------------------------
// Open message buffer
// ---------------------------------------------------------------------------

/// A message being assembled from chunks during an active request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenMessage {
    pub message_id: Option<String>,
    pub chunks: Vec<String>,
}

impl OpenMessage {
    pub fn new() -> Self {
        Self {
            message_id: None,
            chunks: Vec::new(),
        }
    }

    /// Concatenate all chunks into a single string.
    pub fn text(&self) -> String {
        self.chunks.concat()
    }
}

impl Default for OpenMessage {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Persisted session state
// ---------------------------------------------------------------------------

/// Long-lived session state that survives across request boundaries.
#[derive(Debug, Clone, Default)]
pub struct PersistedSessionState {
    pub transcript: Vec<TranscriptMessage>,
    pub plan: Option<PlanSnapshot>,
    pub tool_calls: HashMap<String, ToolSnapshot>,
    pub available_commands: Vec<AgentCommandInfo>,
    pub current_mode: Option<String>,
    pub config_options: Vec<acp::SessionConfigOption>,
    pub session_info: SessionInfoState,
    pub session_usage: Option<SessionUsageState>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionInfoState {
    pub title: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionUsageState {
    pub used_tokens: i64,
    pub total_tokens: i64,
    pub cost_display: Option<String>,
}

/// A finalized message in the transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptMessage {
    pub role: TranscriptRole,
    pub content: String,
}

/// Role of a transcript message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptRole {
    User,
    Agent,
    Thought,
}

// ---------------------------------------------------------------------------
// Outgoing queue
// ---------------------------------------------------------------------------

/// A user prompt waiting to be sent to ACP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuedPromptKind {
    User,
    Compact,
    /// A `/compact` forwarded to an agent that advertises a native `compact`
    /// slash command. Sent as an ordinary in-session turn: no summarize-and-swap
    /// and no summary re-injection.
    NativeCompact,
    GoalContinuation,
}

/// A user prompt waiting to be sent to ACP.
#[derive(Debug, Clone, PartialEq)]
pub struct QueuedPrompt {
    /// A follow-up remains scoped to the session that owned its expected turn.
    pub target_session: Option<acp::SessionId>,
    pub event_id: String,
    pub kind: QueuedPromptKind,
    pub text: String,
    /// Prompt-level ACP metadata forwarded to the downstream agent.
    pub prompt_meta: Option<acp::Meta>,
    /// Exact caller-supplied ACP content, before Nori prepends private context.
    pub original_content: Vec<acp::ContentBlock>,
    /// Content sent to the downstream agent, including any Nori context.
    pub content: Vec<acp::ContentBlock>,
    pub display_text: Option<String>,
    /// `Some` only for a prompt the local user typed, which may be taken back
    /// into the composer before it is sent. Holds the one-shot context the
    /// prompt consumed when it was queued, so a reclaim can return it.
    pub reclaim: Option<Box<ReclaimRestore>>,
    /// The user's `!` commands this prompt tells the agent about. They go
    /// with the next prompt if this one never reaches the agent.
    pub(crate) shell_output: Option<crate::user_shell::agent_context::Delivery>,
}

/// One-shot backend context a queued prompt consumed at submission.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReclaimRestore {
    /// Hook context that was already pending before this prompt's own
    /// `pre_user_prompt` hooks ran (their output is regenerated on resubmit).
    pub hook_context: Option<String>,
    pub compact_summary: Option<String>,
}

// ---------------------------------------------------------------------------
// Session runtime
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SteerFence {
    Open,
    AwaitingReply,
    DrainAfterReply,
}

/// The single runtime object per ACP session. Everything else is derived
/// from this.
#[derive(Debug, Clone)]
pub struct SessionRuntime {
    pub phase: SessionPhase,
    pub steer_fence: SteerFence,
    pub persisted: PersistedSessionState,
    pub active: Option<ActiveRequestState>,
    pub queue: VecDeque<QueuedPrompt>,
    /// Set when a turn ended without completing while prompts were queued;
    /// the queue then waits for an explicit resume.
    pub queue_pause: Option<nori_protocol::QueuePause>,
    /// Tracks whether we have already emitted the "no active local request"
    /// warning since the last time a request became active. Reset on each new
    /// prompt/load start so a later unowned burst can warn again.
    pub orphan_update_warning_emitted: bool,
    /// Whether Nori lifecycle metadata bounds activity owned by another
    /// frontend. This never claims the local ACP request slot.
    pub observer_turn_active: bool,
}

impl SessionRuntime {
    pub fn new() -> Self {
        Self {
            phase: SessionPhase::Idle,
            steer_fence: SteerFence::Open,
            persisted: PersistedSessionState::default(),
            active: None,
            queue: VecDeque::new(),
            queue_pause: None,
            orphan_update_warning_emitted: false,
            observer_turn_active: false,
        }
    }

    /// Flattened view of the current phase.
    pub fn phase_view(&self) -> SessionPhaseView {
        SessionPhaseView::from(&self.phase)
    }
}

impl Default for SessionRuntime {
    fn default() -> Self {
        Self::new()
    }
}
