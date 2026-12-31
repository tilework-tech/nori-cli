//! Whatever shape an agent gives its error, the user sees the agent's own
//! words. Only the error code says what kind of failure it was.

use std::sync::Arc;
use std::time::Duration;

use nori_config::NoriConfig;
use nori_harness::runtime::AgentPrepareSpec;
use nori_harness::runtime::SessionLaunchSpec;
use nori_harness::runtime::SessionStart;
use nori_harness::runtime::launch_session;
use nori_harness::runtime::prepare_agent;
use nori_protocol::NoriEvent;
use nori_protocol::RequestFailureKind;
use nori_protocol::RequestFailureKind::Fatal;
use nori_protocol::RequestFailureKind::Retryable;
use nori_protocol::SessionEvent;
use nori_protocol::acp;
use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;

/// What the user is told when a prompt fails with each of `errors`.
async fn prompt_failures(errors: &[Value]) -> Vec<(String, RequestFailureKind)> {
    let cwd = tempfile::tempdir().expect("temp dir");
    let agent = prepare_agent(AgentPrepareSpec {
        config: Arc::new(NoriConfig {
            active_agent: "mock-model".to_string(),
            cwd: cwd.path().to_path_buf(),
            nori_home: cwd.path().to_path_buf(),
            ..Default::default()
        }),
        cli_version: "agent-error-messages-test".to_string(),
        session_context: None,
        initial_context: None,
    })
    .await
    .expect("prepare mock agent");
    let mut session = launch_session(SessionLaunchSpec {
        agent,
        start: SessionStart::New,
    });
    let mut failures = Vec::new();
    for error in errors {
        session
            .handle
            .prompt(vec![acp::v1::ContentBlock::Text(
                acp::v1::TextContent::new(format!("mock:prompt-error {error}")),
            )])
            .await
            .expect("submit prompt");
        let failure = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let SessionEvent::Nori(NoriEvent::RequestFailed(failure)) =
                    session.events.recv().await.expect("event stream closed")
                    && failure.request_id.is_some()
                {
                    return failure;
                }
            }
        })
        .await
        .expect("prompt should fail");
        failures.push((failure.message, failure.kind));
    }
    failures
}

#[tokio::test]
async fn the_agents_reason_is_shown_wherever_it_put_it() {
    let cases = [
        // The TypeScript SDK's convention.
        (
            json!({"code":-32603,"message":"Internal error","data":{"details":"Cannot call write after a stream was destroyed"}}),
            "Mock ACP couldn't complete the request: Cannot call write after a stream was destroyed",
            Fatal,
        ),
        // The Rust SDK's convention.
        (
            json!({"code":-32603,"message":"Internal error","data":"Provider not found: example"}),
            "Mock ACP couldn't complete the request: Provider not found: example",
            Fatal,
        ),
        // A provider's error, passed along whole.
        (
            json!({"code":-32603,"message":"Internal error","data":{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}}),
            "Mock ACP couldn't complete the request: Overloaded. This is usually temporary, so try again.",
            Retryable,
        ),
        // A message that already gives the reason keeps it, with the detail.
        (
            json!({"code":-32603,"message":"Tool call failed","data":{"detail":"disk is full"}}),
            "Mock ACP couldn't complete the request: Tool call failed: disk is full",
            Fatal,
        ),
        // Colored terminal output reads as plain text.
        (
            json!({"code":-32603,"message":"Internal error","data":"\u{1b}[31mProvider error:\u{1b}[0m model\n  is gone"}),
            "Mock ACP couldn't complete the request: Provider error: model is gone",
            Fatal,
        ),
        // A shape nobody planned for is shown as it came.
        (
            json!({"code":-32603,"message":"Internal error","data":{"problems":[{"why":"budget spent"}]}}),
            r#"Mock ACP couldn't complete the request: {"problems":[{"why":"budget spent"}]}"#,
            Fatal,
        ),
        (
            json!({"code":-32603,"message":"Internal error"}),
            "Mock ACP couldn't complete the request: the agent gave no reason (error -32603)",
            Fatal,
        ),
    ];

    let errors = cases.clone().map(|(error, _, _)| error);
    assert_eq!(
        prompt_failures(&errors).await,
        cases.map(|(_, message, kind)| (message.to_string(), kind))
    );
}

