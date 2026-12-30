use std::collections::HashMap;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
#[allow(unused_imports)]
use std::time::Duration;
use std::time::Instant;

use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use nori_config::NoriConfig as Config;
use nori_harness::ConversationId;
use rand::Rng;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Wrap;

use crate::app_event::AppEvent;
use crate::app_event_sender::AppEventSender;
use crate::bottom_pane::ApprovalRequest;
use crate::bottom_pane::BottomPane;
use crate::bottom_pane::BottomPaneParams;
use crate::bottom_pane::CancellationEvent;
use crate::bottom_pane::InputResult;
use crate::bottom_pane::SelectionAction;
use crate::bottom_pane::SelectionItem;
use crate::bottom_pane::SelectionViewParams;
use crate::bottom_pane::popup_consts::standard_popup_hint_line;
use crate::client_tool_cell::ClientToolCell;
use crate::clipboard_paste::paste_image_to_temp_png;
use crate::effective_cwd_tracker::EffectiveCwdTracker;
use crate::get_git_diff::get_git_diff;
use crate::history_cell;
use crate::history_cell::HistoryCell;
use crate::history_cell::PlainHistoryCell;
use crate::login_handler::AgentLoginSupport;
use crate::login_handler::LoginHandler;
use crate::render::Insets;
use crate::render::renderable::ColumnRenderable;
use crate::render::renderable::FlexRenderable;
use crate::render::renderable::Renderable;
use crate::render::renderable::RenderableExt;
use crate::render::renderable::RenderableItem;
use crate::session_stats::SessionStats;
use crate::slash_command::SlashCommand;
use crate::text_formatting::truncate_text;
use crate::tui::FrameRequester;
pub(crate) mod agent;
mod agent_status;
pub(crate) mod api_key;
pub(crate) use self::agent::HarnessHandle;
use self::agent::spawn_acp_agent_resume;
use self::agent::spawn_agent;

mod approvals;
mod constructors;
mod context;
mod context_host;
mod delegation;
pub(crate) use context::ContextSnapshot;
mod compact_host;
mod event_handlers;
mod external_cancel;
mod goal;
mod goal_host;
mod helpers;
mod host_agents;
mod host_config;
mod host_role;
pub(crate) use host_role::JOINED_COMMANDS;
mod history_host;
mod key_handling;
mod login;
mod new_session_folder;
mod notices;
mod pickers;
mod prompts_host;
mod queue_host;
mod queue_list;
mod queue_recall;
mod session_close;
mod session_config_mode;
mod shell_host;
mod skillsets_v2;
mod user_input;
mod worktree;
use crate::nori::session_header::CloudSessionInfo;
use crate::streaming::controller::StreamController;
use codex_common::approval_presets::ApprovalPreset;
#[cfg(target_os = "windows")]
use codex_common::approval_presets::builtin_approval_presets;

use crate::ui_types::PlanUpdate;
use codex_file_search::FileMatch;
use codex_login::AuthManager;
#[allow(unused_imports)]
use codex_login::CodexAuth;
use nori_config::AskForApproval;
use nori_config::SandboxPolicy;

const USER_SHELL_COMMAND_HELP_TITLE: &str = "Prefix a command with ! to run it locally";
const CLOUD_SHELL_COMMAND_HELP_TITLE: &str =
    "Prefix a command with ! to run it on the cloud machine";
const DEFAULT_PROJECT_DOC_FILENAME: &str = "AGENTS.md";
const USER_SHELL_COMMAND_HELP_HINT: &str =
    "Example: !ls. The agent sees the output with your next message; use !! to keep it private.";
/// Shown when an action needs the in-process session registry this terminal lacks.
pub(crate) const NEEDS_OWN_HOST_MESSAGE: &str =
    "This needs a session running in this terminal's own host.";

