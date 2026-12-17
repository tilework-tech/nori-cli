//! Lifecycle hooks learn which session they run for: its conversation ID, its
//! ACP session ID and its folder, and they run in that folder. Two sessions
//! running at once in one process each see their own.

use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nori_config::NoriConfig;
use nori_harness::runtime::AgentPrepareSpec;
use nori_harness::runtime::LaunchedSession;
use nori_harness::runtime::SessionStart;
use nori_harness::runtime::prepare_and_launch_session;
use nori_protocol::AcpEvent;
use nori_protocol::NoriEvent;
use nori_protocol::SessionEvent;
use nori_protocol::acp;
use pretty_assertions::assert_eq;

const EVENTS: &[&str] = &[
    "session_start",
    "pre_user_prompt",
    "post_user_prompt",
    "post_agent_response",
    "session_end",
];

/// A hook that appends one line per run: what it was told and where it ran.
#[expect(clippy::unwrap_used, reason = "focused failures in test setup")]
fn write_recording_hook(dir: &Path, log: &Path) -> PathBuf {
    let script = dir.join("record.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/bash\nprintf '%s|%s|%s|%s|%s\\n' \"$NORI_HOOK_EVENT\" \"$NORI_HOOK_CONVERSATION_ID\" \"$NORI_HOOK_ACP_SESSION_ID\" \"$NORI_HOOK_CWD\" \"$(pwd -P)\" >> '{}'\n",
            log.display()
        ),
    )
    .unwrap();
    script
}

struct Started {
    session: LaunchedSession,
    conversation_id: String,
    acp_session_id: String,
    /// The folder the session was started in, as `NORI_HOOK_CWD` reports it.
    cwd: PathBuf,
    /// The same folder with symlinks resolved, as `pwd -P` prints it.
    resolved_cwd: PathBuf,
}

#[expect(clippy::unwrap_used, reason = "focused failures in test setup")]
async fn start(nori_home: &Path, cwd: &Path, hook: &Path) -> Started {
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: cwd.to_path_buf(),
        nori_home: nori_home.to_path_buf(),
        session_start_hooks: vec![hook.to_path_buf()],
        pre_user_prompt_hooks: vec![hook.to_path_buf()],
        post_user_prompt_hooks: vec![hook.to_path_buf()],
        post_agent_response_hooks: vec![hook.to_path_buf()],
        session_end_hooks: vec![hook.to_path_buf()],
        ..Default::default()
    };
    let mut session = prepare_and_launch_session(
        AgentPrepareSpec {
            config: Arc::new(config),
            cli_version: "hook-context-test".to_string(),
            session_context: None,
            initial_context: None,
        },
        SessionStart::New,
    );
    let started = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let SessionEvent::Nori(NoriEvent::SessionStarted(started)) =
                session.events.recv().await.unwrap()
            {
                return started;
            }
        }
    })
    .await
    .unwrap();
    Started {
        session,
        conversation_id: started.transcript_id.unwrap(),
        acp_session_id: started.acp_session_id.to_string(),
        cwd: cwd.to_path_buf(),
        resolved_cwd: std::fs::canonicalize(cwd).unwrap(),
    }
}

#[expect(clippy::unwrap_used, reason = "focused failures in test setup")]
async fn run_one_turn(started: &mut Started, text: &str) {
    let request_id = started
        .session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new(text),
        )])
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let SessionEvent::Acp(AcpEvent::Response { request_id: id, .. }) =
                started.session.events.recv().await.unwrap()
                && id == request_id
            {
                return;
            }
        }
    })
    .await
    .unwrap();
}

/// The lines the hook logged, once every event has run for both sessions.
async fn logged_lines(log: &Path, expected: usize) -> BTreeSet<String> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let lines: BTreeSet<String> = std::fs::read_to_string(log)
                .unwrap_or_default()
                .lines()
                .map(ToString::to_string)
                .collect();
            if lines.len() >= expected {
                return lines;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| BTreeSet::from([std::fs::read_to_string(log).unwrap_or_default()]))
}

#[tokio::test]
async fn two_sessions_at_once_each_give_their_hooks_their_own_context() {
    let home = tempfile::tempdir().unwrap();
    let scripts = tempfile::tempdir().unwrap();
    let first_cwd = tempfile::tempdir().unwrap();
    let second_cwd = tempfile::tempdir().unwrap();
    let log = scripts.path().join("hooks.log");
    let hook = write_recording_hook(scripts.path(), &log);

    let (mut first, mut second) = tokio::join!(
        start(home.path(), first_cwd.path(), &hook),
        start(home.path(), second_cwd.path(), &hook),
    );
    assert_ne!(first.conversation_id, second.conversation_id);
    tokio::join!(
        run_one_turn(&mut first, "first session prompt"),
        run_one_turn(&mut second, "second session prompt"),
    );
    // The post-turn hooks run once the turn is recorded; let them finish
    // before the sessions end.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let log_text = std::fs::read_to_string(&log).unwrap_or_default();
            if log_text.matches("post_agent_response|").count() >= 2
                && log_text.matches("post_user_prompt|").count() >= 2
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .ok();
    let (first_end, second_end) = tokio::join!(
        first.session.handle.shutdown(),
        second.session.handle.shutdown(),
    );
    first_end.unwrap();
    second_end.unwrap();

    let expected: BTreeSet<String> = [&first, &second]
        .iter()
        .flat_map(|started| {
            EVENTS.iter().map(move |event| {
                format!(
                    "{event}|{}|{}|{}|{}",
                    started.conversation_id,
                    started.acp_session_id,
                    started.cwd.display(),
                    started.resolved_cwd.display(),
                )
            })
        })
        .collect();
    assert_eq!(logged_lines(&log, expected.len()).await, expected);
}
