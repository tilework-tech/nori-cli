//! `nori --agent-command` runs a local ACP agent for one invocation.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;

use pretty_assertions::assert_eq;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TuiSession;

const AGENT_COMMAND: &str = r#"fixture-agent acp "two words""#;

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

/// Run `nori` with `args` in `home`, where `fixture-agent` is on `PATH`.
fn launch(home: &Path, args: &[&str]) -> TuiSession {
    let config = SessionConfig::new()
        .with_command_args(args.iter().copied())
        .with_cwd(home)
        .with_nori_home(home)
        .with_extra_path(home.join("bin"))
        .with_agent_env("AGENT_FIXTURE_BIN", mock_agent().display().to_string())
        .with_agent_env("AGENT_ARGV_LOG", home.join("argv.log").to_string_lossy())
        .with_mock_response("Reply from the fixture agent");
    TuiSession::spawn_with_config(40, 160, config).unwrap()
}

#[test]
fn the_terminal_runs_the_command_and_can_resume_it_without_saving_it() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().canonicalize().unwrap();
    let saved_config =
        format!("agent = \"mock-model\"\n[projects.{folder:?}]\ntrust_level = \"trusted\"\n");
    std::fs::write(folder.join("config.toml"), &saved_config).unwrap();
    let agent = folder.join("bin/fixture-agent");
    std::fs::create_dir(folder.join("bin")).unwrap();
    std::fs::write(
        &agent,
        r#"#!/bin/sh
for argument in "$@"; do printf '[%s]\n' "$argument"; done >> "$AGENT_ARGV_LOG"
exec "$AGENT_FIXTURE_BIN"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut session = launch(&folder, &["--agent-command", AGENT_COMMAND]);
    session.wait_until_ready().unwrap();
    session.submit_input("hello").unwrap();
    session
        .wait_for_text("Reply from the fixture agent", TIMEOUT)
        .unwrap();
    session.settled_screen();
    session.submit_input("/exit").unwrap();
    session.wait_for_text("nori resume", TIMEOUT).unwrap();
    let screen = session.settled_screen();
    let resume = screen
        .lines()
        .find(|line| line.starts_with("nori resume "))
        .unwrap()
        .trim_end();
    let id = resume
        .strip_prefix("nori resume ")
        .and_then(|rest| rest.strip_suffix(r#" --agent-command "fixture-agent acp 'two words'""#))
        .unwrap_or_else(|| panic!("the resume command must bring the agent back: {resume}"));
    assert_eq!(
        std::fs::read_to_string(folder.join("argv.log")).unwrap(),
        "[acp]\n[two words]\n"
    );

    let mut resumed = launch(
        &folder,
        &[
            "resume",
            id,
            "--agent-command",
            "fixture-agent acp 'two words'",
        ],
    );
    resumed.wait_until_ready().unwrap();
    resumed.submit_input("again").unwrap();
    resumed
        .wait_for(
            |screen| screen.matches("Reply from the fixture agent").count() >= 2,
            TIMEOUT,
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.join("argv.log")).unwrap(),
        "[acp]\n[two words]\n[acp]\n[two words]\n"
    );
    drop(resumed);

    let mut other = launch(
        &folder,
        &["resume", id, "--agent-command", "fixture-agent other"],
    );
    other
        .wait_for_text("was recorded with agent `fixture-agent-", TIMEOUT)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.join("config.toml")).unwrap(),
        saved_config
    );
}
