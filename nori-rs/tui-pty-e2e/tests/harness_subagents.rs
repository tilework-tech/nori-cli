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

#[test]
#[cfg(target_os = "linux")]
fn claude_background_subagents_stay_live_until_their_handbacks() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_agent_env(
            "MOCK_AGENT_REPLAY_UPDATES",
            fixture("claude_background_handback.jsonl"),
        );
    let mut session = TuiSession::spawn_with_config(40, 110, config).expect("spawn nori");
    session.wait_until_ready().expect("nori starts");
    std::thread::sleep(TIMEOUT_INPUT);

    // Four background sleeps launch; each launch result is only an acknowledgement.
    session
        .submit_input("run four sleeps in the background")
        .unwrap();
    session
        .wait_for_text("subagents · 4 working", Duration::from_secs(10))
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
    let launched = session.screen_contents();
    assert!(!launched.contains("Async agent launched"), "{launched}");
    for task in ["Sleep 10s ·", "Sleep 30s ·", "Sleep 60s ·", "Sleep 110s ·"] {
        assert!(
            !launched.contains(task),
            "no completion cell yet: {launched}"
        );
    }

    // Each child ends once, with its own hand-back report, and the turn ends cleanly.
    session
        .wait_for_text("All four sleepers finished.", Duration::from_secs(15))
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
    let screen = session.screen_contents();
    for seconds in [10, 30, 60, 110] {
        let report = format!("Slept {seconds} seconds.");
        assert_eq!(screen.matches(&report).count(), 1, "{report}\n{screen}");
    }
    assert!(!screen.contains("SubagentHandback"), "{screen}");
    assert!(!screen.contains("Async agent launched"), "{screen}");
    assert!(!screen.contains("subagents ·"), "{screen}");
    assert!(
        screen.contains("Launched four sleepers; waiting on their reports."),
        "{screen}"
    );
}

/// The sanitized live Claude trace at 1/20 speed: a parent message that ends
/// without a newline shows once the next child completes, not at turn end.
#[test]
#[cfg(target_os = "linux")]
fn claude_live_trace_shows_parent_messages_between_completions() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_agent_env(
            "MOCK_AGENT_REPLAY_UPDATES",
            fixture("claude_live_staggered.jsonl"),
        )
        .with_agent_env("MOCK_AGENT_RESPONSE", "");
    let mut session = TuiSession::spawn_with_config(45, 130, config).expect("spawn nori");
    session.wait_until_ready().expect("nori starts");
    std::thread::sleep(TIMEOUT_INPUT);

    session
        .submit_input("start four staggered subagents")
        .unwrap();
    session
        .wait_for_text("CHARLIE-30 ·", Duration::from_secs(15))
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
    let midway = session.screen_contents();
    assert!(midway.contains("DELTA-10 has finished"), "{midway}");
    assert!(!midway.contains("ALPHA-110 ·"), "{midway}");
    assert!(!midway.contains("finishes.DELTA"), "{midway}");

    session
        .wait_for_text("ALPHA-110 ·", Duration::from_secs(15))
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
    let screen = session.screen_contents();
    assert!(!screen.contains("SubagentHandback"), "{screen}");
}

/// The sanitized live Codex trace at 1/20 speed: each completion prints once.
#[test]
#[cfg(target_os = "linux")]
fn codex_live_trace_prints_each_completion_once() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_agent_env(
            "MOCK_AGENT_REPLAY_UPDATES",
            fixture("codex_live_staggered.jsonl"),
        )
        .with_agent_env("MOCK_AGENT_RESPONSE", "");
    let mut session = TuiSession::spawn_with_config(45, 130, config).expect("spawn nori");
    session.wait_until_ready().expect("nori starts");
    std::thread::sleep(TIMEOUT_INPUT);

    session
        .submit_input("start four staggered subagents")
        .unwrap();
    session
        .wait_for(
            |screen| screen.contains("alpha_110") && !screen.contains("subagents ·"),
            Duration::from_secs(20),
        )
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
    let screen = session.screen_contents();
    assert!(!screen.contains("Complete subagent"), "{screen}");
    for child in ["delta_10", "charlie_30", "bravo_60", "alpha_110"] {
        assert_eq!(screen.matches(child).count(), 1, "{child}\n{screen}");
    }
}
