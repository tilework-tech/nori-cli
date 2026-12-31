//! A window manager can shrink a window and grow it back within milliseconds,
//! for example while focus moves between windows. The terminal rewraps or drops
//! rows on the way, so the screen needs repair although its size is the same.

use std::time::Duration;

use pretty_assertions::assert_eq;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

const ROWS: u16 = 24;
const COLS: u16 = 100;
/// Longer than the narrow width, so a narrow terminal loses its end.
const LAST_LINE: &str =
    "3. Count the gulls on the north rail before the evening tide turns and ring the bell twice";
const HINTS: &str = "/ commands";

fn answered_session(config: SessionConfig) -> TuiSession {
    let mut session = TuiSession::spawn_with_config(ROWS, COLS, config).expect("spawn");
    session.wait_until_ready().expect("TUI should start");
    std::thread::sleep(TIMEOUT_INPUT);
    session.submit_input("what should the keeper do").unwrap();
    session.wait_for_text(LAST_LINE, TIMEOUT).expect("answer");
    session.settle(Duration::from_millis(500));
    session
}

fn answer() -> String {
    format!("Pick one:\n\n1. Trim the lamp\n2. Paint the door\n{LAST_LINE}")
}

/// Narrow the window for `pause`, then restore its size.
fn bounce(session: &mut TuiSession, rows: u16, pause: Duration) {
    session.resize(rows, 60).unwrap();
    session.settle(pause);
    session.resize(rows, COLS).unwrap();
}

fn assert_whole_again(session: &mut TuiSession) {
    session
        .wait_for_text(LAST_LINE, TIMEOUT)
        .expect("the end of the reply is back on screen");
    session.settle(Duration::from_millis(500));
    let history = session.history_contents();
    assert_eq!(
        (
            history.matches(LAST_LINE).count(),
            history.matches(HINTS).count()
        ),
        (1, 1),
        "one reply and one composer:\n{history}"
    );
}

#[test]
fn a_window_that_shrinks_and_grows_back_at_once_keeps_its_text() {
    let mut session = answered_session(SessionConfig::new().with_mock_response(answer()));
    for _ in 0..3 {
        bounce(&mut session, ROWS, Duration::ZERO);
        assert_whole_again(&mut session);
    }
}

#[test]
fn a_window_drawn_once_at_the_smaller_size_keeps_its_text() {
    let mut session = answered_session(SessionConfig::new().with_mock_response(answer()));
    for _ in 0..3 {
        bounce(&mut session, ROWS, Duration::from_millis(40));
        assert_whole_again(&mut session);
    }
}

/// Output that lands in the middle of a reply leaves the reply in pieces.
#[test]
fn a_reply_cut_by_other_output_keeps_its_text() {
    let answer = format!("A paragraph first.\n\n{}", answer());
    // Tall enough to keep the whole conversation on screen.
    let rows = 50;
    let mut session = TuiSession::spawn_with_config(
        rows,
        COLS,
        SessionConfig::new()
            .with_mock_response_streamed(answer, 4)
            .with_agent_env("MOCK_AGENT_RESPONSE_CHUNK_DELAY_MS", "60"),
    )
    .expect("spawn");
    session.wait_until_ready().expect("TUI should start");
    std::thread::sleep(TIMEOUT_INPUT);
    session.submit_input("what should the keeper do").unwrap();
    session
        .wait_for_text("Pick one:", TIMEOUT)
        .expect("the reply streams");
    session.submit_input("/status").unwrap();
    session.wait_for_text(LAST_LINE, TIMEOUT).expect("answer");
    session.settle(Duration::from_secs(1));
    let history = session.history_contents();
    let status = history.find("Session ID").expect("the command's output");
    assert!(
        history.find("Pick one:").unwrap() < status && status < history.find(LAST_LINE).unwrap(),
        "the output is inside the reply:\n{history}"
    );

    bounce(&mut session, rows, Duration::ZERO);
    assert_whole_again(&mut session);
}

/// How often Nori told the terminal to forget its scrollback, which also holds
/// what the shell printed before Nori started.
fn scrollback_clears(session: &TuiSession) -> usize {
    session
        .raw_output()
        .windows(4)
        .filter(|bytes| bytes == b"\x1b[3J")
        .count()
}

#[test]
fn a_new_height_while_typing_keeps_the_scrollback() {
    let mut session = answered_session(SessionConfig::new().with_mock_response(answer()));
    let before = scrollback_clears(&session);
    for rows in [ROWS + 4, ROWS, ROWS + 4, ROWS] {
        session.send_str("x").unwrap();
        session.resize(rows, COLS).unwrap();
        session.settle(Duration::from_secs(3));
    }
    assert_eq!(scrollback_clears(&session), before);
}

#[test]
fn a_resize_smaller_than_one_cell_keeps_the_scrollback() {
    let mut session = answered_session(SessionConfig::new().with_mock_response(answer()));
    let before = scrollback_clears(&session);
    for width in [1003, 1001] {
        session
            .resize_with_pixels(ROWS, COLS, (width, 480))
            .unwrap();
        session.settle(Duration::from_millis(500));
    }
    assert_eq!(scrollback_clears(&session), before);
}