#[tokio::test]
async fn only_the_error_code_says_what_kind_of_failure_it_was() {
    let cases = [
        // The sign-in code, with the agent's own instructions.
        (
            json!({"code":-32000,"message":"Authentication required","data":{"message":"Run `example login`"}}),
            "Mock ACP is not signed in: Authentication required: Run `example login`",
            Fatal,
        ),
        // The same trouble under a generic code is only a suggestion.
        (
            json!({"code":-32603,"message":"Internal error","data":{"details":"No API key found. Set EXAMPLE_API_KEY."}}),
            "Mock ACP couldn't complete the request: No API key found. Set EXAMPLE_API_KEY. \
             If this is a sign-in problem: Mock agent - no authentication required.",
            Fatal,
        ),
        // "author" is not "auth", and 1500 is not a 500.
        (
            json!({"code":-32602,"message":"Unknown author in row 1500"}),
            "Mock ACP couldn't complete the request: Unknown author in row 1500",
            Fatal,
        ),
        // Advice follows the agent's words and never replaces them.
        (
            json!({"code":-32603,"message":"Internal error","data":"Upstream returned 503 from eu-west"}),
            "Mock ACP couldn't complete the request: Upstream returned 503 from eu-west. \
             This is usually temporary, so try again.",
            Retryable,
        ),
        (
            json!({"code":-32603,"message":"Prompt is too long: 210000 tokens > 200000 maximum"}),
            "Mock ACP couldn't complete the request: Prompt is too long: 210000 tokens > 200000 maximum. \
             Use /compact to reduce the context, or start a new session.",
            Fatal,
        ),
        // A code Nori knows explains itself, so its metadata stays out.
        (
            json!({"code":-32010,"message":"broker unreachable","data":{"trace_id":"t-1"}}),
            "Mock ACP couldn't reach its backing service: broker unreachable. \
             Check your network, then try again.",
            Retryable,
        ),
    ];

    let errors = cases.clone().map(|(error, _, _)| error);
    assert_eq!(
        prompt_failures(&errors).await,
        cases.map(|(_, message, kind)| (message.to_string(), kind))
    );
}

/// Nori Cloud's broker adds its classification under `nori/error` to errors
/// that come from the agent behind it.
#[tokio::test]
async fn a_cloud_agents_model_provider_is_not_mistaken_for_nori_cloud_itself() {
    let cases = [
        // The sign-in code came from the model provider, so Nori Cloud's own
        // sign-in advice would not help.
        (
            json!({"code":-32000,"message":"Authentication required: 401 Missing Authentication header","data":{"nori/error":{"category":"authentication_required","provider":"openrouter","retryable":false}}}),
            "Mock ACP's model provider is not signed in: \
             Authentication required: 401 Missing Authentication header. \
             Check the provider's connection on the dashboard's Integrations page.",
            Fatal,
        ),
        // The same trouble under a generic code.
        (
            json!({"code":-32603,"message":"Internal error","data":{"details":"Invalid API key","nori/error":{"category":"authentication_rejected","provider":"claude","retryable":false}}}),
            "Mock ACP's model provider is not signed in: Invalid API key. \
             Check the provider's connection on the dashboard's Integrations page.",
            Fatal,
        ),
        // A provider problem that only mentions signing in or a key says
        // nothing about Nori Cloud's sign-in either, under any code.
        (
            json!({"code":-32603,"message":"403 OAuth authentication is not allowed for this organization","data":{"nori/error":{"category":"account_access_blocked","provider":"claude","retryable":false}}}),
            "Mock ACP couldn't complete the request: \
             403 OAuth authentication is not allowed for this organization",
            Fatal,
        ),
        (
            json!({"code":-32000,"message":"This organization blocks the agent","data":{"nori/error":{"category":"account_access_blocked","provider":"claude","retryable":false}}}),
            "Mock ACP couldn't complete the request: This organization blocks the agent",
            Fatal,
        ),
        // Any other classification is for programs and is not shown.
        (
            json!({"code":-32003,"message":"You've hit your weekly limit","data":{"nori/error":{"category":"usage_limit","provider":"claude","retryable":false}}}),
            "Mock ACP couldn't complete the request: You've hit your weekly limit",
            Fatal,
        ),
        (
            json!({"code":-32603,"message":"Tool call failed","data":{"exit":1,"nori/error":{"category":"provider_error","retryable":true}}}),
            r#"Mock ACP couldn't complete the request: Tool call failed: {"exit":1}"#,
            Fatal,
        ),
    ];

    let errors = cases.clone().map(|(error, _, _)| error);
    assert_eq!(
        prompt_failures(&errors).await,
        cases.map(|(_, message, kind)| (message.to_string(), kind))
    );
}