/// Common initialization parameters shared by all `ChatWidget` constructors.
pub(crate) struct ChatWidgetInit {
    pub(crate) config: Config,
    pub(crate) frame_requester: FrameRequester,
    pub(crate) app_event_tx: AppEventSender,
    pub(crate) initial_prompt: Option<String>,
    pub(crate) initial_images: Vec<PathBuf>,
    pub(crate) enhanced_keys_supported: bool,
    pub(crate) auth_manager: Arc<AuthManager>,
    pub(crate) vertical_footer: bool,
    pub(crate) footer_segment_config: nori_config::FooterSegmentConfig,
    pub(crate) footer_layout_config: nori_config::FooterLayoutConfig,
    /// Whether the top-level CLI launched the handroll-backed cloud mode.
    pub(crate) cloud_mode: bool,
    /// When true, build a sessionless widget. The app prepares the agent
    /// separately and later supplies that connection when a session activates.
    pub(crate) deferred_spawn: bool,
    /// Optional conversation context to inject into the first prompt.
    /// Used by `/fork` to pass prior conversation history to the new session.
    pub(crate) fork_context: Option<String>,
    /// A live initialized connection to consume instead of spawning one.
    pub(crate) prepared_agent: Option<nori_harness::runtime::PreparedAgent>,
    /// Emits one authenticated activity after this session's first prompt reaches ACP.
    pub(crate) analytics: Option<nori_installed::AnalyticsReporter>,
    /// The app's session registry; this widget's session starts through it.
    pub(crate) session_manager: Option<nori_harness::session_manager::SessionManager>,
    /// The time source for request answer grace periods.
    pub(crate) clock: crate::answer_guard::Clock,
}

/// Controls the pinned plan drawer visibility and display mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlanDrawerMode {
    /// Drawer is hidden; plan updates go to history cells.
    Off,
    /// Drawer shows a single-line progress summary.
    Collapsed,
    /// Drawer shows the full plan checklist.
    Expanded,
}

pub(crate) struct ChatWidget {
    app_event_tx: AppEventSender,
    bottom_pane: BottomPane,
    active_cell: Option<Box<dyn HistoryCell>>,
    active_user_message_id: Option<String>,
    /// The `messageId` of the answer being streamed; a new one finishes it.
    active_answer_message_id: Option<String>,
    config: Config,
    auth_manager: Arc<AuthManager>,
    initial_user_message: Option<UserMessage>,
    // Stream lifecycle controller
    stream_controller: Option<StreamController>,
    session_generation: crate::app_event::SessionGeneration,
    submitted_prompt: Option<crate::host_client::PromptInterrupt>,
    owned_prompt_request_id: Option<nori_protocol::acp::v1::RequestId>,
    proactive_turn_active: bool,
    external_turn: Option<nori_protocol::ExternalTurn>,
    unpaired_prompt_error_ids: HashSet<nori_protocol::acp::v1::RequestId>,
    /// Debug logging is on for the TUI.
    show_error_payloads: bool,
    /// The JSON of an agent error whose message has not been shown yet.
    held_error_payload: Option<String>,
    completed_client_tool_calls: HashSet<String>,
    /// `!` commands that have started and not yet finished.
    user_shell_runs: shell_host::UserShellRuns,
    client_event_normalizer: crate::presentation::ClientEventNormalizer,
    replay_source: Option<nori_protocol::ReplaySource>,
    replay_message: Option<ReplayMessage>,
    /// The exact text destined for history and its indicator-only summary source.
    pending_thought: history_cell::PendingThought,
    thought_status_text: String,
    // Current status header shown in the status indicator.
    current_status_header: String,
    // Previous status header to restore after a transient stream retry.
    conversation_id: Option<ConversationId>,
    // The parent conversation id after a branch-at-head fork, shown as the
    // `forked from:` row on the status card.
    forked_from: Option<ConversationId>,
    frame_requester: FrameRequester,
    // Whether to include the initial welcome banner on session configured
    show_welcome_banner: bool,
    // When resuming an existing session (selected via resume picker), avoid an
    // immediate redraw on SessionConfigured to prevent a gratuitous UI flicker.
    suppress_session_configured_redraw: bool,
    // Pending notification to show when unfocused on next Draw
    pending_notification: Option<Notification>,
    // Whether to add a final message separator after the last message
    needs_final_message_separator: bool,

