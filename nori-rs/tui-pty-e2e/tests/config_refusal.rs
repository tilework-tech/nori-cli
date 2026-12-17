//! When the agent refuses a model change, the terminal that asked shows the
//! agent's reason in one readable line, and the model stays as it was.

use std::time::Duration;
use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

const REASON: &str = "Rate limit reached for synthetic-fast; try again in 20s";

fn refuse_with_reason(binary: &'static str) {
    let mut config = SessionConfig::new().with_agent_env(
        "MOCK_AGENT_CONFIG_REFUSAL_JSON",
        format!(r#"{{"code":-32603,"message":"Internal error","data":{{"details":"{REASON}"}}}}"#),
    );
    config.binary = binary;
    let mut session = TuiSession::spawn_with_config(30, 100, config).expect("spawn");
    session.wait_until_ready().expect("TUI starts");
    std::thread::sleep(TIMEOUT_INPUT);

    session.submit_input("/model").unwrap();
    session
        .wait_for_text("Mock Fast Model", TIMEOUT)
        .expect("the model picker opens");
    session.send_key(Key::Down).unwrap();
    session.settle(Duration::from_millis(300));
    session.send_key(Key::Enter).unwrap();
    session
        .wait_for_text(REASON, TIMEOUT)
        .expect("the agent's reason is shown");
    let screen = session.settled_screen();
    let line = screen
        .lines()
        .find(|line| line.contains(REASON))
        .unwrap()
        .trim()
        .to_string();
    assert_eq!(
        line,
        format!("■ Couldn't switch Model to Mock Fast Model: {REASON}")
    );
    assert!(
        !screen.contains("Internal error") && !screen.contains("\"details\""),
        "no raw error envelope:\n{screen}"
    );

    session.send_key(Key::Escape).unwrap();
    session.settle(Duration::from_millis(300));
    session.submit_input("/model").unwrap();
    session
        .wait_for_text("Mock Default Model (current)", TIMEOUT)
        .expect("the model stays as it was");
}

#[test]
fn nori_shows_why_the_agent_refused_a_model_change() {
    refuse_with_reason("nori");
}

#[test]
fn nori_tui_shows_why_the_agent_refused_a_model_change() {
    refuse_with_reason("nori-tui");
}
