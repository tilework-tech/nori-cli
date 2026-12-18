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

/// An agent steers when its ACP v1 initialize response advertises
/// `_meta.steering.supported`, whatever its name or version. Every steer asks
/// for `idleBehavior: promptRequired`, and any answer other than `injected`
/// leaves the message for the next turn.
pub fn supports_guarded_steering(initialize: &Value) -> bool {
    initialize["protocolVersion"] == 1 && initialize["_meta"]["steering"]["supported"] == true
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

    #[test]
    fn any_agent_that_advertises_steering_steers() {
        for (name, version) in [
            ("@agentclientprotocol/claude-agent-acp", "0.118.1"),
            ("@agentclientprotocol/claude-agent-acp", "0.102.0"),
            ("@agentclientprotocol/codex-acp", "2.16.1"),
            ("@agentclientprotocol/codex-acp", "3.0.0-beta.1"),
            ("synthetic-agent", "not-a-version"),
        ] {
            assert!(
                supports_guarded_steering(&initialize(name, version, true)),
                "{name} {version}"
            );
        }
        assert!(supports_guarded_steering(&json!({
            "protocolVersion": 1,
            "_meta": {"steering": {"supported": true}},
        })));
    }

    #[test]
    fn agent_without_the_advertisement_falls_back_to_the_queue() {
        assert!(!supports_guarded_steering(&initialize(
            "@agentclientprotocol/claude-agent-acp",
            "0.109.0",
            false
        )));
        for meta in [
            json!({}),
            json!({"steering": {}}),
            json!({"steering": {"supported": "true"}}),
        ] {
            assert!(!supports_guarded_steering(&json!({
                "protocolVersion": 1,
                "agentInfo": {"name": "synthetic-agent", "version": "1.0.0"},
                "_meta": meta,
            })));
        }
        assert!(!supports_guarded_steering(&json!({
            "protocolVersion": 2,
            "_meta": {"steering": {"supported": true}},
        })));
    }
}
