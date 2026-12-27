//! `--agent-command` runs a local ACP agent for one invocation, without a
//! config entry.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;

use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

fn mock_agent_binary() -> String {
    std::env::var("MOCK_ACP_AGENT_BIN").unwrap_or_else(|_| {
        Path::new(env!("CARGO_BIN_EXE_nori"))
            .with_file_name("mock_acp_agent")
            .display()
            .to_string()
    })
}

/// A home with an ACP agent that is not in `config.toml`. The agent records
/// each argument it is started with and echoes its prompt.
struct Fixture {
    home: TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            home: TempDir::new().unwrap(),
        }
    }

    fn path(&self) -> &Path {
        self.home.path()
    }

    fn install_agent(&self, relative: &str) -> PathBuf {
        let agent = self.path().join(relative);
        std::fs::create_dir_all(agent.parent().unwrap()).unwrap();
        std::fs::write(
            &agent,
            r#"#!/bin/sh
for argument in "$@"; do printf '[%s]\n' "$argument"; done > "$AGENT_ARGV_LOG"
exec "$AGENT_FIXTURE_BIN"
"#,
        )
        .unwrap();
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
        agent
    }

    fn nori(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nori"));
        command
            .current_dir(self.path())
            .env("NORI_HOME", self.path())
            .env("AGENT_FIXTURE_BIN", mock_agent_binary())
            .env("AGENT_ARGV_LOG", self.path().join("argv.log"))
            .env("MOCK_AGENT_ECHO_PROMPT", "1")
            .stdin(Stdio::null())
            .args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.nori(args).output().unwrap()
    }

    /// The arguments of the last agent start, or None when none started.
    fn take_argv(&self) -> Option<String> {
        let log = self.path().join("argv.log");
        let argv = std::fs::read_to_string(&log).ok()?;
        std::fs::remove_file(log).unwrap();
        Some(argv)
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn unattended_runs_start_the_command_with_its_exact_arguments() {
    let fixture = Fixture::new();
    let agent = fixture.install_agent("my tools/local agent");
    let command = format!(
        r#"'{}' acp "two words" '' '$HOME' '*.txt' "it's" a\ b ; | 雪"#,
        agent.display()
    );
    let argv = "[acp]\n[two words]\n[]\n[$HOME]\n[*.txt]\n[it's]\n[a b]\n[;]\n[|]\n[雪]\n";

    for args in [
        vec!["exec", "--agent-command", &command, "hello there"],
        vec!["--agent-command", &command, "exec", "hello there"],
        vec!["--agent-command", &command, "-p", "hello there"],
    ] {
        let output = fixture.run(&args);
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        assert_eq!(
            (
                String::from_utf8(output.stdout).unwrap().as_str(),
                fixture.take_argv().as_deref()
            ),
            ("hello there\n", Some(argv)),
            "{args:?}"
        );
    }
    assert!(
        !fixture.path().join("config.toml").exists(),
        "the command must not be saved"
    );
}

#[test]
fn a_stdio_client_gets_the_command_as_its_agent() {
    let fixture = Fixture::new();
    let agent = fixture.install_agent("local-agent");
    let command = format!("{} acp 'two words'", agent.display());
    let mut child = fixture
        .nori(&["exec", "--acp", "--agent-command", &command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for request in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize",
               "params":{"protocolVersion":1,"clientCapabilities":{}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"session/new",
               "params":{"cwd":fixture.path(),"mcpServers":[]}}),
    ] {
        writeln!(input, "{request}").unwrap();
    }
    let started = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap())
        .find(|message| message["id"] == 2)
        .unwrap();
    drop(input);
    child.wait().unwrap();

    assert!(started["result"]["sessionId"].is_string(), "{started}");
    assert_eq!(fixture.take_argv().as_deref(), Some("[acp]\n[two words]\n"));
}