    last_rendered_width: std::cell::Cell<Option<usize>>,
    // Current session rollout path (if known)
    current_rollout_path: Option<PathBuf>,
    // Buffers incomplete Execute ClientToolCells displaced from active_cell
    // by subsequent tool snapshots. Completions check here before discarding.
    pending_client_tool_cells: HashMap<String, ClientToolCell>,
    // Tracks the effective CWD based on tool call locations for footer updates.
    effective_cwd_tracker: EffectiveCwdTracker,
    // Whether SessionConfigured has been received for this widget.
    session_configured_received: bool,
    // Typed handle for the active harness session.
    harness_handle: Option<HarnessHandle>,
    session_manager: Option<nori_harness::session_manager::SessionManager>,
    /// This widget's session in the session manager. Follows branch-at-head
    /// forks, which move the agent process to the child conversation.
    managed_conversation_id: Option<nori_harness::ConversationId>,
    /// The permission mode the host last announced for this session.
    approval_mode: Option<nori_protocol::ApprovalMode>,
    /// This terminal's standing on a host it joined; `None` when it owns
    /// its host.
    host_connection: Option<crate::host_client::HostConnection>,
    /// The joined host's status for the session on screen, from its list.
    host_session_status: Option<nori_protocol::SessionStatus>,
    /// The modes the host says this session accepts; unknown until announced.
    available_approval_modes: Option<Vec<nori_protocol::ApprovalMode>>,
    // True while /close awaits the agent's session/close response. Blocks
    // session-switching commands so the deferred NewSession can't clobber a
    // conversation the user switched to mid-close.
    session_close_in_flight: bool,
    /// The refusal of the latest `/close`, which can arrive both from the
    /// adapter and as the close command's error.
    close_refusal: crate::close_refusal::CloseRefusal,
    /// True once the user closed this session beside others, so its agent
    /// shutting down ends only this session, not Nori.
    closed_by_user: bool,
    /// This terminal asked the host to change the session's agent in place.
    /// The host shuts the old agent's process down and starts the new one
    /// under the same ID, so that shutdown does not end the session here.
    agent_change: host_agents::AgentChange,
    /// The joined session's agent process shut down and the session closed
    /// here; it comes back if the host starts it again under its ID.
    ended_on_host: bool,
    /// The next end replayed from the session's history was followed by a
    /// restart under the same ID, so it leaves the session on screen.
    restart_follows_end: bool,
    delegated_child: bool,
    delegations: HashMap<String, nori_protocol::Delegation>,
    delegation_approval: Option<String>,
    /// True once the user asked to quit: input is refused, and a hard-exit
    /// watchdog guarantees the process leaves within ~a second even if the
    /// backend teardown stalls. On cloud agents this exit is a detach — the
    /// session keeps running server-side.
    exiting: bool,
    /// The agent's advertised session configuration, in advertised order.
    /// Authoritative for `/config`, the mode footer, the config history lines,
    /// and the status card.
    agent_config: crate::nori::agent_config_state::AgentConfigState,
    /// The agent identity and configuration as rendered by the status views.
    /// Shared with the welcome card so it fills in when the agent advertises
    /// its configuration after the card was already written to history.
    agent_status: crate::nori::session_header::AgentStatusHandle,
    acp_mode_config: Option<crate::nori::session_config_mode::AcpModeConfig>,
    acp_mode_config_generation: i64,
    // Session statistics tracking
    session_stats: SessionStats,
    assistant_stream_seen_for_stats: bool,
    // Login handler for /login command
    login_handler: Option<LoginHandler>,
    // Failed/selected switch target used only to route a bare /login. This
    // does not imply a pending agent switch.
    login_agent_override: Option<String>,
    active_resume_picker_generation: Option<u64>,
    // The first user prompt text, preserved for /first-prompt command
    first_prompt_text: Option<String>,
    // Latest ACP-owned goal snapshot for this session.
    current_goal: Option<nori_protocol::ThreadGoal>,
    /// A live goal change reached this widget, so a quiet goal read that
    /// lands afterwards is older and must not replace it.
    live_goal_seen: bool,
    // Latest ACP capability snapshot projected into Nori client concepts.
    session_agent_capabilities: crate::presentation::AgentCapabilitiesView,
    /// The agent accepts prompts into a running turn.
    session_steering: bool,
    /// Whether the top-level CLI launched the handroll-backed cloud mode.
    cloud_mode: bool,
    // Identity reported by the active agent during ACP initialization.
    session_agent_info: Option<nori_protocol::acp::v1::Implementation>,
    /// Whether the live ACP attachment accepts observation but not prompts.
    follow_only_attachment: bool,
    // Latest structured session metadata for status/footer consumers.
    session_info_state: crate::nori::session_info::SessionInfoState,
    // How much session-info metadata this build writes to the transcript.
    session_info_detail: crate::nori::session_info::SessionInfoDetail,
    /// The agent-assigned ACP session id of the active session, when known
    /// (seeded by the resume path, refreshed by SessionConfigured).
    acp_session_id: Option<String>,
    /// Broker-reported title for the resumed cloud session, when known.
    cloud_session_title: Option<String>,
    builtin_command_availability: HashMap<String, nori_protocol::CommandAvailability>,
    // Whether `/goal` is waiting for the backend to return a goal snapshot.
    pending_goal_status: bool,
    // Whether `/goal edit` is waiting for the backend to return a goal snapshot.
    pending_goal_edit: bool,
    // Loop mode state: remaining iterations (None = not looping)
    loop_remaining: Option<i32>,
    // Loop mode state: total iterations configured
    loop_total: Option<i32>,
    // Ephemeral per-session override for loop_count (set via /settings menu).
    // Outer Option: whether overridden; inner Option<i32>: the value.
    loop_count_override: Option<Option<i32>>,
    acp_session_phase: Option<crate::presentation::session_runtime::SessionPhaseView>,
    /// Whether and how plan updates are rendered in a pinned drawer instead of
    /// history cells.
    plan_drawer_mode: PlanDrawerMode,
    /// Latest plan state, always updated on every plan event. Used by the
    /// pinned plan drawer when enabled; retained when disabled so toggling
    /// the drawer on shows the most recent plan immediately.
    pinned_plan: Option<PlanUpdate>,

