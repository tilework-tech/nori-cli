//! Host side of the Agent Client Protocol: agent registry, subprocess
//! connection management (JSON-RPC over stdio) and permission plumbing.
//!
//! This crate must stay independent of the session harness and any terminal UI.

mod adapter_launch;
pub mod connection;
mod error_category;
pub mod launch;
pub mod patch;
pub mod recovery;
mod refusal;
pub mod registry;
pub mod remote;
mod token_launch;
pub mod token_provider;

pub use error_category::AcpErrorCategory;
pub use error_category::AcpErrorDetails;
pub use error_category::categorize_acp_error;
pub use error_category::categorize_acp_error_chain;
