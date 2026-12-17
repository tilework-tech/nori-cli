//! Behavior tests for continuing a saved conversation as a fork, either on a
//! different ACP agent (a carried record) or natively on the same agent.
//!
//! The parent runs on `mock-model` and the cross-agent child on
//! `mock-model-alt`, a separate adapter process with its own identity. All
//! conversation text is synthetic.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nori_config::NoriConfig;
use nori_harness::fork_transfer::TransferLimits;
use nori_harness::fork_transfer::build_fork_transfer;
use nori_harness::runtime::AgentPrepareSpec;
use nori_harness::runtime::CarriedFork;
use nori_harness::runtime::LaunchedSession;
use nori_harness::runtime::SessionFork;
use nori_harness::runtime::SessionLaunchSpec;
use nori_harness::runtime::SessionResume;
use nori_harness::runtime::SessionStart;
use nori_harness::runtime::launch_session;
use nori_harness::runtime::prepare_agent;
use nori_harness::transcript::ForkMeta;
use nori_harness::transcript::Transcript;
use nori_harness::transcript::TranscriptLoader;
use nori_harness::transcript::TranscriptRecord;
use nori_protocol::AcpEvent;
use nori_protocol::NoriEvent;
use nori_protocol::SessionEvent;
use nori_protocol::acp;
use pretty_assertions::assert_eq;
use serial_test::serial;

struct EnvGuard(Vec<&'static str>);

impl EnvGuard {
    fn set(vars: &[(&'static str, &str)]) -> Self {
        for (key, value) in vars {
            // SAFETY: tests that mutate the mock-agent environment run serially.
            unsafe { std::env::set_var(key, value) };
        }
        Self(vars.iter().map(|(key, _)| *key).collect())
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for key in &self.0 {
            // SAFETY: tests that mutate the mock-agent environment run serially.
            unsafe { std::env::remove_var(key) };
        }
    }
}

fn spec(agent: &str, home: &Path) -> AgentPrepareSpec {
    AgentPrepareSpec {
        config: Arc::new(NoriConfig {
            active_agent: agent.to_string(),
            cwd: home.to_path_buf(),
            nori_home: home.to_path_buf(),
            ..Default::default()
        }),
        cli_version: "cross-agent-fork-test".to_string(),
        session_context: None,
        initial_context: None,
    }
}

#[expect(clippy::expect_used, reason = "focused failure for a stalled start")]
async fn started(session: &mut LaunchedSession) -> Result<String, String> {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match session.events.recv().await.expect("event stream closed") {
                SessionEvent::Nori(NoriEvent::SessionStarted(started)) => {
                    return Ok(started.transcript_id.expect("transcript id"));
                }
                SessionEvent::Nori(NoriEvent::RequestFailed(failure)) => {
                    return Err(format!("{failure:?}"));
                }
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("session should start or fail")
}

/// Send `text` and return everything the agent said back in that turn.
#[expect(clippy::expect_used, reason = "focused failure for a stalled prompt")]
async fn ask(session: &mut LaunchedSession, text: &str) -> String {
    let request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new(text),
        )])
        .await
        .expect("submit prompt");
    let mut reply = String::new();
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match session.events.recv().await.expect("event stream closed") {
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(notification),
                )) => {
                    if let acp::v1::SessionUpdate::AgentMessageChunk(chunk) = notification.update
                        && let acp::v1::ContentBlock::Text(text) = chunk.content
                    {
                        reply.push_str(&text.text);
                    }
                }
                SessionEvent::Acp(AcpEvent::Response {
                    request_id: response_id,
                    response: Ok(acp::v1::AgentResponse::PromptResponse(_)),
                }) if response_id == request_id => return,
                SessionEvent::Nori(NoriEvent::RequestFailed(failure)) => {
                    panic!("prompt failed: {failure:?}");
                }
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("prompt should complete");
    reply
}

#[expect(
    clippy::expect_used,
    reason = "focused failure for a missing transcript"
)]
async fn transcript_path(home: &Path, id: &str) -> PathBuf {
    TranscriptLoader::new(home.to_path_buf())
        .find_stored_session(id)
        .await
        .expect("look up transcript")
        .expect("transcript exists")
        .path
}

#[expect(
    clippy::expect_used,
    reason = "focused failure for a missing transcript"
)]
async fn load(home: &Path, id: &str) -> Transcript {
    nori_harness::transcript::load_transcript_from_path(&transcript_path(home, id).await)
        .await
        .expect("load transcript")
}

