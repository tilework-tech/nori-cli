//! Host side of the Agent Client Protocol: agent registry, subprocess
//! connection management (JSON-RPC over stdio) and permission plumbing.
//!
//! This crate must stay independent of the session harness and any terminal UI.

mod adapter_launch;
pub mod agent_command;
pub mod agent_error;
pub mod agent_picker;
pub mod antigravity;
pub mod catalog;
pub mod command;
pub mod connection;
pub mod launch;
pub mod patch;
pub mod recovery;
pub mod registry;
pub mod remote;
mod token_launch;
pub mod token_provider;
