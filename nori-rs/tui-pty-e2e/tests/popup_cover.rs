//! A popup taller than the free rows under the prompt is drawn over the
//! transcript instead of scrolling it away. Closing the popup puts the
//! covered rows back, and history that arrives while the popup is open lands
//! once, in order, above the prompt.

use std::time::Duration;
use std::time::Instant;
use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

const MENU_ROW: &str = "/approvals";
const POPUP_TEXT: &[&str] = &["/approvals", "/settings", "choose what model"];
const RUNNING: &str = "esc to interrupt";
/// Slow enough that the stream is still running across the popup steps.
const CHUNK_DELAY_MS: &str = "300";

fn spawn(config: SessionConfig) -> TuiSession {
    let mut session = TuiSession::spawn_with_config(24, 80, config).expect("spawn");
    session.wait_until_ready().expect("TUI should start");
    std::thread::sleep(TIMEOUT_INPUT);
    session
}

fn rows(prefix: &str, count: i32) -> Vec<String> {
    (1..=count).map(|n| format!("{prefix} {n:02}")).collect()
}

fn paragraphs(rows: &[String]) -> String {
    rows.iter().map(|row| format!("{row}\n\n")).collect()
}

fn streamed(rows: &[String]) -> SessionConfig {
    SessionConfig::new()
        .with_mock_response_streamed(paragraphs(rows), 6)
        .with_agent_env("MOCK_AGENT_RESPONSE_CHUNK_DELAY_MS", CHUNK_DELAY_MS)
}

fn open_menu(session: &mut TuiSession) {
    session.send_str("/").unwrap();
    session
        .wait_for_text(MENU_ROW, TIMEOUT)
        .expect("the / menu opens");
    session.settled_screen();
}

fn close_menu(session: &mut TuiSession) {
    session
        .press(
            Key::Escape,
            |screen| !screen.contains(MENU_ROW),
            "Escape closes the menu",
        )
        .unwrap();
    session.send_key(Key::Backspace).unwrap();
    session
        .wait_for(
            |screen| screen.lines().any(|line| line.trim() == "〉"),
            TIMEOUT,
        )
        .expect("the composer is empty again");
    session.settled_screen();
}

fn wait_for_screen_mode(session: &mut TuiSession, full_screen: bool) {
    let deadline = Instant::now() + TIMEOUT;
    while session.is_alternate_screen() != full_screen {
        assert!(
            Instant::now() < deadline,
            "Ctrl+L should switch the view:\n{}",
            session.screen_contents()
        );
        session.settle(Duration::from_millis(50));
    }
    session.settled_screen();
}

fn assert_streaming_under_menu(session: &TuiSession, newest: &str) {
    let screen = session.screen_contents();
    assert!(
        screen.contains(RUNNING) && screen.contains(MENU_ROW) && !screen.contains(newest),
        "the menu is open while the stream is still running:\n{screen}"
    );
}

fn wait_for_turn_end(session: &mut TuiSession) {
    session
        .wait_for(|screen| !screen.contains(RUNNING), TIMEOUT)
        .expect("the turn finishes");
    session.settled_screen();
}

/// The newest `at_least` rows of `expected` (or more) are in the terminal,
/// each exactly once and in order, and the newest is the last text above the
/// prompt. The emulator drops rows scrolled out of a scroll region (real
/// terminals keep them in scrollback), so older rows may be absent.
fn assert_newest_rows_once_in_order(history: &str, expected: &[String], at_least: usize) {
    let lines: Vec<&str> = history.lines().map(str::trim).collect();
    let counts: Vec<usize> = expected
        .iter()
        .map(|row| {
            lines
                .iter()
                .filter(|line| line.contains(row.as_str()))
                .count()
        })
        .collect();
    assert!(
        counts.iter().all(|count| *count <= 1),
        "a row is repeated:\n{history}"
    );
    let first_present = counts
        .iter()
        .position(|count| *count == 1)
        .unwrap_or(expected.len());
    assert!(
        expected.len() - first_present >= at_least
            && counts[first_present..].iter().all(|count| *count == 1),
        "the newest {at_least} rows are all in the terminal:\n{history}"
    );
    let positions: Vec<usize> = expected[first_present..]
        .iter()
        .map(|row| {
            lines
                .iter()
                .position(|line| line.contains(row.as_str()))
                .unwrap()
        })
        .collect();
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "streamed rows are out of order:\n{history}"
    );
    let newest = *positions.last().unwrap();
    let prompt = lines
        .iter()
        .rposition(|line| line.starts_with('〉'))
        .unwrap_or_else(|| panic!("the prompt is missing:\n{history}"));
    assert!(
        newest < prompt && lines[newest + 1..prompt].iter().all(|line| line.is_empty()),
        "the newest row is the last text above the prompt:\n{history}"
    );
}

fn assert_no_popup_text(history: &str) {
    for text in POPUP_TEXT {
        assert!(
            !history.contains(text),
            "popup text {text:?} was left in the terminal:\n{history}"
        );
    }
}

#[test]
fn closing_a_tall_popup_puts_the_covered_transcript_back() {
    let answer = rows("ledger row", 12);
    let mut session = spawn(SessionConfig::new().with_mock_response(paragraphs(&answer)));
    session.submit_input("read the ledger").unwrap();
    session
        .wait_for_text(answer.last().unwrap(), TIMEOUT)
        .expect("the answer lands");
    wait_for_turn_end(&mut session);
    let before = session.history_contents();

    open_menu(&mut session);
    close_menu(&mut session);

    assert_eq!(
        session.history_contents(),
        before,
        "the screen and scrollback are as they were before the popup"
    );
}

#[test]
fn rows_streamed_while_a_popup_is_open_land_once_in_order() {
    let answer = rows("stream row", 12);
    let mut session = spawn(streamed(&answer));
    session.submit_input("stream the rows").unwrap();
    session
        .wait_for_text(&answer[5], TIMEOUT)
        .expect("the stream fills the screen");

    open_menu(&mut session);
    assert_streaming_under_menu(&session, answer.last().unwrap());
    wait_for_turn_end(&mut session);
    close_menu(&mut session);

    let history = session.history_contents();
    assert_no_popup_text(&history);
    assert_newest_rows_once_in_order(&history, &answer, 8);
}

#[test]
fn toggling_the_screen_mid_stream_with_a_popup_open_keeps_every_row_once() {
    let answer = rows("tide row", 12);
    let mut session = spawn(streamed(&answer));
    session.submit_input("stream the tide").unwrap();
    session
        .wait_for_text(&answer[5], TIMEOUT)
        .expect("the stream fills the screen");

    open_menu(&mut session);
    session.send_key(Key::Ctrl('l')).unwrap();
    wait_for_screen_mode(&mut session, true);
    session.send_key(Key::Ctrl('l')).unwrap();
    wait_for_screen_mode(&mut session, false);
    assert_streaming_under_menu(&session, answer.last().unwrap());

    close_menu(&mut session);
    wait_for_turn_end(&mut session);

    let history = session.history_contents();
    assert_no_popup_text(&history);
    assert_newest_rows_once_in_order(&history, &answer, 8);
}
