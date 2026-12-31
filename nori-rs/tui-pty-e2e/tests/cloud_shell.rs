//! `!` commands in `nori cloud`. They run on the cloud machine, never on the
//! computer the terminal runs on. The machine here is a real managed
//! `nori host --stdio`, reached through a stand-in for `nori-handroll`.
#![cfg(target_os = "linux")]

use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use pretty_assertions::assert_eq;
use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TIMEOUT_INPUT;
use tui_pty_e2e::TuiSession;

fn binary(name: &str) -> PathBuf {
    let test = std::env::current_exe().expect("current exe");
    let target = test.parent().and_then(Path::parent).expect("target folder");
    target.join(name)
}

struct Cloud {
    dir: tempfile::TempDir,
    laptop: tempfile::TempDir,
}

impl Cloud {
    /// A cloud machine whose harness runs under a managed host.
    fn managed() -> Self {
        let cloud = Self::new();
        let dir = cloud.dir.path();
        let machine = cloud.machine();
        let home = dir.join("home");
        let host = dir.join("host");
        for folder in [&home, &host] {
            std::fs::create_dir_all(folder).expect("create folder");
        }
        let (machine, home) = (machine.display(), home.display());
        std::fs::write(
            host.join("config.toml"),
            format!(
                "[host]\nmanaged = true\nside_sessions = true\n\n[host.dedicated_roots]\n\
                 binding_id = \"main\"\nhome = \"{home}\"\ncwd = \"{machine}\"\n"
            ),
        )
        .expect("write config");
        std::fs::write(
            dir.join("launch.json"),
            format!(
                r#"{{"projectId":"dedicated","runId":"dedicated","agent":"mock","cwd":"{machine}",
                "home":"{home}","env":{{}},"credentialRefs":[],
                "adapter":{{"path":"{mock}","version":"1","args":[]}},
                "additions":{{"promptEcho":false,"statusEvents":false,"recording":false,"clientMcp":false}}}}"#,
                mock = binary("mock_acp_agent").display(),
            ),
        )
        .expect("write launch spec");
        // The broker opens the agent's session in the machine's own folder,
        // whatever folder the client names.
        cloud.handroll(&format!(
            "tee -a '{dir}/requests' | sed -u 's#\"cwd\":\"[^\"]*\"#\"cwd\":\"{machine}\"#' | \
             NORI_HOME='{host}' HOME='{home}' '{nori}' host --stdio --launch '{dir}/launch.json' --inherit-env",
            host = host.display(),
            nori = binary("nori").display(),
            dir = dir.display(),
        ));
        cloud
    }

    /// A cloud machine that starts its agent directly, so nothing there
    /// knows the shell method.
    fn without_host() -> Self {
        let cloud = Self::new();
        cloud.handroll(&format!("exec '{}'", binary("mock_acp_agent").display()));
        cloud
    }

    fn new() -> Self {
        let cloud = Self {
            dir: tempfile::tempdir().expect("temp dir"),
            laptop: tempfile::tempdir().expect("temp dir"),
        };
        std::fs::create_dir_all(cloud.dir.path().join("machine")).expect("create folder");
        cloud
    }

    fn handroll(&self, body: &str) {
        let script = self.script();
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\n{body} 2>>'{}/stderr'\n",
                self.dir.path().display()
            ),
        )
        .expect("write script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("make executable");
    }

    fn script(&self) -> PathBuf {
        self.dir.path().join("nori-handroll")
    }

    fn machine(&self) -> PathBuf {
        let path = self.dir.path().join("machine");
        path.canonicalize().expect("real path")
    }

    fn open(&self, env: &[(&str, &str)]) -> TuiSession {
        let mut config = SessionConfig::new()
            .with_subcommand("cloud")
            .with_cwd(self.laptop.path())
            .with_agent_env("NORI_HANDROLL_BIN", self.script().to_string_lossy());
        for (key, value) in env {
            config = config.with_agent_env(*key, *value);
        }
        let mut session = TuiSession::spawn_with_config(30, 110, config).expect("spawn nori cloud");
        session.wait_until_ready().unwrap_or_else(|_| {
            panic!(
                "nori cloud should start:\n{}\n{}",
                session.screen_contents(),
                std::fs::read_to_string(self.dir.path().join("stderr")).unwrap_or_default()
            )
        });
        std::thread::sleep(TIMEOUT_INPUT);
        session
    }
}

fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + TIMEOUT;
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn bang(session: &mut TuiSession, line: &str) {
    session.send_str(line).unwrap();
    wait_for(session, "the composer should hold the command", |screen| {
        screen.contains(&format!("〉{line}"))
    });
    session.send_key(Key::Enter).unwrap();
}

