//! Every `[hooks]` event runs for the ACP session it belongs to: when it runs
//! within a turn, what it is told about tool calls, and which turns run none.

#![expect(clippy::unwrap_used, reason = "focused failures in test setup")]

#[path = "support/env.rs"]
mod env;

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use env::EnvGuard;
use nori_config::AskForApproval;
use nori_config::NoriConfig;
use nori_harness::runtime::AgentPrepareSpec;
use nori_harness::runtime::LaunchedSession;
use nori_harness::runtime::SessionResume;
use nori_harness::runtime::SessionStart;
use nori_harness::runtime::prepare_and_launch_session;
use nori_protocol::AcpEvent;
use nori_protocol::NoriEvent;
use nori_protocol::SessionEvent;
use nori_protocol::acp;
use pretty_assertions::assert_eq;
use serial_test::serial;

/// A hook that appends one line per run with the event and its tool details.
/// A variable the hook was not given is logged as `~`.
fn write_recording_hook(dir: &Path, log: &Path) -> PathBuf {
    let script = dir.join("record.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/bash\nprintf '%s|%s|%s|%s|%s|%s|%s\\n' \"$NORI_HOOK_EVENT\" \"${{NORI_HOOK_TOOL_CALL_ID-~}}\" \"${{NORI_HOOK_TOOL_NAME-~}}\" \"${{NORI_HOOK_TOOL_KIND-~}}\" \"${{NORI_HOOK_TOOL_ARGS-~}}\" \"${{NORI_HOOK_TOOL_STATUS-~}}\" \"${{NORI_HOOK_TOOL_OUTPUT-~}}\" >> '{}'\n",
            log.display()
        ),
    )
    .unwrap();
    script
}

/// A hook that adds `tool context <n>` to the next prompt, where `n` counts
/// its runs.
fn write_counting_context_hook(dir: &Path) -> PathBuf {
    let script = dir.join("context.sh");
    let count = dir.join("context-count");
    std::fs::write(
        &script,
        format!(
            "#!/bin/bash\nn=$(( $(cat '{0}' 2>/dev/null || echo 0) + 1 ))\necho \"$n\" > '{0}'\necho \"::context::tool context $n\"\n",
            count.display()
        ),
    )
    .unwrap();
    script
}

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Sync,
    Async,
}

fn every_hook(base: NoriConfig, hook: &Path, variant: Variant) -> NoriConfig {
    let hooks = vec![hook.to_path_buf()];
    match variant {
        Variant::Sync => NoriConfig {
            session_start_hooks: hooks.clone(),
            session_end_hooks: hooks.clone(),
            pre_user_prompt_hooks: hooks.clone(),
            post_user_prompt_hooks: hooks.clone(),
            pre_agent_response_hooks: hooks.clone(),
            post_agent_response_hooks: hooks.clone(),
            pre_tool_call_hooks: hooks.clone(),
            post_tool_call_hooks: hooks,
            ..base
        },
        Variant::Async => NoriConfig {
            async_session_start_hooks: hooks.clone(),
            async_session_end_hooks: hooks.clone(),
            async_pre_user_prompt_hooks: hooks.clone(),
            async_post_user_prompt_hooks: hooks.clone(),
            async_pre_agent_response_hooks: hooks.clone(),
            async_post_agent_response_hooks: hooks.clone(),
            async_pre_tool_call_hooks: hooks.clone(),
            async_post_tool_call_hooks: hooks,
            ..base
        },
    }
}

fn base_config(nori_home: &Path, cwd: &Path) -> NoriConfig {
    NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: cwd.to_path_buf(),
        nori_home: nori_home.to_path_buf(),
        ..Default::default()
    }
}