async fn session_files(home: &Path) -> Vec<String> {
    let mut ids = TranscriptLoader::new(home.to_path_buf())
        .list_stored_sessions()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|session| session.session_id)
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

/// Run one finished turn on `mock-model` and return its transcript ID with
/// the session still open.
#[expect(clippy::expect_used, reason = "focused failure for parent setup")]
async fn parent(home: &Path) -> (LaunchedSession, String) {
    let agent = prepare_agent(spec("mock-model", home))
        .await
        .expect("prepare parent");
    let mut session = launch_session(SessionLaunchSpec {
        agent,
        start: SessionStart::New,
    });
    let id = started(&mut session).await.expect("parent starts");
    ask(&mut session, "parent question about the lilac parser").await;
    (session, id)
}

#[tokio::test]
#[serial]
async fn a_carried_fork_continues_on_another_agent_and_leaves_the_parent_intact() {
    let _env = EnvGuard::set(&[
        ("MOCK_AGENT_ECHO_PROMPT", "1"),
        ("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1"),
    ]);
    let temp = tempfile::tempdir().expect("temp home");
    let home = temp.path();
    let (parent_session, parent_id) = parent(home).await;
    parent_session
        .handle
        .shutdown()
        .await
        .expect("parent shutdown");
    let parent_transcript = load(home, &parent_id).await;
    let parent_bytes = std::fs::read(transcript_path(home, &parent_id).await).expect("read");

    let transfer = build_fork_transfer(&parent_transcript, "mock-model", TransferLimits::default())
        .expect("parent has a finished turn");
    let child_agent = prepare_agent(spec("mock-model-alt", home))
        .await
        .expect("prepare child")
        .with_carried_fork(CarriedFork {
            parent_conversation_id: parent_id.clone(),
            source_agent: Some("mock-model".to_string()),
            transfer: transfer.clone(),
        });
    let mut child = launch_session(SessionLaunchSpec {
        agent: child_agent,
        start: SessionStart::New,
    });
    let child_id = started(&mut child).await.expect("child starts");
    assert_ne!(child_id, parent_id);

    let first = ask(&mut child, "child follow-up about tests").await;
    assert!(
        first.contains("parent question about the lilac parser")
            && first.contains("child follow-up about tests"),
        "the child's first prompt carries the record: {first}"
    );
    let second = ask(&mut child, "second child prompt").await;
    assert!(
        !second.contains("lilac parser"),
        "the record is sent once: {second}"
    );
    child.handle.shutdown().await.expect("child shutdown");

    let child_transcript = load(home, &child_id).await;
    assert_eq!(
        (
            child_transcript.meta.agent.clone(),
            child_transcript.meta.forked_from.clone(),
            child_transcript.meta.fork.clone(),
        ),
        (
            Some("mock-model-alt".to_string()),
            Some(parent_id.clone()),
            Some(ForkMeta {
                source_agent: Some("mock-model".to_string()),
                carried_context: Some(transfer.context.clone()),
                turns_carried: 1,
                turns_omitted: 0,
            }),
        )
    );

    let after = std::fs::read(transcript_path(home, &parent_id).await).expect("read");
    assert_eq!(
        after, parent_bytes,
        "the parent transcript is untouched by the child"
    );
    let mut parent_again = resume(home, "mock-model", parent_transcript).await;
    started(&mut parent_again).await.expect("parent resumes");
    let parent_reply = ask(&mut parent_again, "parent keeps going").await;
    assert!(parent_reply.contains("parent keeps going"));
    assert!(!parent_reply.contains("child follow-up"));
    parent_again
        .handle
        .shutdown()
        .await
        .expect("parent shutdown");

    assert!(
        session_files(home).await.contains(&child_id),
        "the child is listed with the saved sessions"
    );
    let mut resumed = resume(home, "mock-model-alt", child_transcript).await;
    started(&mut resumed).await.expect("child resumes");
    let after_resume = ask(&mut resumed, "child after resume").await;
    assert!(
        !after_resume.contains("lilac parser"),
        "a resumed child does not receive the record again: {after_resume}"
    );
    resumed.handle.shutdown().await.expect("resume shutdown");
}

