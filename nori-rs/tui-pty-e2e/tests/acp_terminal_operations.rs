//! E2E tests for ACP client-side `terminal/*` methods.
//!
//! Verifies that an ACP agent delegating shell execution to Nori via
//! `terminal/create`, `terminal/output`, `terminal/wait_for_exit`,
//! `terminal/kill`, and `terminal/release` executes commands locally in the
//! session workspace and renders embedded `ToolCallContent::Terminal` output
//! in the TUI.

use std::time::Duration;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TuiSession;

#[test]
#[cfg(target_os = "linux")]
fn test_acp_terminal_run_command_and_embed_output() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_agent_env("MOCK_AGENT_TERMINAL_COMMAND", "sh")
        .with_agent_env(
            "MOCK_AGENT_TERMINAL_ARGS",
            r#"["-c", "printf 'terminal-e2e-ok'"]"#,
        )
        .with_agent_env("MOCK_AGENT_TERMINAL_EMBED", "1");

    let mut session =
        TuiSession::spawn_with_config(24, 100, config).expect("Failed to spawn in ACP mode");

    session.wait_until_ready().expect("ACP mode should start");
    session.submit_input("Run client terminal").unwrap();

    session
        .wait_for_text("Terminal exited (code=Some(0)", Duration::from_secs(10))
        .expect("Should complete client terminal execution");

    let contents = session.settled_screen();
    assert!(
        contents.contains("terminal-e2e-ok"),
        "Expected terminal output in TUI, got:\n{contents}"
    );
    assert!(
        contents.contains("Run client terminal"),
        "Expected embedded terminal tool call in TUI, got:\n{contents}"
    );
}

/// Grok Build sends its shell commands this way: one string, no `args`.
#[test]
#[cfg(target_os = "linux")]
fn test_acp_terminal_runs_command_line_without_args() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_agent_env(
            "MOCK_AGENT_TERMINAL_COMMAND",
            r#"/bin/bash -lc 'echo LINE-OK | tr A-Z a-z'"#,
        )
        .with_agent_env("MOCK_AGENT_TERMINAL_EMBED", "1");

    let mut session =
        TuiSession::spawn_with_config(24, 100, config).expect("Failed to spawn in ACP mode");

    session.wait_until_ready().expect("ACP mode should start");
    session.submit_input("Run client terminal").unwrap();

    session
        .wait_for_text("Terminal exited (code=Some(0)", Duration::from_secs(10))
        .expect("Should complete client terminal execution");
    let contents = session.settled_screen();
    assert!(
        contents.contains("line-ok"),
        "Expected terminal output in TUI, got:\n{contents}"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn test_acp_terminal_kill_preserves_output() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_agent_env("MOCK_AGENT_TERMINAL_COMMAND", "sh")
        .with_agent_env(
            "MOCK_AGENT_TERMINAL_ARGS",
            r#"["-c", "echo before-kill; sleep 30"]"#,
        )
        .with_agent_env("MOCK_AGENT_TERMINAL_KILL", "1");

    let mut session =
        TuiSession::spawn_with_config(24, 100, config).expect("Failed to spawn in ACP mode");

    session.wait_until_ready().expect("ACP mode should start");
    session.submit_input("Kill long terminal").unwrap();

    session
        .wait_for_text(
            "Terminal exited (code=None, signal=Some(\"SIGKILL\")",
            Duration::from_secs(10),
        )
        .expect("Should report SIGKILL after terminal/kill");

    let contents = session.settled_screen();
    assert!(
        contents.contains("before-kill"),
        "Expected output captured before kill, got:\n{contents}"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn test_acp_terminal_output_byte_limit() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_agent_env("MOCK_AGENT_TERMINAL_COMMAND", "sh")
        .with_agent_env(
            "MOCK_AGENT_TERMINAL_ARGS",
            r#"["-c", "printf '0123456789abcdef'"]"#,
        )
        .with_agent_env("MOCK_AGENT_TERMINAL_BYTE_LIMIT", "6");

    let mut session =
        TuiSession::spawn_with_config(24, 100, config).expect("Failed to spawn in ACP mode");

    session.wait_until_ready().expect("ACP mode should start");
    session.submit_input("Truncate terminal output").unwrap();

    session
        .wait_for_text("truncated=true): abcdef", Duration::from_secs(10))
        .expect("Should truncate from front to 6 bytes");
}