async fn launch(config: NoriConfig, start: SessionStart) -> LaunchedSession {
    let mut session = prepare_and_launch_session(
        AgentPrepareSpec {
            config: Arc::new(config),
            cli_version: "lifecycle-hooks-test".to_string(),
            session_context: None,
            initial_context: None,
        },
        start,
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match session.events.recv().await.unwrap() {
                SessionEvent::Nori(NoriEvent::SessionStarted(_))
                | SessionEvent::Nori(NoriEvent::ReplayFinished) => return,
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    session
}

async fn submit(session: &LaunchedSession, text: &str) -> acp::v1::RequestId {
    session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new(text),
        )])
        .await
        .unwrap()
}

async fn wait_for_response(session: &mut LaunchedSession, request_id: acp::v1::RequestId) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let SessionEvent::Acp(AcpEvent::Response { request_id: id, .. }) =
                session.events.recv().await.unwrap()
                && id == request_id
            {
                return;
            }
        }
    })
    .await
    .unwrap();
}

async fn run_turn(session: &mut LaunchedSession, text: &str) {
    let request_id = submit(session, text).await;
    wait_for_response(session, request_id).await;
}

/// One logged hook run. JSON fields are parsed, so key order does not matter.
#[derive(Debug, PartialEq)]
struct Logged {
    event: String,
    fields: Vec<serde_json::Value>,
}

/// A logged run with no tool details.
fn plain(event: &str) -> Logged {
    tool(event, ["~", "~", "~", "~", "~", "~"])
}

/// A logged run; `~` means unset, other JSON-looking values are parsed.
fn tool(event: &str, fields: [&str; 6]) -> Logged {
    Logged {
        event: event.to_string(),
        fields: fields.iter().map(|field| parse_field(field)).collect(),
    }
}

fn parse_field(field: &str) -> serde_json::Value {
    if field.starts_with('{') || field.starts_with('[') {
        serde_json::from_str(field).unwrap()
    } else {
        serde_json::Value::String(field.to_string())
    }
}

fn read_logged(log: &Path) -> Vec<Logged> {
    read_lines(log)
        .iter()
        .map(|line| {
            let mut parts = line.split('|');
            let event = parts.next().unwrap().to_string();
            Logged {
                event,
                fields: parts.map(parse_field).collect(),
            }
        })
        .collect()
}

fn read_lines(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(ToString::to_string)
        .collect()
}

/// Wait until the log holds a line that starts with `prefix`.
async fn wait_for_line(log: &Path, prefix: &str) {
    wait_for_lines(log, prefix, 1).await;
}

