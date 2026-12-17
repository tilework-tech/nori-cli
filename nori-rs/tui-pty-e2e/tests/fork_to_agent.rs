//! `nori resume <ID> --fork-to <AGENT>` continues a saved conversation as a
//! new, independent session. A different agent receives a carried record of
//! the parent's visible history; the same agent forks natively when it
//! advertises `session/fork`. The parent transcript is never changed.
//!
//! All conversation text is synthetic.

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

const PARENT_PROMPT: &str = "parent question about the lilac parser";
const PARENT_ANSWER: &str = "Lilac answer from the parent";

struct Workspace {
    home: tempfile::TempDir,
    cwd: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        let workspace = Self {
            home: tempfile::tempdir().expect("home"),
            cwd: tempfile::tempdir().expect("cwd"),
        };
        let cwd = std::fs::canonicalize(workspace.cwd.path()).expect("canonical cwd");
        std::fs::write(
            workspace.home.path().join("config.toml"),
            format!(
                "agent = \"mock-model\"\n\n[projects.\"{}\"]\ntrust_level = \"trusted\"\n",
                cwd.display()
            ),
        )
        .expect("write config");
        workspace
    }

    fn config(&self) -> SessionConfig {
        SessionConfig::new()
            .with_nori_home(self.home.path())
            .with_cwd(self.cwd.path())
    }

    fn transcripts(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let projects = self.home.path().join("transcripts/by-project");
        for project in std::fs::read_dir(projects).into_iter().flatten().flatten() {
            let sessions = project.path().join("sessions");
            for file in std::fs::read_dir(sessions).into_iter().flatten().flatten() {
                if file.path().extension().is_some_and(|ext| ext == "jsonl") {
                    found.push(file.path());
                }
            }
        }
        found.sort();
        found
    }
}

fn meta(path: &Path) -> serde_json::Value {
    let text = std::fs::read_to_string(path).expect("read transcript");
    let first = text.lines().next().expect("metadata line");
    serde_json::from_str(first).expect("metadata json")
}

fn session_id(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .expect("transcript file name")
        .to_string()
}