    // Terminal title state: baseline instant for computing spinner frame index.
    terminal_title_animation_origin: Instant,
    // Terminal title state: cache to avoid redundant OSC writes.
    last_terminal_title: Option<String>,
    /// What this widget's session is doing, for the terminal's program
    /// status report. Followed while parked so a foreground switch reports
    /// the session's real state at once.
    pub(crate) program_status: crate::program_status::ProgramStatusTracker,
    /// Only the visible session can write or clear the terminal title.
    /// Parked sessions and pending activations stay in the background.
    foreground: bool,
    /// Lines about other sessions, drawn above the bottom pane so they stay
    /// visible while a view is open. Set by the App.
    session_lines: Vec<Line<'static>>,
}

struct UserMessage {
    text: String,
    image_paths: Vec<PathBuf>,
}

struct ReplayMessage {
    stream: crate::presentation::MessageStream,
    message_id: Option<String>,
    text: String,
}

impl From<String> for UserMessage {
    fn from(text: String) -> Self {
        Self {
            text,
            image_paths: Vec::new(),
        }
    }
}

impl From<&str> for UserMessage {
    fn from(text: &str) -> Self {
        Self {
            text: text.to_string(),
            image_paths: Vec::new(),
        }
    }
}

fn create_initial_user_message(text: String, image_paths: Vec<PathBuf>) -> Option<UserMessage> {
    if text.is_empty() && image_paths.is_empty() {
        None
    } else {
        Some(UserMessage { text, image_paths })
    }
}

impl ChatWidget {}

