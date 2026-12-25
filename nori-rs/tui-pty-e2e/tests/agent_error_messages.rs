//! An agent's error reaches the terminal in the agent's own words, and debug
//! logging adds the payload it sent.
#![cfg(target_os = "linux")]

use std::time::Duration;
use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

const ERROR: &str = r#"{"code":-32603,"message":"Internal error","data":{"details":"No key found","hints":["set EXAMPLE_KEY"]}}"#;

fn spawn(config: SessionConfig) -> TuiSession {
    let mut session = TuiSession::spawn_with_config(30, 100, config).expect("spawn");
    session.wait_until_ready().expect("TUI starts");
    std::thread::sleep(TIMEOUT_INPUT);
    session
}

#[test]
fn a_failed_prompt_shows_the_agents_reason_without_the_payload() {
    let mut session =
        spawn(SessionConfig::new().with_agent_env("MOCK_AGENT_PROMPT_ERROR_JSON", ERROR));

    session.submit_input("Hello").unwrap();
    session
        .wait_for_text("couldn't complete the request: No key found", TIMEOUT)
        .expect("the agent's reason is shown");

    let screen = session.settled_screen();
    assert!(!screen.contains("Internal error"), "{screen}");
    assert!(!screen.contains("hints"), "{screen}");
}

#[test]
fn debug_logging_prints_the_payload_under_the_error() {
    let mut session = spawn(
        SessionConfig::new()
            .with_agent_env("MOCK_AGENT_PROMPT_ERROR_JSON", ERROR)
            .with_agent_env("RUST_LOG", "nori_tui=debug"),
    );

    session.submit_input("Hello").unwrap();
    session
        .wait_for_text(r#"set EXAMPLE_KEY"#, TIMEOUT)
        .expect("the payload is shown");

    let screen = session.settled_screen();
    let block: Vec<&str> = screen
        .lines()
        .map(str::trim_end)
        .skip_while(|line| !line.contains("No key found"))
        .skip(1)
        .skip_while(|line| line.trim().is_empty())
        .take_while(|line| line.contains('│'))
        .map(|line| line.split_once("│ ").map_or("", |(_, text)| text))
        .collect();
    let payload: serde_json::Value = serde_json::from_str(&block.join("\n"))
        .unwrap_or_else(|error| panic!("{error}: the block is not JSON:\n{screen}"));
    assert_eq!(
        payload,
        serde_json::from_str::<serde_json::Value>(ERROR).unwrap()
    );
}

#[test]
fn a_refused_new_session_shows_the_agents_reason_once() {
    let mut session = TuiSession::spawn_with_config(
        30,
        100,
        SessionConfig::new().with_agent_env("MOCK_AGENT_NEW_SESSION_ERROR_JSON", ERROR),
    )
    .expect("spawn");

    session
        .wait_for_text("No key found", TIMEOUT)
        .expect("the agent's reason is shown");

    let screen = session.settled_screen();
    assert_eq!(screen.matches("No key found").count(), 1, "{screen}");
    assert!(!screen.contains("Internal error"), "{screen}");
}

#[test]
fn debug_logging_prints_the_payload_of_a_refused_setting() {
    let mut session = spawn(
        SessionConfig::new()
            .with_agent_env("MOCK_AGENT_CONFIG_REFUSAL_JSON", ERROR)
            .with_agent_env("RUST_LOG", "nori_tui=debug"),
    );

    session.submit_input("/model").unwrap();
    session
        .wait_for_text("Mock Fast Model", TIMEOUT)
        .expect("the model picker opens");
    session.send_key(Key::Down).unwrap();
    session.settle(Duration::from_millis(300));
    session.send_key(Key::Enter).unwrap();

    session
        .wait_for_text(
            "Couldn't switch Model to Mock Fast Model: No key found",
            TIMEOUT,
        )
        .expect("the refusal is shown");
    session
        .wait_for_text("set EXAMPLE_KEY", TIMEOUT)
        .expect("the payload is shown");
}
