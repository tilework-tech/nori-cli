#![cfg(unix)]

//! `[tui] branding = false` and a custom `loading_message`, driven from launch
//! through the gated agent start, the ready session, and exit.

use std::path::Path;

use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

/// A config whose only agent waits for `gate` to exist before it starts.
fn gated_config(tui: &str, agent_extra: &str, gate: &Path) -> String {
    let mock = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("mock_acp_agent");
    assert!(mock.exists(), "missing mock agent: {}", mock.display());
    format!(
        r#"agent = "goose"
[tui]
{tui}

[[agents]]
name = "Goose"
slug = "goose"
{agent_extra}
[agents.distribution.local]
command = "/bin/sh"
args = ["-c", 'while [ ! -f "$1" ]; do sleep 0.01; done; exec "$2"', "goose", {gate:?}, {mock:?}]
"#,
    )
}

/// `agent` is the name passed to `--agent`; the registry matches it without
/// regard to case.
fn spawn(config: String, agent: &str) -> TuiSession {
    TuiSession::spawn_with_config(
        30,
        100,
        SessionConfig::new()
            .with_agent(agent.to_string())
            .with_mock_response("Hello from Goose")
            .with_config_toml(config),
    )
    .unwrap()
}

#[test]
fn the_agents_loading_message_shows_until_the_session_is_ready() {
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("ready");
    let mut session = spawn(
        gated_config(
            "loading_message = \"Starting agent…\"",
            "loading_message = \"\"\"\nStarting Goose over ACP…\nExtensions are loading.\"\"\"",
            &gate,
        ),
        "Goose",
    );

    session
        .wait_for(
            |screen| {
                screen.contains("Starting Goose over ACP…")
                    && screen.contains("Extensions are loading.")
            },
            TIMEOUT,
        )
        .expect("both lines of the agent's loading message show while it starts");
    let loading = session.screen_contents();
    assert!(
        !loading.contains("Preparing Goose") && !loading.contains("Starting agent…"),
        "the agent's own message replaces the default and the global one:\n{loading}"
    );

    std::fs::write(&gate, "ready").unwrap();
    session
        .wait_for(
            |screen| {
                screen.contains("Mock Default Model") && !screen.contains("Extensions are loading.")
            },
            TIMEOUT,
        )
        .expect("the loading message clears once the session is ready");
    session.settle(std::time::Duration::from_millis(300));
    let history = session.history_contents();
    assert!(
        !history.contains("Starting Goose over ACP…"),
        "the loading message is not kept in scrollback:\n{history}"
    );
}

/// Linux only, like the other exit card tests: the macOS PTY closes as soon
/// as the TUI exits, before the exit card can be read.
#[test]
#[cfg(target_os = "linux")]
fn unbranded_cards_drop_the_nori_cli_name_from_launch_to_exit() {
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("ready");
    let mut session = spawn(gated_config("branding = false", "", &gate), "goose");

    session
        .wait_for_text("Preparing Goose…", TIMEOUT)
        .expect("without a loading message the default line shows");
    let starting = session.screen_contents();
    assert!(
        !starting.contains("nori CLI"),
        "the welcome card shows no Nori wordmark while the agent starts:\n{starting}"
    );
    std::fs::write(&gate, "ready").unwrap();
    session
        .wait_for_text("Mock Default Model", TIMEOUT)
        .expect("the session becomes ready");
    session.settle(std::time::Duration::from_millis(300));
    let welcome = session.screen_contents();
    assert!(
        welcome.lines().any(|line| line.trim() == "Goose"),
        "the welcome card is titled with the agent name:\n{welcome}"
    );

    session.submit_input("hello").unwrap();
    session
        .wait_for_text("Hello from Goose", TIMEOUT)
        .expect("the prompt is answered");
    session.settled_screen();
    std::thread::sleep(TIMEOUT_INPUT);
    session.send_key(Key::Ctrl('d')).unwrap();
    std::thread::sleep(TIMEOUT_INPUT);
    session.send_key(Key::Ctrl('d')).unwrap();
    session
        .wait_for_text("nori resume", TIMEOUT)
        .expect("the resume command is printed");
    let screen = session.settled_screen();
    assert!(
        screen.lines().any(|line| line.trim() == "Session ended"),
        "the goodbye card says the session ended:\n{screen}"
    );
    let history = session.history_contents();
    assert!(
        !history.contains("nori CLI"),
        "no card names the Nori CLI:\n{history}"
    );
}
