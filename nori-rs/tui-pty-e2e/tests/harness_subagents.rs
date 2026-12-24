//! Harness-managed subagents shown above the composer, driven end to end:
//! the mock agent replays a sanitized Claude adapter fixture over ACP and the
//! real `nori` binary renders per-subagent rows, completion cells, and
//! coexistence with a `/delegate` CLI child session.

use std::time::Duration;
use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

fn fixture(name: &str) -> String {
    format!(
        "{}/../tui/tests/fixtures/harness_subagents/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

#[test]
#[cfg(target_os = "linux")]
fn harness_subagent_rows_completion_cell_and_delegate_coexist() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_agent_env(
            "MOCK_AGENT_REPLAY_UPDATES",
            fixture("claude_parallel.jsonl"),
        )
        .with_agent_env("MOCK_AGENT_REPLAY_HOLD", "1");
    let mut session = TuiSession::spawn_with_config(32, 110, config).expect("spawn nori");
    session.wait_until_ready().expect("nori starts");
    std::thread::sleep(TIMEOUT_INPUT);

    // Start a parent turn that replays two Claude harness subagents (one finishes, one stays working).
    session.submit_input("split this up").unwrap();
    session
        .wait_for_text("subagents · 1 working · 1 done", Duration::from_secs(10))
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
    let screen = session.screen_contents();
    // Working child is shown as its own row with ticker.
    assert!(screen.contains("general-purpose"), "{screen}");
    assert!(screen.contains("Summarize test layout"), "{screen}");
    assert!(screen.contains("ls tests"), "{screen}");
    // Finished child dropped its row and printed a completion cell with its final reply.
    assert!(screen.contains("Find auth handlers"), "{screen}");
    assert!(screen.contains("Found 3 handlers."), "{screen}");

    // Delegate a CLI-managed child session while the harness subagent strip is active.
    session
        .submit_input("/delegate mock-model inspect the parser")
        .unwrap();
    session
        .wait_for_text("you delegated to mock-model", Duration::from_secs(10))
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
    let both = session.screen_contents();
    assert!(both.contains("subagents · 1 working · 1 done"), "{both}");
    assert!(both.contains("Summarize test layout"), "{both}");

    // Cancelling the parent turn clears the foreground harness subagent rows while keeping
    // the CLI-managed /delegate child intact in /sessions.
    session.send_key(Key::Escape).unwrap();
    session
        .wait_for(
            |screen| !screen.contains("subagents ·"),
            Duration::from_secs(10),
        )
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));

    session.submit_input("/sessions").unwrap();
    session
        .wait_for(
            |screen| screen.contains("Sessions 2") && screen.contains("inspect the parser"),
            Duration::from_secs(10),
        )
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
}
