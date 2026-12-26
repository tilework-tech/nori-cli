//! An agent's error reaches a client of the host with the agent's own code
//! and data, so the client can tell what happened and explain it.

use super::acp_client::RpcError;
use super::acp_v1::controller;
use super::acp_v1::host_with;
use super::*;
use pretty_assertions::assert_eq;
use serde_json::json;

const REASON: &str = "Provider not found: example";

/// The code and data a client gets, once its message is known to give the
/// agent's reason.
fn received(error: &RpcError) -> (i64, &serde_json::Value) {
    assert!(error.message.contains(REASON), "{error:?}");
    (error.code, &error.data)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_prompt_keeps_the_agents_code_and_data() {
    let folder = TempDir::new().unwrap();
    let host = host_with("", &[]);
    let mut acp = controller(&host);
    let created = acp
        .call(
            "session/new",
            json!({"cwd": canonical(folder.path()), "mcpServers": []}),
        )
        .await
        .unwrap();

    for code in [-32603, -32000, -31999] {
        let data = json!({"details": REASON, "trace": 7});
        let error = json!({"code": code, "message": "Internal error", "data": data});
        let refused = acp
            .call(
                "session/prompt",
                json!({
                    "sessionId": created["sessionId"],
                    "prompt": [{"type": "text", "text": format!("mock:prompt-error {error}")}],
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(received(&refused), (code, &data));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_lost_with_its_agent_does_not_ask_for_sign_in() {
    let folder = TempDir::new().unwrap();
    let host = host_with("", &[]);
    let mut acp = controller(&host);
    let created = acp
        .call(
            "session/new",
            json!({"cwd": canonical(folder.path()), "mcpServers": []}),
        )
        .await
        .unwrap();

    let refused = acp
        .call(
            "session/prompt",
            json!({
                "sessionId": created["sessionId"],
                "prompt": [{"type": "text", "text": "mock:exit-during-prompt"}],
            }),
        )
        .await
        .unwrap_err();

    assert_eq!(refused.code, -32603, "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_session_or_setting_keeps_the_agents_code_and_data() {
    let folder = TempDir::new().unwrap();
    let data = json!({"details": REASON, "trace": 7});
    let error = json!({"code": -31999, "message": "Internal error", "data": data}).to_string();
    let new_session = json!({"cwd": canonical(folder.path()), "mcpServers": []});

    let host = host_with("", &[("MOCK_AGENT_NEW_SESSION_ERROR_JSON", &error)]);
    let refused = controller(&host)
        .call("session/new", new_session.clone())
        .await
        .unwrap_err();
    assert_eq!(received(&refused), (-31999, &data));

    let host = host_with("", &[("MOCK_AGENT_CONFIG_REFUSAL_JSON", &error)]);
    let mut acp = controller(&host);
    let created = acp.call("session/new", new_session).await.unwrap();
    let refused = acp
        .call(
            "session/set_config_option",
            json!({
                "sessionId": created["sessionId"],
                "configId": "model",
                "value": "mock-model-fast",
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(received(&refused), (-31999, &data));
}
