//! Agent Client Protocol (ACP) implementation for Nori CLI
//!
//! This crate provides JSON-RPC 2.0-based communication with ACP-compliant
//! agent subprocesses over stdin/stdout (capturing stderr logs).
//!
//! Configuration lives in the `nori-config` crate; the low-level connection,
//! registry, and translator machinery lives in `nori-acp-host`. This crate
//! re-exports what the frontends still consume while the harness layer forms.

pub mod auto_worktree;
pub mod backend;
pub mod bash;
pub mod compact;
mod connect_timeout;
pub mod context_timeline;
pub mod instruction_files;
pub(crate) use nori_config as config;
pub mod custom_prompts;
pub use custom_prompts::CustomPrompt;
pub use custom_prompts::CustomPromptKind;
pub use custom_prompts::PROMPTS_CMD_PREFIX;
pub use nori_acp_host::agent_command::agent_command_line;
pub use nori_acp_host::agent_command::parse_agent_command;
pub use nori_acp_host::agent_error;
pub use nori_acp_host::agent_picker;
pub use nori_acp_host::catalog;
pub use nori_acp_host::patch;
pub mod powershell;
pub mod shell;
mod user_notification;
mod user_shell;
pub use nori_acp_host::connection;
pub use user_notification::UserNotification;
pub use user_notification::UserNotifier;
pub mod hooks;
pub mod message_history;
pub(crate) mod normalized;
pub use nori_acp_host::registry;
pub mod adapter_modes;
pub mod permission_mode;
pub mod remembered_options;
pub use nori_acp_host::token_provider;
pub mod follow_up;
pub use follow_up::FollowUpIntent;
pub use follow_up::FollowUpReceipt;
pub use follow_up::FollowUpStatus;
mod follow_up_rpc;
pub mod managed_acp;
pub mod managed_launch;
mod managed_remote;
pub mod remote_agent;
pub mod runtime;
pub(crate) mod session_event_fanout;
pub mod session_manager;
pub mod tracing_setup;
pub mod transcript;
pub mod transcript_discovery;
pub mod undo;
pub use undo::UndoSnapshot;

// Re-export message history types
pub use message_history::ConversationId;
pub use message_history::HistoryEntry;
pub use message_history::append_entry;
pub use message_history::history_filepath;
pub use message_history::history_metadata;
#[cfg(any(unix, windows))]
pub use message_history::lookup;
pub use message_history::search_entries;

pub use backend::AcpBackend;
pub use backend::AcpBackendConfig;
pub use backend::BackendEvent;
pub use backend::SessionContext;
pub use connection::acp_connection::AcpConnection;
pub use registry::AcpAgentConfig;
pub use registry::AcpAgentInfo;
pub use registry::AcpProviderInfo;
pub use registry::AgentKind;
pub use registry::OtherModel;
pub use registry::PackageManager;
pub use registry::Provider;
pub use registry::RegisteredAgent;
pub use registry::build_default_agents;
pub use registry::build_registry;
pub use registry::detect_preferred_package_manager;
pub use registry::get_agent_config;
pub use registry::get_agent_display_name;
pub use registry::initialize_registry;
pub use registry::list_available_agents;
pub use registry::list_picker_agents;
pub use registry::resolve_agent_slug;
pub use registry::set_adapter_launch_overrides;
pub use tracing_setup::init_file_tracing;
pub use tracing_setup::init_rolling_file_tracing;
pub use transcript_discovery::DiscoveryError;
pub use transcript_discovery::TranscriptLocation;
pub use transcript_discovery::TranscriptTokenUsage;
pub use transcript_discovery::discover_transcript_for_agent_with_message;
pub use transcript_discovery::parse_transcript_tokens;
pub use transcript_discovery::parse_transcript_total_tokens;

// Re-export transcript types
pub use transcript::ProjectId;
pub use transcript::ProjectInfo;
pub use transcript::SessionInfo;
pub use transcript::SessionMetadata;
pub use transcript::StoredSession;
pub use transcript::Transcript;
pub use transcript::TranscriptLoader;
pub use transcript::TranscriptRecord;
pub use transcript::TranscriptRecorder;
