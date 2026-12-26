//! `!` commands in plain `nori`: the session's host runs them in the
//! session's folder, and the command and its output show in the transcript.

use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TuiSession;

#[test]
#[cfg(target_os = "linux")]
fn a_bang_command_shows_its_output_in_the_transcript() {
    let mut session = TuiSession::spawn(24, 100).unwrap();
    session.wait_until_ready().unwrap();
    session.wait_for_text("Mock ACP options", TIMEOUT).unwrap();

    session.send_str("!echo lantern-$((6*7))").unwrap();
    session.wait_for_text("lantern-$((6*7))", TIMEOUT).unwrap();
    session.send_key(Key::Enter).unwrap();

    session
        .wait_for(
            |screen| screen.contains("Ran echo lantern-$((6*7))") && screen.contains("lantern-42"),
            TIMEOUT,
        )
        .unwrap_or_else(|_| panic!("no shell output:\n{}", session.screen_contents()));
}

#[test]
#[cfg(target_os = "linux")]
fn the_agent_learns_of_a_bang_commands_output_with_the_next_message() {
    let logs = tempfile::tempdir().unwrap();
    let log = logs.path().join("prompts");
    let config = SessionConfig::new()
        .with_agent("mock-model".to_owned())
        .with_mock_response("looking into it")
        .with_agent_env("MOCK_AGENT_FULL_PROMPT_LOG", log.to_str().unwrap());
    let mut session = TuiSession::spawn_with_config(24, 100, config).unwrap();
    session.wait_until_ready().unwrap();

    for (line, output) in [
        ("!!echo hidden-$((40+2))", "hidden-42"),
        ("!echo shown-$((40+3))", "shown-43"),
    ] {
        session.send_str(line).unwrap();
        session.wait_for_text(line, TIMEOUT).unwrap();
        session.send_key(Key::Enter).unwrap();
        session.wait_for_text(output, TIMEOUT).unwrap();
    }
    session.submit_input("fix that").unwrap();
    session.wait_for_text("looking into it", TIMEOUT).unwrap();

    let prompts = std::fs::read_to_string(&log).unwrap();
    assert!(
        prompts.contains(r"fix that\n<user_shell_commands>\n"),
        "{prompts}"
    );
    assert!(prompts.contains("shown-43"), "{prompts}");
    assert!(!prompts.contains("hidden"), "{prompts}");
    let screen = session.screen_contents();
    assert!(!screen.contains("user_shell_commands"), "{screen}");
}
