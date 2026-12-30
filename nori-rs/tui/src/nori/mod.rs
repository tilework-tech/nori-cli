//! Nori-specific customizations for the TUI.
//!
//! This module contains Nori-branded components that replace or extend
//! the default Codex TUI behavior.

pub(crate) mod agent_config_state;
pub(crate) mod agent_mode_history;
pub(crate) mod agent_picker;
pub(crate) mod agent_sign_in;
pub(crate) mod exit_card;
pub(crate) mod fork_picker;
pub(crate) mod launch_notices;
pub(crate) mod onboarding;
pub(crate) mod registry_picker;
pub(crate) mod resume_session_picker;
pub(crate) mod session_config_history;
pub(crate) mod session_config_mode;
pub(crate) mod session_config_picker;
pub(crate) mod session_header;
pub(crate) mod session_info;
mod session_info_codex;
mod session_info_state;
pub(crate) mod skillset_picker;
pub(crate) mod skillset_picker_v2;
pub(crate) mod token_count;
pub(crate) mod viewonly_session_picker;

pub(crate) mod config_picker;

pub(crate) mod custom_model_input;

pub(crate) mod hotkey_match;
pub(crate) mod hotkey_picker;

pub(crate) mod loop_count_picker;

pub(crate) mod mcp_server_picker;

pub(crate) mod worktree_ask;

// update_action is available in all builds for the UpdateAction type
// update_prompt and updates are only for release builds
pub(crate) mod update_action;
#[cfg(not(debug_assertions))]
pub(crate) mod update_prompt;
#[cfg(not(debug_assertions))]
pub(crate) mod updates;