#[test]
fn a_command_named_like_a_configured_agent_still_runs_as_written() {
    let fixture = Fixture::new();
    let agent = fixture.install_agent("opencode");
    std::fs::write(
        fixture.path().join("config.toml"),
        "agent = \"codex\"\n\
         [acp_adapters.opencode]\ncommand = \"/nonexistent/adapter\"\n\
         [[agents]]\nname = \"Mine\"\nslug = \"opencode\"\n\
         [agents.distribution.local]\ncommand = \"/nonexistent/agent\"\n",
    )
    .unwrap();
    let command = format!("{} acp", agent.display());

    let output = fixture.run(&["exec", "--agent-command", &command, "hello"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(fixture.take_argv().as_deref(), Some("[acp]\n"));
}

#[test]
fn a_running_host_does_not_take_over_the_command() {
    let fixture = Fixture::new();
    let agent = fixture.install_agent("local-agent");
    std::fs::write(
        fixture.path().join("config.toml"),
        "agent = \"mock-model\"\n",
    )
    .unwrap();
    let started = fixture
        .nori(&["host", "--port", "0"])
        .env("MOCK_ACP_AGENT_BIN", mock_agent_binary())
        .output()
        .unwrap();
    assert!(started.status.success(), "{started:?}");

    let output = fixture.run(&[
        "exec",
        "--agent-command",
        &format!("{} acp", agent.display()),
        "hello",
    ]);
    let stopped = fixture.run(&["host", "stop"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(fixture.take_argv().as_deref(), Some("[acp]\n"));
    assert!(stopped.status.success(), "{stopped:?}");
}

#[test]
fn a_command_without_a_program_is_a_usage_error() {
    let fixture = Fixture::new();
    for (command, reason) in [
        ("", "is empty"),
        ("  ", "is empty"),
        ("'' acp", "has an empty program name"),
        ("goose 'acp", "has unbalanced quotes"),
        ("goose acp \\", "has unbalanced quotes"),
    ] {
        for args in [
            vec!["--agent-command", command, "-p", "hello"],
            vec!["exec", "--agent-command", command, "hello"],
        ] {
            let output = fixture.run(&args);
            let stderr = stderr(&output);
            assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
            assert!(
                stderr.contains("--agent-command") && stderr.contains(reason),
                "{args:?}: {stderr}"
            );
        }
    }
}

#[test]
fn a_missing_program_is_named() {
    let fixture = Fixture::new();
    let output = fixture.run(&["exec", "--agent-command", "no-such-agent acp", "hello"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("no-such-agent") && stderr.contains("PATH"),
        "{stderr}"
    );
}

#[test]
fn the_command_conflicts_with_a_named_agent_at_any_level() {
    let fixture = Fixture::new();
    let agent = fixture.install_agent("local-agent").display().to_string();
    for args in [
        vec!["--agent", "codex", "--agent-command", &agent, "-p", "hello"],
        vec!["exec", "-a", "codex", "--agent-command", &agent, "hello"],
        vec!["--agent", "codex", "exec", "--agent-command", &agent, "hi"],
        vec!["--agent-command", &agent, "exec", "--agent", "codex", "hi"],
        vec!["--agent", "codex", "resume", "--agent-command", &agent],
        vec!["--agent-command", &agent, "resume", "--agent", "codex"],
    ] {
        let output = fixture.run(&args);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(
            stderr.contains("'--agent <AGENT>'")
                && stderr.contains("'--agent-command <COMMAND>'")
                && stderr.contains("cannot be used with"),
            "{args:?}: {stderr}"
        );
        assert_eq!(fixture.take_argv(), None, "{args:?}");
    }
}

#[test]
fn subcommands_that_do_not_start_a_local_agent_refuse_the_command() {
    let fixture = Fixture::new();
    let agent = fixture.install_agent("local-agent").display().to_string();
    for args in [
        vec!["--agent-command", &agent, "cloud"],
        vec!["cloud", "--agent-command", &agent],
        vec!["--agent-command", &agent, "host"],
        vec!["--agent-command", &agent, "host", "new"],
        vec!["--agent-command", &agent, "attach"],
        vec!["--agent-command", &agent, "auth"],
    ] {
        let output = fixture.run(&args);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(
            stderr.contains("--agent-command works only with"),
            "{args:?}: {stderr}"
        );
        assert_eq!(fixture.take_argv(), None, "{args:?}");
    }
}