/// Wait until the log holds `count` lines that start with `prefix`. A turn's
/// response reaches the client before its `post_agent_response` hooks run.
async fn wait_for_lines(log: &Path, prefix: &str, count: usize) {
    let found = tokio::time::timeout(Duration::from_secs(10), async {
        while read_lines(log)
            .iter()
            .filter(|line| line.starts_with(prefix))
            .count()
            < count
        {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    assert!(
        found.is_ok(),
        "fewer than {count} `{prefix}` lines in {:?}",
        read_lines(log)
    );
}

const READ_ARGS: &str = r#"{"path":"/etc/config.toml"}"#;
const READ_OUTPUT: &str = r#"{"success":true,"lines":42}"#;

/// The hooks a turn with the mock's one read tool call runs, in order.
fn tool_turn() -> Vec<Logged> {
    let id = "test-tool-call-001";
    let name = "Reading configuration file";
    vec![
        plain("pre_user_prompt"),
        plain("post_user_prompt"),
        plain("pre_agent_response"),
        tool("pre_tool_call", [id, name, "read", READ_ARGS, "~", "~"]),
        tool(
            "post_tool_call",
            [id, name, "read", READ_ARGS, "completed", READ_OUTPUT],
        ),
        plain("post_agent_response"),
    ]
}

#[tokio::test]
#[serial]
async fn a_turn_with_a_tool_call_runs_each_hook_once_in_turn_order() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let log = home.path().join("hooks.log");
    let hook = write_recording_hook(home.path(), &log);
    let _text = EnvGuard::set("MOCK_AGENT_RESPONSE", "Let me look.");
    let _tool = EnvGuard::set("MOCK_AGENT_SEND_TOOL_CALL", "1");

    let config = every_hook(base_config(home.path(), cwd.path()), &hook, Variant::Sync);
    let mut session = launch(config, SessionStart::New).await;
    run_turn(&mut session, "read the config").await;
    wait_for_lines(&log, "post_agent_response|", 1).await;
    run_turn(&mut session, "read it again").await;
    wait_for_lines(&log, "post_agent_response|", 2).await;
    session.handle.shutdown().await.unwrap();

    let mut expected = vec![plain("session_start")];
    expected.extend(tool_turn());
    expected.extend(tool_turn());
    expected.push(plain("session_end"));
    assert_eq!(read_logged(&log), expected);
}

#[tokio::test]
#[serial]
async fn a_tool_first_seen_already_failed_runs_both_tool_hooks_once() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let log = home.path().join("hooks.log");
    let hook = write_recording_hook(home.path(), &log);
    let _tool = EnvGuard::set("MOCK_AGENT_SEND_FAILED_TOOL_CALL", "1");

    let config = NoriConfig {
        pre_tool_call_hooks: vec![hook.clone()],
        post_tool_call_hooks: vec![hook],
        ..base_config(home.path(), cwd.path())
    };
    let mut session = launch(config, SessionStart::New).await;
    run_turn(&mut session, "run the tests").await;
    session.handle.shutdown().await.unwrap();

    let id = "failed-tool-call-001";
    let args = r#"{"command":"cargo test"}"#;
    assert_eq!(
        read_logged(&log),
        vec![
            tool(
                "pre_tool_call",
                [id, "Running tests", "execute", args, "~", "~"]
            ),
            tool(
                "post_tool_call",
                [
                    id,
                    "Running tests",
                    "execute",
                    args,
                    "failed",
                    r#"{"exit_code":1}"#
                ],
            ),
        ]
    );
}

#[tokio::test]
#[serial]
async fn cancelling_a_turn_reports_its_unfinished_tool_as_cancelled() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let log = home.path().join("hooks.log");
    let hook = write_recording_hook(home.path(), &log);
    let _tool = EnvGuard::set("MOCK_AGENT_SEND_PENDING_TOOL_CALL", "1");
    let _stream = EnvGuard::set("MOCK_AGENT_STREAM_UNTIL_CANCEL", "1");

    let config = NoriConfig {
        pre_tool_call_hooks: vec![hook.clone()],
        post_tool_call_hooks: vec![hook],
        ..base_config(home.path(), cwd.path())
    };
    let mut session = launch(config, SessionStart::New).await;
    let request_id = submit(&session, "watch the files").await;
    wait_for_line(&log, "pre_tool_call|").await;
    session.handle.cancel().await.unwrap();
    wait_for_response(&mut session, request_id).await;
    wait_for_line(&log, "post_tool_call|").await;
    session.handle.shutdown().await.unwrap();

    let id = "pending-tool-call-001";
    let args = r#"{"command":"watch"}"#;
    assert_eq!(
        read_logged(&log),
        vec![
            tool(
                "pre_tool_call",
                [id, "Watching files", "execute", args, "~", "~"]
            ),
            tool(
                "post_tool_call",
                [id, "Watching files", "execute", args, "cancelled", "~"],
            ),
        ]
    );
}

#[tokio::test]
#[serial]
async fn a_tool_known_only_from_its_permission_request_runs_pre_tool_call() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let log = home.path().join("hooks.log");
    let hook = write_recording_hook(home.path(), &log);
    let _permission = EnvGuard::set("MOCK_AGENT_REQUEST_PERMISSION", "1");

    let config = NoriConfig {
        approval_policy: AskForApproval::Never,
        pre_tool_call_hooks: vec![hook.clone()],
        post_tool_call_hooks: vec![hook],
        ..base_config(home.path(), cwd.path())
    };
    let mut session = launch(config, SessionStart::New).await;
    run_turn(&mut session, "say hello").await;
    session.handle.shutdown().await.unwrap();

    // The agent never reports the call finished, so no post_tool_call runs.
    assert_eq!(
        read_logged(&log),
        vec![tool(
            "pre_tool_call",
            [
                "permission-test-001",
                "Execute shell command",
                "execute",
                r#"{"command":"echo","args":["Hello from permission test"]}"#,
                "~",
                "~",
            ],
        )]
    );
}

