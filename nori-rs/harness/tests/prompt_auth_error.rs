//! A prompt the agent rejects as unauthenticated tells the user how to sign
//! in to that agent.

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
use nori_protocol::SessionEvent;
use nori_protocol::acp;
use pretty_assertions::assert_eq;

#[tokio::test]
#[expect(clippy::expect_used, reason = "focused failures for a broken session")]
async fn signed_out_prompt_failure_carries_the_agents_sign_in_hint() {
    let cwd = tempfile::tempdir().expect("temp dir");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: cwd.path().to_path_buf(),
        nori_home: cwd.path().to_path_buf(),
        ..Default::default()
    };
    let agent = prepare_agent(AgentPrepareSpec {
        config: Arc::new(config),
        cli_version: "prompt-auth-error-test".to_string(),
        session_context: None,
        initial_context: None,
    })
    .await
    .expect("prepare mock agent");
    let mut session = launch_session(SessionLaunchSpec {
        agent,
        start: SessionStart::New,
    });
    session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("mock:prompt-auth-required"),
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

    assert_eq!(
        (failure.message, failure.kind),
        (
            "Mock ACP is not signed in: Authentication required. \
             Mock agent - no authentication required."
                .to_string(),
            RequestFailureKind::Fatal,
        )
    );
}