fn wait_for(session: &mut TuiSession, what: &str, ready: impl Fn(&str) -> bool) {
    if session.wait_for(ready, TIMEOUT).is_err() {
        panic!("{what}:\n{}", session.screen_contents());
    }
}

#[test]
fn a_bang_command_runs_on_the_cloud_machine() {
    let cloud = Cloud::managed();
    let mut session = cloud.open(&[]);

    bang(&mut session, "!pwd; touch marker; echo answer-$((6*7))");

    let machine = cloud.machine();
    wait_for(&mut session, "the machine's output should show", |screen| {
        screen.contains("Ran pwd")
            && screen.contains("answer-42")
            && screen.contains(&machine.display().to_string())
    });
    wait_for_file(&machine.join("marker"));
    assert!(!cloud.laptop.path().join("marker").exists());
}

/// A cloud machine outlives the terminal and runs nothing for an ID it has
/// already seen, so a terminal that reattaches must never reuse one.
#[test]
fn terminals_never_reuse_each_others_command_ids() {
    let mut operations = Vec::new();
    for terminal in ["before", "after"] {
        let cloud = Cloud::managed();
        let mut session = cloud.open(&[]);
        for number in [11, 12] {
            bang(&mut session, &format!("!echo {terminal}-$(({number}+10))"));
            let output = format!("{terminal}-{}", number + 10);
            wait_for(&mut session, "the command should run", |screen| {
                screen.contains(&output)
            });
        }
        let requests = std::fs::read_to_string(cloud.dir.path().join("requests")).unwrap();
        operations.extend(
            requests
                .lines()
                .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("JSON"))
                .filter(|request| request["method"] == "_nori/session/shell")
                .map(|request| request["params"]["operationId"].to_string()),
        );
    }

    let distinct: HashSet<_> = operations.iter().collect();
    assert_eq!((operations.len(), distinct.len()), (4, 4), "{operations:?}");
}

#[test]
fn ctrl_c_stops_a_running_command_and_keeps_the_session() {
    let cloud = Cloud::managed();
    let mut session = cloud.open(&[]);
    bang(&mut session, "!touch up; sleep 3; touch survived");
    wait_for_file(&cloud.machine().join("up"));

    session.send_key(Key::Ctrl('c')).unwrap();
    wait_for(&mut session, "the command should end", |screen| {
        screen.contains("Cancelled.")
    });
    std::thread::sleep(Duration::from_secs(3));
    assert!(!cloud.machine().join("survived").exists());

    bang(&mut session, "!echo still-$((1+1))");
    wait_for(&mut session, "the session should still work", |screen| {
        screen.contains("still-2")
    });
}

#[test]
fn a_machine_that_cannot_run_it_gets_a_message_and_nothing_runs() {
    let cloud = Cloud::without_host();
    let mut session = cloud.open(&[]);

    bang(&mut session, "!touch marker");

    wait_for(&mut session, "the refusal should show", |screen| {
        screen.contains("This cloud machine cannot run ! commands yet.")
            && screen.contains("! touch marker")
    });
    assert_eq!(
        (
            cloud.laptop.path().join("marker").exists(),
            cloud.machine().join("marker").exists()
        ),
        (false, false)
    );
}

/// Every prompt the agent on the machine got, with all its text blocks.
fn prompts(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON string"))
        .collect()
}

#[test]
fn the_agent_learns_of_the_output_with_the_next_message() {
    let cloud = Cloud::managed();
    let log = cloud.dir.path().join("prompts");
    let mut session = cloud.open(&[
        ("MOCK_AGENT_FULL_PROMPT_LOG", log.to_str().unwrap()),
        ("MOCK_AGENT_RESPONSE", "looking into it"),
    ]);
    bang(&mut session, "!!echo hidden-$((40+2))");
    wait_for(&mut session, "the private output", |screen| {
        screen.contains("hidden-42") && screen.contains("not shared with the agent")
    });
    bang(&mut session, "!echo shown-$((40+3))");
    wait_for(&mut session, "the shared output", |screen| {
        screen.contains("shown-43")
    });

    for message in ["fix that", "thanks"] {
        session.submit_input(message).unwrap();
        wait_for(&mut session, "the turn should end", |screen| {
            screen.matches("looking into it").count() == if message == "thanks" { 2 } else { 1 }
        });
    }

    let prompts = prompts(&log);
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(
        prompts[0].contains("fix that\n<user_shell_commands>\n"),
        "{prompts:?}"
    );
    assert!(prompts[0].contains("$ echo shown-$((40+3))"), "{prompts:?}");
    assert!(prompts[0].contains("shown-43"), "{prompts:?}");
    assert!(!prompts[0].contains("hidden"), "{prompts:?}");
    assert_eq!(prompts[1], "thanks");
    let screen = session.screen_contents();
    assert!(!screen.contains("user_shell_commands"), "{screen}");
}
