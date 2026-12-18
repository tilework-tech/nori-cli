//! A session start tells the user when the agent reports it is not signed in.
//!
//! Drives a real harness session against the mock ACP agent advertising ACP
//! `auth/status` and observes the public events published before
//! `SessionStarted`.

use std::sync::Arc;
use std::time::Duration;

use nori_config::NoriConfig;
use nori_harness::runtime::AgentPrepareSpec;
use nori_harness::runtime::SessionLaunchSpec;
use nori_harness::runtime::SessionStart;
use nori_harness::runtime::launch_session;
use nori_harness::runtime::prepare_agent;
use nori_protocol::NoriEvent;
use nori_protocol::Notice;
use nori_protocol::SessionEvent;
use pretty_assertions::assert_eq;
use serial_test::serial;

#[path = "support/env.rs"]
mod env;

/// Start a mock-agent session reporting `auth_state` and return the notices
/// published before the session started.
#[expect(
    clippy::expect_used,
    reason = "focused failures for a broken bootstrap"
)]
async fn startup_notices(auth_state: &str) -> Vec<Notice> {
    let _auth = env::EnvGuard::set("MOCK_AGENT_AUTH_STATUS", auth_state);
    let cwd = tempfile::tempdir().expect("temp dir");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: cwd.path().to_path_buf(),
        nori_home: cwd.path().to_path_buf(),
        ..Default::default()
    };
    let agent = prepare_agent(AgentPrepareSpec {
        config: Arc::new(config),
        cli_version: "startup-auth-notice-test".to_string(),
        session_context: None,
        initial_context: None,
    })
    .await
    .expect("prepare mock agent");
    let mut session = launch_session(SessionLaunchSpec {
        agent,
        start: SessionStart::New,
    });

    let mut notices = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match session.events.recv().await.expect("event stream closed") {
                SessionEvent::Nori(NoriEvent::SessionStarted(_)) => return,
                SessionEvent::Nori(NoriEvent::Notice(notice)) => notices.push(notice),
                SessionEvent::Nori(NoriEvent::RequestFailed(failure)) => {
                    panic!("session bootstrap failed: {failure:?}");
                }
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("session should start");
    notices
}

#[tokio::test]
#[serial]
async fn signed_out_agent_gets_a_sign_in_notice_at_startup() {
    assert_eq!(
        startup_notices("unauthenticated").await,
        vec![Notice {
            message: "Mock ACP is not signed in, so prompts will fail. \
                      Mock agent - no authentication required."
                .to_string(),
        }]
    );
}

#[tokio::test]
#[serial]
async fn signed_in_agent_starts_without_a_notice() {
    assert_eq!(startup_notices("authenticated").await, Vec::<Notice>::new());
}
