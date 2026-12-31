//! An agent that wakes on its own may never say that its turn ended, and any
//! agent can pause in the middle of a line. The text that arrived must show.

use std::time::Duration;

use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

/// Send `arrived`, then stay silent for longer than the test waits.
fn silent_after(arrived: &str) -> TuiSession {
    let reply = format!("{arrived}{}", " and the rest".repeat(arrived.len()));
    let mut session = TuiSession::spawn_with_config(
        24,
        100,
        SessionConfig::new()
            .with_mock_response_streamed(reply, arrived.chars().count())
            .with_agent_env("MOCK_AGENT_RESPONSE_CHUNK_DELAY_MS", "60000"),
    )
    .expect("spawn");
    session.wait_until_ready().expect("TUI should start");
    std::thread::sleep(TIMEOUT_INPUT);
    session.submit_input("how do we connect it").unwrap();
    session
}

#[test]
fn the_unfinished_last_line_shows_when_the_agent_goes_quiet() {
    let mut session =
        silent_after("How do you want to connect it?\n\n1. Nori Sessions\n2. Something else");
    session
        .wait_for_text("2. Something else", TIMEOUT)
        .expect("the last list item");
}

#[test]
fn an_open_table_shows_when_the_agent_goes_quiet() {
    let mut session = silent_after("Status\n\n| Mark | Step |\n|---|---|\n| done | Tests pass |");
    session
        .wait_for(|screen| screen.contains("Tests pass"), TIMEOUT)
        .expect("the table");
    session.settle(Duration::from_millis(500));
    assert_eq!(
        session.screen_contents().matches("Tests pass").count(),
        1,
        "{}",
        session.screen_contents()
    );
}

/// The agent speaks without a prompt, and nothing tells that it is done.
#[test]
fn text_from_an_agent_that_woke_on_its_own_shows() {
    let mut session = TuiSession::spawn_with_config(
        24,
        100,
        SessionConfig::new().with_agent_env("MOCK_AGENT_NEW_SESSION_NOTIFICATION", "1"),
    )
    .expect("spawn");
    session
        .wait_for_text("new session setup notification", TIMEOUT)
        .expect("the agent's words");
}
