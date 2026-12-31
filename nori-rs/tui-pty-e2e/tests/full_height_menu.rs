//! In a small window the `/` menu covers every row. Closing it brings the
//! conversation back.

use std::time::Duration;

use pretty_assertions::assert_eq;
use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

const LAST_LINE: &str = "3. Count the gulls";

fn answer() -> String {
    format!("Pick one:\n\n1. Trim the lamp\n2. Paint the door\n{LAST_LINE}")
}

fn ask(rows: u16, config: SessionConfig) -> TuiSession {
    let mut session = TuiSession::spawn_with_config(rows, 100, config).expect("spawn");
    session.wait_until_ready().expect("TUI should start");
    std::thread::sleep(TIMEOUT_INPUT);
    session.submit_input("what should the keeper do").unwrap();
    session
}

fn open_menu(session: &mut TuiSession) {
    session.send_str("/").unwrap();
    session
        .wait_for(
            |screen| screen.contains("/agent") && !screen.contains("Pick one:"),
            TIMEOUT,
        )
        .expect("the menu covers the conversation");
}

fn close_menu(session: &mut TuiSession) {
    session.send_key(Key::Backspace).unwrap();
    session
        .wait_for(
            |screen| screen.contains(LAST_LINE) && !screen.contains("/agent"),
            TIMEOUT,
        )
        .expect("the conversation is back once the menu closes");
    session.settle(Duration::from_millis(300));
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

/// Every row count at which the menu takes the whole window, or all but one row.
#[test]
fn closing_a_menu_that_covered_the_window_shows_the_same_screen_again() {
    for rows in 9..=14 {
        let mut session = ask(rows, SessionConfig::new().with_mock_response(answer()));
        session.wait_for_text(LAST_LINE, TIMEOUT).expect("answer");
        session.settle(Duration::from_millis(500));
        let screen = session.screen_contents();
        open_menu(&mut session);
        close_menu(&mut session);
        let history = session.history_contents();
        let clears = scrollback_clears(&session);

        for _ in 0..3 {
            open_menu(&mut session);
            close_menu(&mut session);
            assert_eq!(session.screen_contents(), screen, "{rows} rows");
        }
        assert_eq!(session.history_contents(), history, "{rows} rows");
        assert_eq!(history.matches(LAST_LINE).count(), 1, "{history}");
        assert_eq!(scrollback_clears(&session), clears, "{rows} rows");
    }
}

#[test]
fn a_reply_that_arrives_behind_the_menu_shows_in_order_when_it_closes() {
    let mut session = ask(
        12,
        SessionConfig::new()
            .with_mock_response_streamed(answer(), 4)
            .with_agent_env("MOCK_AGENT_RESPONSE_CHUNK_DELAY_MS", "80"),
    );
    session
        .wait_for_text("Pick one:", TIMEOUT)
        .expect("the reply starts");
    open_menu(&mut session);
    session.settle(Duration::from_secs(3));
    close_menu(&mut session);

    let screen = session.screen_contents();
    let rows: Vec<usize> = ["1. Trim the lamp", "2. Paint the door", LAST_LINE]
        .iter()
        .map(|line| screen.find(line).expect(line))
        .collect();
    assert!(rows.is_sorted(), "{screen}");
    assert_eq!(session.history_contents().matches(LAST_LINE).count(), 1);
}

/// The menu's rows are the only place these lines are missing from, so leaving
/// must print them.
#[test]
fn leaving_from_a_menu_that_covers_the_window_keeps_the_conversation() {
    let mut session = ask(12, SessionConfig::new().with_mock_response(answer()));
    session.wait_for_text(LAST_LINE, TIMEOUT).expect("answer");
    session.settle(Duration::from_millis(500));
    open_menu(&mut session);
    session.send_str("qui").unwrap();
    session.wait_for_text("/quit", TIMEOUT).expect("the entry");
    session.send_key(Key::Enter).unwrap();
    assert!(session.wait_for_process_exit(TIMEOUT));
    session.settle(Duration::from_millis(200));

    let history = session.history_contents();
    assert_eq!(history.matches(LAST_LINE).count(), 1, "{history}");
}
