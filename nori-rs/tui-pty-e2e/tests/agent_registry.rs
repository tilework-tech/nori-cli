//! `/registry` from the user's side: choose which agents `/agent` lists, start
//! one that was never installed, and find everything as it was after a restart.
//! The registry, its server and every agent are synthetic.
#![cfg(target_os = "linux")]

use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;

use pretty_assertions::assert_eq;
use serde_json::json;
use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TuiSession;

const MAPLE: &str = "#!/bin/sh\nexec \"$FIXTURE_BIN\"\n";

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

/// Serves a registry with one downloadable agent and remembers what was asked.
struct Registry {
    address: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Registry {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let target = json!({"archive": format!("{address}/maple"), "cmd": "./maple"});
        let entry = |id: &str, name: &str, distribution: serde_json::Value| {
            json!({"id": id, "name": name, "version": "1.2.0",
                "description": "A synthetic agent", "distribution": distribution})
        };
        let registry = json!({"version": "1.0.0", "agents": [
            entry("maple", "Maple", json!({"binary": {
                "linux-x86_64": target, "linux-x86_64-musl": target,
                "linux-aarch64": target, "linux-aarch64-musl": target}})),
            entry("silver-birch", "Silver Birch", json!({"npx": {"package": "silver-birch@1.2.0"}})),
            entry("claude-acp", "Claude Agent", json!({"npx": {"package": "x@1.2.0"}})),
        ]})
        .to_string();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let mut header = String::new();
                while reader.read_line(&mut header).unwrap() > 2 {
                    header.clear();
                }
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                let body = match path.as_str() {
                    "/registry.json" => registry.as_str(),
                    _ => MAPLE,
                };
                log.lock().unwrap().push(path);
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        Self { address, asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

struct Home(tempfile::TempDir);

impl Home {
    /// A home whose own configuration has comments and a custom agent, Lab,
    /// which is also the default.
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().canonicalize().unwrap();
        std::fs::write(
            folder.join("config.toml"),
            format!(
                "# my own agent\nagent = \"lab\"\n\n[[agents]]\nname = \"Lab\" # keep me\nslug = \"lab\"\n\
                 distribution = {{ local = {{ command = {:?} }} }}\n\n\
                 [projects.{folder:?}]\ntrust_level = \"trusted\"\n",
                mock_agent().display().to_string(),
            ),
        )
        .unwrap();
        Self(home)
    }

    fn path(&self) -> PathBuf {
        self.0.path().canonicalize().unwrap()
    }

    fn config(&self) -> String {
        std::fs::read_to_string(self.path().join("config.toml")).unwrap()
    }

    fn launch(&self, registry: &str, args: &[&str]) -> TuiSession {
        let mut config = SessionConfig::new()
            .with_command_args(args.iter().copied())
            .with_cwd(self.path())
            .with_nori_home(self.path())
            .with_agent_env("NORI_ACP_REGISTRY_URL", format!("{registry}/registry.json"))
            .with_agent_env("FIXTURE_BIN", mock_agent().display().to_string())
            .with_mock_response("Reply from the agent");
        // A program of that name on this machine must not answer for the agent.
        config.exclude_binaries.push("maple".into());
        let mut session = TuiSession::spawn_with_config(40, 140, config).unwrap();
        session.wait_until_ready().unwrap();
        session
    }
}

fn shows(session: &mut TuiSession, text: &str) {
    session
        .wait_for_text(text, TIMEOUT)
        .unwrap_or_else(|_| panic!("{text:?} is not on screen:\n{}", session.screen_contents()));
}

/// Search the open checklist for one agent and press Space on it.
fn toggle(session: &mut TuiSession, query: &str, name: &str) {
    session.send_str("/").unwrap();
    shows(session, "end search");
    session.send_str(query).unwrap();
    session
        .wait_for(
            |screen| {
                screen
                    .lines()
                    .any(|line| line.contains('›') && line.contains(name))
            },
            TIMEOUT,
        )
        .unwrap_or_else(|_| panic!("{}", session.screen_contents()));
    session.send_str(" ").unwrap();
}

/// Open `/agent` and move down from its first row until `name` is selected.
/// Returns false at the last row, which opens the registry.
fn select_in_picker(session: &mut TuiSession, name: &str) -> bool {
    session.submit_input("/agent").unwrap();
    shows(session, "Select agent");
    session.send_str("\x1b[H").unwrap(); // Home
    for _ in 0..30 {
        let screen = session.settled_screen();
        let selected = screen
            .lines()
            .find(|line| line.contains('›'))
            .unwrap_or_default();
        if selected.contains(name) {
            return true;
        }
        if selected.contains("Browse registry…") {
            return false;
        }
        session.send_key(Key::Down).unwrap();
    }
    panic!("the picker has no end:\n{}", session.screen_contents());
}

fn picker_lists(session: &mut TuiSession, name: &str) -> bool {
    let found = select_in_picker(session, name);
    session.send_key(Key::Escape).unwrap();
    session.wait_until_ready().unwrap();
    found
}

fn prompt(session: &mut TuiSession, text: &str) {
    let replies = session
        .screen_contents()
        .matches("Reply from the agent")
        .count();
    session.submit_input(text).unwrap();
    session
        .wait_for(
            |screen| screen.matches("Reply from the agent").count() > replies,
            TIMEOUT,
        )
        .unwrap_or_else(|_| panic!("{}", session.screen_contents()));
}

#[test]
fn an_agent_browsed_from_the_picker_is_listed_started_and_kept() {
    let registry = Registry::start();
    let home = Home::new();
    let original = home.config();
    let mut session = home.launch(&registry.address, &[]);

    session.submit_input("/agent").unwrap();
    shows(&mut session, "Select agent");
    session.send_str("\x1b[F").unwrap(); // End
    shows(&mut session, "Browse registry…");
    session.send_key(Key::Enter).unwrap();
    shows(&mut session, "registry is up to date");
    // The registry's Claude entry is the built-in Claude Code.
    assert!(!session.screen_contents().contains("Claude Agent"));
    toggle(&mut session, "maple", "Maple");
    session.send_key(Key::Enter).unwrap();

    // Saving returns to the picker, which lists the agent at once.
    shows(&mut session, "Added: Maple.");
    shows(&mut session, "Select agent");
    assert_eq!(
        registry.asked(),
        ["/registry.json"],
        "browsing and saving download no agent"
    );
    let config = home.config();
    assert!(config.starts_with(&original), "{config}");
    assert!(
        config.contains("[agent_picker]\nshow = [\"maple\"]\n"),
        "{config}"
    );
    session.send_key(Key::Escape).unwrap();
    session.wait_until_ready().unwrap();

    assert!(session.terminate_and_wait(TIMEOUT));
    let mut restarted = home.launch(&registry.address, &[]);
    assert!(select_in_picker(&mut restarted, "Maple"));
    restarted.send_key(Key::Enter).unwrap();
    shows(&mut restarted, "Downloading Maple 1.2.0 from 127.0.0.1");
    shows(&mut restarted, "Start a new session");
    restarted.send_key(Key::Enter).unwrap();
    shows(&mut restarted, "Started new conversation with agent: Maple");
    prompt(&mut restarted, "hello");
    assert_eq!(registry.asked().last().map(String::as_str), Some("/maple"));
}

#[test]
fn leaving_the_checklist_with_escape_changes_nothing() {
    let registry = Registry::start();
    let home = Home::new();
    let original = home.config();
    let mut session = home.launch(&registry.address, &[]);

    session.submit_input("/registry").unwrap();
    shows(&mut session, "registry is up to date");
    toggle(&mut session, "silverbirch", "Silver Birch");
    session.send_key(Key::Escape).unwrap();
    shows(&mut session, "esc cancel");
    session.send_key(Key::Escape).unwrap();
    session.wait_until_ready().unwrap();

    assert_eq!(home.config(), original);
    assert!(!picker_lists(&mut session, "Silver Birch"));
}

#[test]
fn hiding_the_agent_in_use_keeps_its_chat_and_lets_it_resume() {
    let registry = Registry::start();
    let home = Home::new();
    let mut session = home.launch(&registry.address, &[]);
    prompt(&mut session, "first question");

    session.submit_input("/registry").unwrap();
    shows(&mut session, "registry is up to date");
    toggle(&mut session, "lab", "Lab");
    session.send_key(Key::Enter).unwrap();
    shows(&mut session, "Hidden: Lab.");
    assert!(home.config().contains("hide = [\"lab\"]"));
    prompt(&mut session, "second question");

    session.settled_screen();
    session.submit_input("/exit").unwrap();
    shows(&mut session, "nori resume ");
    let screen = session.settled_screen();
    let id = screen
        .lines()
        .find_map(|line| line.trim().strip_prefix("nori resume "))
        .unwrap()
        .trim()
        .to_owned();

    // The saved session comes back on the hidden agent.
    let mut resumed = home.launch("http://127.0.0.1:9", &["resume", &id]);
    shows(&mut resumed, "second question");
    resumed.settled_screen();
    prompt(&mut resumed, "third question");
}

/// With no network and no saved copy, the checklist still works on the agents
/// Nori ships with, and says why it is short.
#[test]
fn an_unreachable_registry_leaves_the_included_agents_to_choose_from() {
    let home = Home::new();
    let mut session = home.launch("http://127.0.0.1:9", &[]);

    session.submit_input("/registry").unwrap();
    shows(&mut session, "registry unreachable");
    toggle(&mut session, "goose", "goose");
    session.send_key(Key::Enter).unwrap();
    shows(&mut session, "Hidden: goose.");

    assert!(!picker_lists(&mut session, "goose"));
}