fn user_texts(transcript: &Transcript) -> Vec<String> {
    transcript
        .records()
        .filter_map(|record| match record {
            TranscriptRecord::User { content } => Some(content.to_string()),
            TranscriptRecord::Assistant { .. }
            | TranscriptRecord::Thinking { .. }
            | TranscriptRecord::SessionEvent(_) => None,
        })
        .collect()
}

#[tokio::test]
#[serial]
async fn a_record_the_child_never_sent_is_sent_after_resume() {
    let _env = EnvGuard::set(&[
        ("MOCK_AGENT_ECHO_PROMPT", "1"),
        ("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1"),
    ]);
    let temp = tempfile::tempdir().expect("temp home");
    let home = temp.path();
    let (parent_session, parent_id) = parent(home).await;
    parent_session
        .handle
        .shutdown()
        .await
        .expect("parent shutdown");
    let transfer = build_fork_transfer(
        &load(home, &parent_id).await,
        "mock-model",
        TransferLimits::default(),
    )
    .expect("parent has a finished turn");
    let child_agent = prepare_agent(spec("mock-model-alt", home))
        .await
        .expect("prepare child")
        .with_carried_fork(CarriedFork {
            parent_conversation_id: parent_id.clone(),
            source_agent: Some("mock-model".to_string()),
            transfer,
        });
    let mut child = launch_session(SessionLaunchSpec {
        agent: child_agent,
        start: SessionStart::New,
    });
    let child_id = started(&mut child).await.expect("child starts");
    child
        .handle
        .shutdown()
        .await
        .expect("child closes unprompted");

    let mut resumed = resume(home, "mock-model-alt", load(home, &child_id).await).await;
    started(&mut resumed).await.expect("child resumes");
    let reply = ask(&mut resumed, "first message after resume").await;
    assert!(
        reply.contains("parent question about the lilac parser"),
        "the unsent record goes with the first message after resume: {reply}"
    );
    resumed.handle.shutdown().await.expect("resume shutdown");
}

#[expect(clippy::expect_used, reason = "focused failure for resume setup")]
async fn resume(home: &Path, agent: &str, transcript: Transcript) -> LaunchedSession {
    let prepared = prepare_agent(spec(agent, home))
        .await
        .expect("prepare resume");
    launch_session(SessionLaunchSpec {
        agent: prepared,
        start: SessionStart::Resume(SessionResume {
            acp_session_id: transcript.meta.acp_session_id.clone(),
            transcript: Some(transcript),
        }),
    })
}

#[tokio::test]
#[serial]
async fn a_saved_session_forks_natively_on_the_same_agent() {
    let _env = EnvGuard::set(&[
        ("MOCK_AGENT_ECHO_PROMPT", "1"),
        ("MOCK_AGENT_SUPPORT_SESSION_FORK", "1"),
        ("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1"),
    ]);
    let temp = tempfile::tempdir().expect("temp home");
    let home = temp.path();
    let (parent_session, parent_id) = parent(home).await;
    parent_session
        .handle
        .shutdown()
        .await
        .expect("parent shutdown");
    let parent_transcript = load(home, &parent_id).await;
    let parent_bytes = std::fs::read(transcript_path(home, &parent_id).await).expect("read");

    let _offset = EnvGuard::set(&[("MOCK_AGENT_FIRST_SESSION_ID", "500")]);
    let agent = prepare_agent(spec("mock-model", home))
        .await
        .expect("prepare fork");
    let mut child = launch_session(SessionLaunchSpec {
        agent,
        start: SessionStart::Fork(SessionFork {
            acp_session_id: parent_transcript
                .meta
                .acp_session_id
                .clone()
                .expect("parent ACP id"),
            parent_conversation_id: parent_id.clone(),
        }),
    });
    let child_id = started(&mut child).await.expect("native fork starts");
    assert_ne!(child_id, parent_id);
    let reply = ask(&mut child, "child after native fork").await;
    assert!(
        !reply.contains("lilac parser"),
        "a native fork adds no carried record: {reply}"
    );
    child.handle.shutdown().await.expect("child shutdown");

    let child_transcript = load(home, &child_id).await;
    assert_eq!(
        user_texts(&child_transcript),
        vec![
            "parent question about the lilac parser".to_string(),
            "child after native fork".to_string()
        ],
        "the child's transcript starts with the parent's history"
    );
    assert_eq!(
        (
            child_transcript.meta.agent.clone(),
            child_transcript.meta.acp_session_id.clone(),
            child_transcript.meta.forked_from.clone(),
            child_transcript.meta.fork.clone(),
        ),
        (
            Some("mock-model".to_string()),
            Some("500".to_string()),
            Some(parent_id.clone()),
            None
        )
    );
    assert_eq!(
        std::fs::read(transcript_path(home, &parent_id).await).expect("read"),
        parent_bytes
    );
}

