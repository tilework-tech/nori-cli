//! Harness-managed subagents shown above the composer, driven end to end:
//! the mock agent replays a sanitized Claude adapter fixture over ACP and the
//! real `nori` binary renders it.

use std::time::Duration;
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
fn harness_subagents_show_above_a_usable_composer_until_the_turn_ends() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_agent_env(
            "MOCK_AGENT_REPLAY_UPDATES",
            fixture("claude_parallel.jsonl"),
        )
        .with_agent_env("MOCK_AGENT_REPLAY_HOLD", "1");
    let mut session = TuiSession::spawn_with_config(24, 100, config).expect("spawn nori");
    session.wait_until_ready().expect("nori starts");
    std::thread::sleep(TIMEOUT_INPUT);

    session.submit_input("split this up").unwrap();
    session
        .wait_for_text("subagents · 1 working · 1 done", Duration::from_secs(10))
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
    let screen = session.screen_contents();
    assert!(screen.contains("Summarize test layout"), "{screen}");

    session.submit_input("queued follow-up").unwrap();
    session
        .wait_for_text("queued follow-up", Duration::from_secs(5))
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
    assert!(
        session.screen_contents().contains("subagents · 1 working"),
        "{}",
        session.screen_contents()
    );

    session.send_key(tui_pty_e2e::Key::Escape).unwrap();
    session
        .wait_for(
            |screen| !screen.contains("subagents ·"),
            Duration::from_secs(10),
        )
        .unwrap_or_else(|err| panic!("{err}\n{}", session.screen_contents()));
}
