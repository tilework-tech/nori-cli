//! A session reopened with `nori resume` gets back the agent mode chosen with
//! Shift+Tab, though the agent itself starts again in its own default.
#![cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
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

/// A home whose Claude Code stand-in starts in `auto` on every launch.
fn home() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().canonicalize().unwrap();
    std::fs::write(
        folder.join("config.toml"),
        format!(
            "agent = \"claude-code\"\n[projects.{folder:?}]\ntrust_level = \"trusted\"\n\n\
             [[agents]]\nname = \"Claude Code\"\nslug = \"claude-code\"\n\
             [agents.distribution.local]\ncommand = {:?}\n\
             [agents.distribution.local.env]\n\
             MOCK_AGENT_MODES = \"auto,plan,default\"\n\
             MOCK_AGENT_ASKING_MODES = \"default\"\n",
            mock_agent().display().to_string()
        ),
    )
    .unwrap();
    (home, folder)
}

fn launch(folder: &Path, resume: Option<&str>) -> TuiSession {
    let mut config = SessionConfig::new()
        .with_agent("claude-code".into())
        .with_cwd(folder)
        .with_nori_home(folder);
    if let Some(id) = resume {
        config = config.with_subcommand("resume").with_arg(id);
    }
    let mut tui = TuiSession::spawn_with_config(30, 110, config).unwrap();
    tui.wait_until_ready().unwrap();
    tui
}

/// The agent's own mode badge, shown above the prompt.
fn badge(tui: &mut TuiSession, mode: &str) {
    let label = format!("[ {mode} ]");
    tui.wait_for(|screen| screen.contains(&label), TIMEOUT)
        .unwrap_or_else(|_| panic!("badge never showed {label}:\n{}", tui.screen_contents()));
}

/// The ID of the only session recorded under `folder`.
fn recorded_session(folder: &Path) -> String {
    let projects = std::fs::read_dir(folder.join("transcripts/by-project")).unwrap();
    let sessions = projects
        .flat_map(|project| std::fs::read_dir(project.unwrap().path().join("sessions")).unwrap())
        .map(|session| session.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    sessions[0]
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

#[test]
fn resume_restores_the_agent_mode_chosen_with_shift_tab() {
    let (_home, folder) = home();
    let mut first = launch(&folder, None);
    badge(&mut first, "auto");
    first.send_key(Key::BackTab).unwrap();
    badge(&mut first, "plan");
    std::thread::sleep(TIMEOUT_INPUT);
    first.submit_input("remember the plan").unwrap();
    first.wait_for_text("Test message 2", TIMEOUT).unwrap();
    first.settle(Duration::from_millis(500));
    drop(first);
    let id = recorded_session(&folder);

    let mut resumed = launch(&folder, Some(&id));

    badge(&mut resumed, "plan");
}