#[tokio::test]
#[serial]
async fn a_refused_native_fork_leaves_only_the_parent() {
    let _env = EnvGuard::set(&[
        ("MOCK_AGENT_SUPPORT_SESSION_FORK", "1"),
        ("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1"),
    ]);
    let temp = tempfile::tempdir().expect("temp home");
    let home = temp.path();
    let (parent_session, parent_id) = parent(home).await;
    parent_session
        .handle
        .shutdown()
        .await
        .expect("parent shutdown");
    let parent_transcript = load(home, &parent_id).await;
    let parent_bytes = std::fs::read(transcript_path(home, &parent_id).await).expect("read");

    let _fail = EnvGuard::set(&[("MOCK_AGENT_FORK_SESSION_FAIL", "1")]);
    let agent = prepare_agent(spec("mock-model", home))
        .await
        .expect("prepare fork");
    let mut child = launch_session(SessionLaunchSpec {
        agent,
        start: SessionStart::Fork(SessionFork {
            acp_session_id: parent_transcript
                .meta
                .acp_session_id
                .clone()
                .expect("parent ACP id"),
            parent_conversation_id: parent_id.clone(),
        }),
    });
    let failure = started(&mut child).await.expect_err("fork is refused");
    assert!(
        failure.contains("session not found"),
        "the agent's refusal reaches the user: {failure}"
    );

    assert_eq!(session_files(home).await, vec![parent_id.clone()]);
    assert_eq!(
        std::fs::read(transcript_path(home, &parent_id).await).expect("read"),
        parent_bytes
    );
}

#[tokio::test]
#[serial]
async fn a_native_fork_that_reuses_the_source_id_is_refused() {
    let _env = EnvGuard::set(&[
        ("MOCK_AGENT_SUPPORT_SESSION_FORK", "1"),
        ("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1"),
    ]);
    let temp = tempfile::tempdir().expect("temp home");
    let home = temp.path();
    let (parent_session, parent_id) = parent(home).await;
    parent_session
        .handle
        .shutdown()
        .await
        .expect("parent shutdown");
    let parent_transcript = load(home, &parent_id).await;

    let parent_acp_id = parent_transcript
        .meta
        .acp_session_id
        .clone()
        .expect("parent ACP id");
    let _same = EnvGuard::set(&[("MOCK_AGENT_FIRST_SESSION_ID", parent_acp_id.as_str())]);
    let agent = prepare_agent(spec("mock-model", home))
        .await
        .expect("prepare fork");
    let mut child = launch_session(SessionLaunchSpec {
        agent,
        start: SessionStart::Fork(SessionFork {
            acp_session_id: parent_transcript
                .meta
                .acp_session_id
                .clone()
                .expect("parent ACP id"),
            parent_conversation_id: parent_id.clone(),
        }),
    });
    let failure = started(&mut child).await.expect_err("fork is refused");
    assert!(
        failure.contains("same session ID"),
        "the failure explains the reused ID: {failure}"
    );
    assert_eq!(session_files(home).await, vec![parent_id]);
}

#[tokio::test]
#[serial]
async fn a_native_fork_needs_an_agent_that_advertises_fork() {
    let _env = EnvGuard::set(&[("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1")]);
    let temp = tempfile::tempdir().expect("temp home");
    let home = temp.path();
    let (parent_session, parent_id) = parent(home).await;
    parent_session
        .handle
        .shutdown()
        .await
        .expect("parent shutdown");
    let parent_transcript = load(home, &parent_id).await;

    let agent = prepare_agent(spec("mock-model", home))
        .await
        .expect("prepare fork");
    let mut child = launch_session(SessionLaunchSpec {
        agent,
        start: SessionStart::Fork(SessionFork {
            acp_session_id: parent_transcript
                .meta
                .acp_session_id
                .clone()
                .expect("parent ACP id"),
            parent_conversation_id: parent_id.clone(),
        }),
    });
    let failure = started(&mut child).await.expect_err("fork is refused");
    assert!(
        failure.contains("does not support"),
        "the failure says the agent cannot fork: {failure}"
    );
    assert_eq!(session_files(home).await, vec![parent_id]);
}
