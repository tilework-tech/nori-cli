//! Agents described by registry metadata, started from the ordinary `/agent`
//! picker. Every program on `PATH` is a stand-in that runs the mock agent.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;

use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TuiSession;

fn mock_agent() -> PathBuf {
    std::env::var_os("MOCK_ACP_AGENT_BIN").map_or_else(
        || {
            std::env::current_exe()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("mock_acp_agent")
        },
        PathBuf::from,
    )
}

fn program(bin: &Path, name: &str, script: &str) {
    let path = bin.join(name);
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn launch(bin: &Path) -> TuiSession {
    let mut config = SessionConfig::new()
        .with_extra_path(bin.to_owned())
        .with_agent_env("FIXTURE_BIN", mock_agent().display().to_string())
        .with_agent_env("FIXTURE_LOG", bin.join("calls").display().to_string())
        .with_agent_env("npm_config_cache", bin.join("npm").display().to_string())
        .with_mock_response("Reply from the catalog agent");
    // The developer's own copies must not answer for the stand-ins.
    config.exclude_binaries.push("goose".into());
    config.exclude_binaries.push("kimi".into());
    let mut session = TuiSession::spawn_with_config(40, 140, config).unwrap();
    session.wait_until_ready().unwrap();
    session
}

fn pick(session: &mut TuiSession, name: &str) {
    session.submit_input("/agent").unwrap();
    session.wait_for_text("Select agent", TIMEOUT).unwrap();
    let focused = |screen: &str| {
        screen
            .lines()
            .any(|line| line.contains('›') && line.contains(name))
    };
    for _ in 0..30 {
        if focused(&session.settled_screen()) {
            session.send_key(Key::Enter).unwrap();
            return;
        }
        session.send_key(Key::Down).unwrap();
    }
    panic!("{name} is not in the picker: {}", session.screen_contents());
}

fn start_and_prompt(session: &mut TuiSession, name: &str) {
    session
        .wait_for_text("Start a new session", TIMEOUT)
        .unwrap_or_else(|_| panic!("{}", session.screen_contents()));
    session.send_key(Key::Enter).unwrap();
    session
        .wait_for_text(
            &format!("Started new conversation with agent: {name}"),
            TIMEOUT,
        )
        .unwrap();
    session.submit_input("hello").unwrap();
    session
        .wait_for_text("Reply from the catalog agent", TIMEOUT)
        .unwrap();
}

#[test]
fn an_installed_agent_starts_from_path_without_a_download() {
    let bin = tempfile::tempdir().unwrap();
    program(
        bin.path(),
        "goose",
        "#!/bin/sh\necho \"goose $*\" >> \"$FIXTURE_LOG\"\nexec \"$FIXTURE_BIN\"\n",
    );
    let mut session = launch(bin.path());

    pick(&mut session, "goose");
    start_and_prompt(&mut session, "goose");

    assert!(!session.screen_contents().contains("Downloading"));
    assert_eq!(
        std::fs::read_to_string(bin.path().join("calls")).unwrap(),
        "goose acp\n"
    );
}

/// The first start says what is downloaded, waits for it however long it
/// takes, and only then starts the agent.
#[test]
fn an_agent_that_is_not_installed_is_downloaded_first() {
    let bin = tempfile::tempdir().unwrap();
    program(
        bin.path(),
        "npx",
        r#"#!/bin/sh
echo "npx $*" >> "$FIXTURE_LOG"
case "$*" in *--package=*) sleep 1; exit 0;; esac
exec "$FIXTURE_BIN"
"#,
    );
    let mut session = launch(bin.path());

    pick(&mut session, "Kimi Code");
    session
        .wait_for(
            |screen| {
                screen.contains("Downloading Kimi Code")
                    && screen.contains("from npm (@moonshot-ai/kimi-code)")
            },
            TIMEOUT,
        )
        .unwrap_or_else(|_| panic!("{}", session.screen_contents()));
    start_and_prompt(&mut session, "Kimi Code");

    let calls = std::fs::read_to_string(bin.path().join("calls")).unwrap();
    let calls: Vec<&str> = calls.lines().collect();
    assert!(calls[0].contains("--package=@moonshot-ai/kimi-code@"));
    assert!(calls.last().unwrap().ends_with(" acp"), "{calls:?}");
}

/// Moving on to another agent during a download leaves that agent's picker
/// alone when the download would have ended.
#[test]
fn an_abandoned_download_does_not_disturb_the_next_agent() {
    let bin = tempfile::tempdir().unwrap();
    program(
        bin.path(),
        "npx",
        r#"#!/bin/sh
case "$*" in *--package=*)
  while [ ! -e "$FIXTURE_LOG.release" ]; do sleep 0.1; done
  exit 0;;
esac
echo "npx $*" >> "$FIXTURE_LOG"
exec "$FIXTURE_BIN"
"#,
    );
    let mut session = launch(bin.path());
    pick(&mut session, "Kimi Code");
    session
        .wait_for_text("Downloading Kimi Code", TIMEOUT)
        .unwrap();

    pick(&mut session, "Mock ACP Alt");
    session
        .wait_for_text("Start a new session", TIMEOUT)
        .unwrap();
    std::fs::write(bin.path().join("calls.release"), "").unwrap();
    // Long enough for the ended download to have asked for the host's slot.
    std::thread::sleep(std::time::Duration::from_secs(1));
    start_and_prompt(&mut session, "Mock ACP Alt");

    assert!(
        !bin.path().join("calls").exists(),
        "the abandoned agent never starts"
    );
}