#[tokio::test]
#[serial]
async fn context_from_a_tool_hook_reaches_the_agent_once_with_the_next_prompt() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let prompts = home.path().join("prompts.jsonl");
    let hook = write_counting_context_hook(home.path());
    let _tool = EnvGuard::set("MOCK_AGENT_SEND_TOOL_CALL", "1");
    let _log = EnvGuard::set("MOCK_AGENT_FULL_PROMPT_LOG", &prompts.display().to_string());

    let config = NoriConfig {
        post_tool_call_hooks: vec![hook],
        ..base_config(home.path(), cwd.path())
    };
    let mut session = launch(config, SessionStart::New).await;
    run_turn(&mut session, "read the config").await;
    run_turn(&mut session, "what changed?").await;
    run_turn(&mut session, "anything else?").await;
    session.handle.shutdown().await.unwrap();

    let delivered = read_lines(&prompts);
    let contexts: Vec<Vec<&str>> = delivered
        .iter()
        .map(|prompt| {
            ["tool context 1", "tool context 2"]
                .into_iter()
                .filter(|context| prompt.contains(context))
                .collect()
        })
        .collect();
    assert_eq!(
        contexts,
        vec![vec![], vec!["tool context 1"], vec!["tool context 2"]],
        "{delivered:?}"
    );
}

#[tokio::test]
#[serial]
async fn async_hooks_run_for_every_event() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let log = home.path().join("hooks.log");
    let hook = write_recording_hook(home.path(), &log);
    let _tool = EnvGuard::set("MOCK_AGENT_SEND_TOOL_CALL", "1");

    let config = every_hook(base_config(home.path(), cwd.path()), &hook, Variant::Async);
    let mut session = launch(config, SessionStart::New).await;
    run_turn(&mut session, "read the config").await;
    wait_for_line(&log, "post_agent_response|").await;
    session.handle.shutdown().await.unwrap();

    let mut expected: Vec<String> = [plain("session_start"), plain("session_end")]
        .into_iter()
        .chain(tool_turn())
        .map(|logged| format!("{logged:?}"))
        .collect();
    let mut logged: Vec<String> = read_logged(&log)
        .into_iter()
        .map(|logged| format!("{logged:?}"))
        .collect();
    expected.sort();
    logged.sort();
    assert_eq!(logged, expected);
}

#[tokio::test]
#[serial]
async fn replayed_history_runs_no_turn_hooks_and_the_next_turn_runs_them_all() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let log = home.path().join("hooks.log");
    let hook = write_recording_hook(home.path(), &log);
    let _load = EnvGuard::set("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1");
    let _replay = EnvGuard::set("MOCK_AGENT_LOAD_SESSION_NOTIFICATION_COUNT", "3");
    let _tool = EnvGuard::set("MOCK_AGENT_SEND_TOOL_CALL", "1");

    let config = every_hook(base_config(home.path(), cwd.path()), &hook, Variant::Sync);
    let mut session = launch(
        config,
        SessionStart::Resume(SessionResume {
            acp_session_id: Some("saved-session".to_string()),
            transcript: None,
        }),
    )
    .await;
    run_turn(&mut session, "read the config").await;
    wait_for_line(&log, "post_agent_response|").await;
    session.handle.shutdown().await.unwrap();

    let mut expected = vec![plain("session_start")];
    expected.extend(tool_turn());
    expected.push(plain("session_end"));
    assert_eq!(read_logged(&log), expected);
}