impl Drop for ChatWidget {
    fn drop(&mut self) {
        if self.foreground
            && let Err(err) = self.clear_managed_terminal_title()
        {
            tracing::debug!(error = %err, "failed to clear terminal title on drop");
        }
    }
}

impl Renderable for ChatWidget {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        self.bottom_pane.set_composer_hints(self.composer_hints());
        self.as_renderable().render(area, buf);
        self.last_rendered_width.set(Some(area.width as usize));
    }

    fn desired_height(&self, width: u16) -> u16 {
        self.bottom_pane.set_composer_hints(self.composer_hints());
        self.as_renderable().desired_height(width)
    }

    fn cursor_pos(&self, area: Rect) -> Option<(u16, u16)> {
        self.as_renderable().cursor_pos(area)
    }
}

enum Notification {
    AgentTurnComplete { response: String },
    ExecApprovalRequested { command: String },
}

impl Notification {
    fn display(&self) -> String {
        match self {
            Notification::AgentTurnComplete { response } => {
                Notification::agent_turn_preview(response)
                    .unwrap_or_else(|| "Agent turn complete".to_string())
            }
            Notification::ExecApprovalRequested { command } => {
                format!("Approval requested: {}", truncate_text(command, 30))
            }
        }
    }

    fn agent_turn_preview(response: &str) -> Option<String> {
        let mut normalized = String::new();
        for part in response.split_whitespace() {
            if !normalized.is_empty() {
                normalized.push(' ');
            }
            normalized.push_str(part);
        }
        let trimmed = normalized.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(truncate_text(trimmed, AGENT_NOTIFICATION_PREVIEW_GRAPHEMES))
        }
    }
}

const AGENT_NOTIFICATION_PREVIEW_GRAPHEMES: usize = 200;

const PROMPT_MODE_PLACEHOLDERS: [&str; 5] = [
    "? for shortcuts",
    "/ for slash command menu",
    "$ for skill listing",
    "! for shell commands",
    "@ for file mentions",
];

// Extract the first bold (Markdown) element in the form **...** from `s`.
// Returns the inner text if found; otherwise `None`.
/// Truncate a string for logging purposes.
#[allow(dead_code)]
fn truncate_for_log(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.replace('\n', "\\n")
    } else {
        format!("{}...", s[..max_len].replace('\n', "\\n"))
    }
}

/// Whether `delta` is one whole `**subject**\ndescription` thought, the form
/// Gemini sends: a complete heading alone on its line, then a description.
fn is_whole_heading_thought(delta: &str) -> bool {
    let Some(after_open) = delta.strip_prefix("**") else {
        return false;
    };
    let Some((heading, rest)) = after_open.split_once("**") else {
        return false;
    };
    let Some((heading_line_rest, description)) = rest.split_once('\n') else {
        return false;
    };
    !heading.trim().is_empty()
        && !heading.contains('\n')
        && heading_line_rest.trim().is_empty()
        && !description.trim().is_empty()
}

/// The working-indicator header for the thought block in progress: its latest
/// complete `**heading**` that starts a line, as Codex and Gemini write them.
/// While a line-initial heading is still streaming, the indicator keeps its
/// previous text. Without headings it is the first non-empty line with inline
/// `**` emphasis markers removed.
fn thought_status_header(block: &str) -> Option<String> {
    let mut heading = None;
    for line in block.lines() {
        if let Some(after_open) = line.trim_start().strip_prefix("**")
            && let Some(close) = after_open.find("**")
        {
            let inner = after_open[..close].trim();
            if !inner.is_empty() {
                heading = Some(inner.to_string());
            }
        }
    }
    let heading_streaming = block.lines().last().is_some_and(|line| {
        line.trim_start()
            .strip_prefix("**")
            .is_some_and(|after_open| !after_open.contains("**"))
    });
    if heading.is_some() || heading_streaming {
        return heading;
    }
    block
        .lines()
        .map(|line| line.replace("**", "").trim().to_string())
        .find(|line| !line.is_empty())
}

#[cfg(test)]
pub(crate) mod tests;