/// The screen as one line of words, so a phrase split by wrapping still
/// matches.
fn flat(screen: &str) -> String {
    screen.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn wait_for_phrase(session: &mut TuiSession, phrase: &str) -> Result<(), String> {
    session.wait_for(|screen| flat(screen).contains(phrase), TIMEOUT)
}

fn quit(mut session: TuiSession) {
    session.submit_input("/quit").unwrap();
    assert!(
        session.wait_for_process_exit(Duration::from_secs(10)),
        "nori should exit"
    );
}

/// Run one finished turn on `mock-model` and return its transcript path.
fn record_parent(workspace: &Workspace, config: SessionConfig) -> PathBuf {
    let mut session =
        TuiSession::spawn_with_config(30, 110, config.with_mock_response(PARENT_ANSWER))
            .expect("spawn parent");
    session.wait_until_ready().expect("parent ready");
    std::thread::sleep(TIMEOUT_INPUT);
    session.submit_input(PARENT_PROMPT).unwrap();
    session
        .wait_for_text(PARENT_ANSWER, TIMEOUT)
        .expect("parent answers");
    session.settle(Duration::from_millis(500));
    quit(session);
    let transcripts = workspace.transcripts();
    assert_eq!(
        transcripts.len(),
        1,
        "one parent transcript: {transcripts:?}"
    );
    transcripts[0].clone()
}

fn fork_to(workspace: &Workspace, parent: &Path, target: &str) -> SessionConfig {
    workspace
        .config()
        .with_subcommand("resume")
        .with_arg(session_id(parent))
        .with_arg("--fork-to")
        .with_arg(target)
}

fn child_transcript(workspace: &Workspace, parent: &Path) -> PathBuf {
    let children = workspace
        .transcripts()
        .into_iter()
        .filter(|path| path != parent)
        .collect::<Vec<_>>();
    assert_eq!(children.len(), 1, "one child transcript: {children:?}");
    children[0].clone()
}

#[test]
#[cfg(target_os = "linux")]
fn a_saved_session_continues_on_another_agent() {
    let workspace = Workspace::new();
    let parent = record_parent(&workspace, workspace.config());
    let parent_bytes = std::fs::read(&parent).unwrap();

    let mut child = TuiSession::spawn_with_config(
        30,
        110,
        fork_to(&workspace, &parent, "mock-model-alt")
            .with_agent_env("MOCK_AGENT_ECHO_PROMPT", "1"),
    )
    .expect("spawn fork");
    wait_for_phrase(&mut child, "reconstructed record of 1 finished turn")
        .expect("the notice says what was carried");
    let notice = flat(&child.screen_contents());
    assert!(
        notice.contains(&session_id(&parent)),
        "the notice names the parent:\n{notice}"
    );
    std::thread::sleep(TIMEOUT_INPUT);
    child.submit_input("child question about tests").unwrap();
    wait_for_phrase(&mut child, "[Nori fork record]")
        .expect("the alternate agent echoes the record it received");
    assert!(
        flat(&child.screen_contents()).contains(PARENT_PROMPT),
        "the record holds the parent's history"
    );
    child.settle(Duration::from_millis(500));
    quit(child);

    let child = child_transcript(&workspace, &parent);
    let child_meta = meta(&child);
    assert_eq!(
        (
            child_meta["agent"].as_str(),
            child_meta["forked_from"].as_str(),
            child_meta["fork"]["source_agent"].as_str(),
            child_meta["fork"]["turns_carried"].as_i64(),
        ),
        (
            Some("mock-model-alt"),
            Some(session_id(&parent).as_str()),
            Some("mock-model"),
            Some(1),
        )
    );
    assert_eq!(
        std::fs::read(&parent).unwrap(),
        parent_bytes,
        "parent unchanged"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn a_saved_session_forks_natively_on_its_own_agent() {
    let workspace = Workspace::new();
    let native = |config: SessionConfig| {
        config
            .with_agent_env("MOCK_AGENT_SUPPORT_SESSION_FORK", "1")
            .with_agent_env("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1")
    };
    let parent = record_parent(&workspace, native(workspace.config()));
    let parent_bytes = std::fs::read(&parent).unwrap();

    let mut child = TuiSession::spawn_with_config(
        30,
        110,
        native(fork_to(&workspace, &parent, "mock-model"))
            .with_agent_env("MOCK_AGENT_FIRST_SESSION_ID", "700")
            .with_mock_response("native child answer"),
    )
    .expect("spawn fork");
    wait_for_phrase(&mut child, "with ACP session/fork")
        .expect("the notice says the agent forked natively");
    std::thread::sleep(TIMEOUT_INPUT);
    child.submit_input("child after native fork").unwrap();
    child
        .wait_for_text("native child answer", TIMEOUT)
        .expect("the native child answers");
    child.settle(Duration::from_millis(500));
    quit(child);

    let child_meta = meta(&child_transcript(&workspace, &parent));
    assert_eq!(
        (
            child_meta["agent"].as_str(),
            child_meta["acp_session_id"].as_str(),
            child_meta["forked_from"].as_str(),
            child_meta.get("fork").is_some(),
        ),
        (
            Some("mock-model"),
            Some("700"),
            Some(session_id(&parent).as_str()),
            false,
        )
    );
    assert_eq!(
        std::fs::read(&parent).unwrap(),
        parent_bytes,
        "parent unchanged"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn a_session_with_no_finished_turn_is_not_forked() {
    let workspace = Workspace::new();
    let mut session = TuiSession::spawn_with_config(30, 110, workspace.config()).expect("spawn");
    session.wait_until_ready().expect("ready");
    session.settle(Duration::from_millis(500));
    quit(session);
    let transcripts = workspace.transcripts();
    assert_eq!(transcripts.len(), 1, "{transcripts:?}");
    let parent = transcripts[0].clone();

    let mut child =
        TuiSession::spawn_with_config(30, 110, fork_to(&workspace, &parent, "mock-model-alt"))
            .expect("spawn fork");
    wait_for_phrase(&mut child, "no finished turns").expect("the refusal explains why");
    let screen = flat(&child.screen_contents());
    assert!(
        screen.contains(&session_id(&parent)),
        "the refusal names the parent:\n{screen}"
    );
    quit(child);
    assert_eq!(workspace.transcripts(), vec![parent]);
}

#[test]
#[cfg(target_os = "linux")]
fn an_unknown_target_agent_is_refused_before_starting() {
    let workspace = Workspace::new();
    let parent = record_parent(&workspace, workspace.config());

    let mut child =
        TuiSession::spawn_with_config(30, 110, fork_to(&workspace, &parent, "no-such-agent"))
            .expect("spawn fork");
    assert!(
        child.wait_for_process_exit(Duration::from_secs(10)),
        "nori exits instead of starting a session"
    );
    let output = String::from_utf8_lossy(child.raw_output()).to_string();
    assert!(
        output.contains("no-such-agent"),
        "the error names the unknown agent:\n{output}"
    );
    assert_eq!(workspace.transcripts(), vec![parent]);
}

#[test]
#[cfg(target_os = "linux")]
fn the_same_agent_without_native_fork_gets_a_carried_record() {
    let workspace = Workspace::new();
    let parent = record_parent(&workspace, workspace.config());

    let mut child = TuiSession::spawn_with_config(
        30,
        110,
        fork_to(&workspace, &parent, "mock-model").with_agent_env("MOCK_AGENT_ECHO_PROMPT", "1"),
    )
    .expect("spawn fork");
    wait_for_phrase(&mut child, "reconstructed record of 1 finished turn")
        .expect("an agent without session/fork falls back to a carried record");
    std::thread::sleep(TIMEOUT_INPUT);
    child.submit_input("child on the same agent").unwrap();
    wait_for_phrase(&mut child, "[Nori fork record]").expect("the record reaches the agent");
    child.settle(Duration::from_millis(500));
    quit(child);

    let child_meta = meta(&child_transcript(&workspace, &parent));
    assert_eq!(
        (
            child_meta["agent"].as_str(),
            child_meta["fork"]["source_agent"].as_str(),
        ),
        (Some("mock-model"), Some("mock-model"))
    );
}

#[test]
#[cfg(target_os = "linux")]
fn a_refused_native_fork_shows_only_the_error() {
    let workspace = Workspace::new();
    let native = |config: SessionConfig| {
        config
            .with_agent_env("MOCK_AGENT_SUPPORT_SESSION_FORK", "1")
            .with_agent_env("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1")
    };
    let parent = record_parent(&workspace, native(workspace.config()));
    let parent_bytes = std::fs::read(&parent).unwrap();

    let mut child = TuiSession::spawn_with_config(
        30,
        110,
        native(fork_to(&workspace, &parent, "mock-model"))
            .with_agent_env("MOCK_AGENT_FORK_SESSION_FAIL", "1"),
    )
    .expect("spawn fork");
    wait_for_phrase(&mut child, "session not found").expect("the refusal is shown");
    child.settle(Duration::from_millis(500));
    let screen = flat(&child.screen_contents());
    assert!(
        !screen.contains("Forked session"),
        "no success notice for a fork that did not happen:\n{screen}"
    );
    quit(child);
    assert_eq!(workspace.transcripts(), vec![parent.clone()]);
    assert_eq!(std::fs::read(&parent).unwrap(), parent_bytes);
}

#[test]
#[cfg(target_os = "linux")]
fn a_carried_fork_that_cannot_start_shows_no_success_notice() {
    let workspace = Workspace::new();
    let parent = record_parent(&workspace, workspace.config());

    let mut child = TuiSession::spawn_with_config(
        30,
        110,
        fork_to(&workspace, &parent, "mock-model-alt")
            .with_agent_env("MOCK_AGENT_FAIL_NEW_SESSION_FROM", "0"),
    )
    .expect("spawn fork");
    wait_for_phrase(&mut child, "new_session failure").expect("the failure is shown");
    child.settle(Duration::from_millis(500));
    let screen = flat(&child.screen_contents());
    assert!(
        !screen.contains("Continuing session"),
        "no success notice for a session that did not start:\n{screen}"
    );
    quit(child);
    assert_eq!(workspace.transcripts(), vec![parent]);
}

#[test]
#[cfg(target_os = "linux")]
fn a_native_fork_of_a_session_with_no_finished_turn_is_refused() {
    let workspace = Workspace::new();
    let native = |config: SessionConfig| {
        config
            .with_agent_env("MOCK_AGENT_SUPPORT_SESSION_FORK", "1")
            .with_agent_env("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1")
    };
    let mut session =
        TuiSession::spawn_with_config(30, 110, native(workspace.config())).expect("spawn");
    session.wait_until_ready().expect("ready");
    session.settle(Duration::from_millis(500));
    quit(session);
    let transcripts = workspace.transcripts();
    assert_eq!(transcripts.len(), 1, "{transcripts:?}");
    let parent = transcripts[0].clone();

    let mut child = TuiSession::spawn_with_config(
        30,
        110,
        native(fork_to(&workspace, &parent, "mock-model")),
    )
    .expect("spawn fork");
    wait_for_phrase(&mut child, "no finished turns").expect("the refusal explains why");
    let screen = flat(&child.screen_contents());
    assert!(!screen.contains("Forked session"), "{screen}");
    quit(child);
    assert_eq!(workspace.transcripts(), vec![parent]);
}
