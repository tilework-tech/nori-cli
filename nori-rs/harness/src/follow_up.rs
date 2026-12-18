//! Delivery receipts for user input submitted against a known, running turn.

use nori_protocol::acp::v1 as acp;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowUpIntent {
    Steer,
    Queue,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowUpStatus {
    Injected,
    Queued,
    UnsupportedQueued,
    IdleQueued,
    Rejected,
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FollowUpReceipt {
    pub message_id: String,
    pub sender: String,
    pub status: FollowUpStatus,
}

pub const SENDER_META: &str = "nori.dev/followUpSender";

/// Codex ACP has honored `idleBehavior: promptRequired` since 2.7.0, so any
/// later 2.x release that advertises steering is trusted. Claude ACP versions
/// are admitted individually after the guard is verified.
pub fn supports_guarded_steering(initialize: &Value) -> bool {
    if initialize["protocolVersion"] != 1 || initialize["_meta"]["steering"]["supported"] != true {
        return false;
    }
    let version = initialize["agentInfo"]["version"].as_str();
    match initialize["agentInfo"]["name"].as_str() {
        Some("@agentclientprotocol/claude-agent-acp") => {
            matches!(version, Some("0.102.0" | "0.108.1" | "0.109.0"))
        }
        Some("@agentclientprotocol/codex-acp") => version
            .and_then(|version| semver::Version::parse(version).ok())
            .is_some_and(|version| {
                semver::VersionReq::parse(">=2.7.0, <3.0.0")
                    .is_ok_and(|guarded| guarded.matches(&version))
            }),
        _ => false,
    }
}

pub fn steering_params(session_id: &str, prompt: &Value) -> Value {
    json!({"sessionId":session_id,"prompt":prompt,"_meta":{"steering":{"idleBehavior":"promptRequired"}}})
}

pub fn steering_error(code: i32) -> FollowUpStatus {
    match code {
        -32601 => FollowUpStatus::UnsupportedQueued,
        -32600 | -32602 | -32000 | -32002 => FollowUpStatus::Rejected,
        _ => FollowUpStatus::Unknown,
    }
}

pub fn steering_result(result: &Value) -> FollowUpStatus {
    match result["outcome"].as_str() {
        Some("injected") => FollowUpStatus::Injected,
        Some("promptRequired") if result["reason"] == "noRunningTurn" => FollowUpStatus::IdleQueued,
        Some("failed" | "rejected") => FollowUpStatus::Rejected,
        _ => FollowUpStatus::Unknown,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) enum PromptOrigin {
    LocalComposer,
    External,
}

#[derive(Serialize)]
pub(crate) struct Submission {
    pub origin: PromptOrigin,
    pub message_id: String,
    pub sender: String,
    pub expected_turn: acp::RequestId,
    pub intent: FollowUpIntent,
    pub prompt: Vec<acp::ContentBlock>,
}

impl Submission {
    pub(crate) fn receipt(&self, status: FollowUpStatus) -> FollowUpReceipt {
        FollowUpReceipt {
            message_id: self.message_id.clone(),
            sender: self.sender.clone(),
            status,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn initialize(name: &str, version: &str, advertised: bool) -> Value {
        json!({
            "protocolVersion": 1,
            "agentInfo": {"name": name, "version": version},
            "_meta": {"steering": {"supported": advertised}},
        })
    }

    const CODEX: &str = "@agentclientprotocol/codex-acp";
    const CLAUDE: &str = "@agentclientprotocol/claude-agent-acp";

    #[test]
    fn codex_adapter_bumps_keep_steering_while_it_is_advertised() {
        for version in ["2.7.0", "2.8.0", "2.14.1", "2.99.0"] {
            assert!(
                supports_guarded_steering(&initialize(CODEX, version, true)),
                "codex-acp {version}"
            );
        }
    }

    #[test]
    fn codex_adapter_without_the_guard_falls_back_to_the_queue() {
        for version in ["2.6.9", "3.0.0", "2.14.1-beta.1", "not-a-version"] {
            assert!(
                !supports_guarded_steering(&initialize(CODEX, version, true)),
                "codex-acp {version}"
            );
        }
        assert!(!supports_guarded_steering(&initialize(
            CODEX, "2.14.1", false
        )));
    }

    #[test]
    fn claude_adapter_steers_only_on_verified_versions() {
        assert!(supports_guarded_steering(&initialize(
            CLAUDE, "0.109.0", true
        )));
        assert!(!supports_guarded_steering(&initialize(
            CLAUDE, "0.109.1", true
        )));
    }
}
