//! In a small window the `/` menu covers every row, which moves the
//! conversation into the scrollback. Closing the menu brings it back.

use std::time::Duration;

use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

const LAST_LINE: &str = "3. Count the gulls";

#[test]
fn closing_a_menu_that_covered_the_window_shows_the_conversation_again() {
    let answer = format!("Pick one:\n\n1. Trim the lamp\n2. Paint the door\n{LAST_LINE}");
    let mut session = TuiSession::spawn_with_config(
        12,
        100,
        SessionConfig::new().with_mock_response(answer.as_str()),
    )
    .expect("spawn");
    session.wait_until_ready().expect("TUI should start");
    std::thread::sleep(TIMEOUT_INPUT);
    session.submit_input("what should the keeper do").unwrap();
    session.wait_for_text(LAST_LINE, TIMEOUT).expect("answer");
    session.settle(Duration::from_millis(500));

    session.send_str("/").unwrap();
    session
        .wait_for(
            |screen| screen.contains("/agent") && !screen.contains(LAST_LINE),
            TIMEOUT,
        )
        .expect("the menu covers the conversation");

    session.send_key(Key::Backspace).unwrap();
    session
        .wait_for(
            |screen| screen.contains(LAST_LINE) && !screen.contains("/agent"),
            TIMEOUT,
        )
        .expect("the conversation is back once the menu closes");

    session.settle(Duration::from_millis(300));
    assert_eq!(
        session.history_contents().matches(LAST_LINE).count(),
        1,
        "history is reprinted, not repeated"
    );
}
