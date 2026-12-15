use std::time::Duration;
use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

#[test]
#[cfg(target_os = "linux")]
fn live_thought_includes_the_second_line_before_the_answer() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_mock_response("Reply done")
        .with_agent_env(
            "MOCK_AGENT_THOUGHT",
            "Reading the config loader before changing the default.\nThen the tests.",
        )
        .with_agent_env("MOCK_AGENT_THOUGHT_DELAY_MS", "3000");
    let mut session = TuiSession::spawn_with_config(24, 100, config).expect("spawn nori");
    session.wait_until_ready().expect("composer");
    std::thread::sleep(TIMEOUT_INPUT);
    session.send_str("change the default").unwrap();
    std::thread::sleep(TIMEOUT_INPUT);
    session.send_key(Key::Enter).unwrap();

    session
        .wait_for(
            |screen| {
                screen.contains("│ Then the tests.")
                    && screen.contains("esc to interrupt")
                    && !screen.contains("Reply done")
            },
            Duration::from_secs(10),
        )
        .expect("the second line is visible while thinking");
    session
        .wait_for_text("Reply done", TIMEOUT)
        .expect("the turn completes");
}

#[test]
#[cfg(target_os = "linux")]
fn thought_text_stays_in_history_after_the_turn_once() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_mock_response("Reply done")
        .with_agent_env(
            "MOCK_AGENT_THOUGHT",
            "**Reading the config loader**\n\nThe loader merges three sources.",
        );
    let mut session = TuiSession::spawn_with_config(24, 100, config).expect("spawn nori");
    session.wait_until_ready().expect("composer");
    std::thread::sleep(TIMEOUT_INPUT);
    session.send_str("change the default").unwrap();
    std::thread::sleep(TIMEOUT_INPUT);
    session.send_key(Key::Enter).unwrap();

    session
        .wait_for_text("Reply done", TIMEOUT)
        .expect("the turn completes");
    session
        .wait_for_text("│ The loader merges three sources.", TIMEOUT)
        .expect("the thought block stays in history");
    let screen = session.screen_contents();
    assert_eq!(
        screen.matches("The loader merges three sources.").count(),
        1,
        "{screen}"
    );
    assert!(
        screen.find("│ Reading the config loader") < screen.find("Reply done"),
        "{screen}"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn settings_can_hide_and_restore_an_active_thought() {
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_mock_response("Reply done")
        .with_agent_env("MOCK_AGENT_THOUGHT", "Considering.\n\nInspecting inputs.")
        .with_agent_env("MOCK_AGENT_THOUGHT_DELAY_MS", "6000");
    let mut session = TuiSession::spawn_with_config(30, 110, config).expect("spawn nori");
    session.wait_until_ready().unwrap();
    session.submit_input("check inputs").unwrap();
    session
        .wait_for_text("│ Inspecting inputs.", TIMEOUT)
        .unwrap();
    for (before, after) in [("on", "off"), ("off", "on")] {
        session.submit_input("/settings").unwrap();
        session
            .wait_for_text(&format!("Thoughts in History ({before})"), TIMEOUT)
            .unwrap();
        assert!(!session.screen_contents().contains("Resize Reflow"));
        session.send_key(Key::Enter).unwrap();
        session
            .wait_for_text(&format!("Thoughts in History ({after})"), TIMEOUT)
            .unwrap();
        session.send_key(Key::Escape).unwrap();
        session
            .wait_for(
                |screen| {
                    screen.contains("esc to interrupt")
                        && screen.contains("│ Inspecting inputs.") == (after == "on")
                },
                TIMEOUT,
            )
            .unwrap();
    }
    session.wait_for_text("Reply done", TIMEOUT).unwrap();
    assert_eq!(
        session
            .screen_contents()
            .matches("Inspecting inputs.")
            .count(),
        1
    );
}
