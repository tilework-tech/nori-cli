use std::io;
use std::process::Command as StdCommand;
use std::time::Duration;

use assert_cmd::Command;
use pretty_assertions::assert_eq;
use tempfile::TempDir;

/// Nothing listens there, so a test never asks the public agent registry.
#[cfg(unix)]
const NO_REGISTRY: &str = "http://127.0.0.1:9/registry.json";

fn mock_agent_bin() -> io::Result<String> {
    std::env::var("MOCK_ACP_AGENT_BIN").map_err(|_| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "MOCK_ACP_AGENT_BIN must point to the built mock_acp_agent binary",
        )
    })
}

fn nori_command(nori_home: &TempDir) -> Result<Command, Box<dyn std::error::Error>> {
    let mut command = Command::cargo_bin("nori")?;
    command
        .env("NORI_HOME", nori_home.path())
        .env("MOCK_ACP_AGENT_BIN", mock_agent_bin()?)
        .args(["--agent", "mock-model"]);
    Ok(command)
}

#[cfg(unix)]
#[test]
fn exec_launches_hermes_and_cursor_by_cli_alias() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;

    for (alias, executable) in [("hermes-agent", "hermes"), ("cursor-agent", "cursor-agent")] {
        let home = TempDir::new()?;
        let runner = home.path().join(executable);
        std::fs::write(
            &runner,
            r#"#!/bin/sh
[ "$#" = 1 ] && [ "$1" = acp ] || exit 64
export MOCK_AGENT_ECHO_PROMPT=1
exec "$ALIAS_FIXTURE_BIN"
"#,
        )?;
        std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755))?;
        let output = Command::cargo_bin("nori")?
            .env_clear()
            .current_dir(home.path())
            .env("PATH", home.path())
            .env("HOME", home.path())
            .env("NORI_HOME", home.path())
            .env("NORI_MANAGED_BY_NPM", "1")
            .env("ALIAS_FIXTURE_BIN", mock_agent_bin()?)
            .args(["--agent", alias, "exec", "alias launch fixture"])
            .output()?;
        assert!(
            output.status.success(),
            "{alias}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8(output.stdout)?, "alias launch fixture\n");
    }
    Ok(())
}

/// The agents Nori describes by registry metadata start from the user's own
/// program, under their documented arguments, for `nori exec` too.
#[cfg(unix)]
#[test]
fn exec_launches_featured_agents_installed_on_path() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;

    for (agent, executable, arguments) in [
        ("goose", "goose", "acp"),
        ("kimi-code", "kimi", "acp"),
        ("mistral-vibe", "vibe-acp", ""),
        ("unreal-agent-acp", "unreal-agent-acp", ""),
    ] {
        let home = TempDir::new()?;
        let program = home.path().join(executable);
        std::fs::write(
            &program,
            r#"#!/bin/sh
[ "$*" = "$EXPECTED_ARGUMENTS" ] || exit 64
export MOCK_AGENT_ECHO_PROMPT=1
exec "$FIXTURE_BIN"
"#,
        )?;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
        let output = Command::cargo_bin("nori")?
            .env_clear()
            .current_dir(home.path())
            .env("PATH", home.path())
            .env("HOME", home.path())
            .env("NORI_HOME", home.path())
            .env("EXPECTED_ARGUMENTS", arguments)
            .env("NORI_ACP_REGISTRY_URL", NO_REGISTRY)
            .env("FIXTURE_BIN", mock_agent_bin()?)
            .args(["--agent", agent, "exec", "featured launch fixture"])
            .output()?;
        assert!(
            output.status.success(),
            "{agent}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout)?,
            "featured launch fixture\n"
        );
    }
    Ok(())
}

/// Standard output stays the agent's reply alone; the download is announced
/// beside it.
#[cfg(unix)]
#[test]
fn exec_announces_a_first_download_on_stderr() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;

    let home = TempDir::new()?;
    let npx = home.path().join("npx");
    std::fs::write(
        &npx,
        r#"#!/bin/sh
case "$*" in *--package=*) exit 0;; esac
export MOCK_AGENT_ECHO_PROMPT=1
exec "$FIXTURE_BIN"
"#,
    )?;
    std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755))?;
    let output = Command::cargo_bin("nori")?
        .env_clear()
        .current_dir(home.path())
        .env("PATH", home.path())
        .env("HOME", home.path())
        .env("NORI_HOME", home.path())
        .env("FIXTURE_BIN", mock_agent_bin()?)
        .env("NORI_ACP_REGISTRY_URL", NO_REGISTRY)
        .args(["--agent", "kimi-code", "exec", "download fixture"])
        .output()?;

    let stderr = String::from_utf8(output.stderr)?;
    assert!(output.status.success(), "{stderr}");
    assert_eq!(String::from_utf8(output.stdout)?, "download fixture\n");
    assert!(
        stderr.contains("Downloading Kimi Code")
            && stderr.contains("from npm (@moonshot-ai/kimi-code)"),
        "{stderr}"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn exec_says_what_an_agent_that_cannot_be_downloaded_needs()
-> Result<(), Box<dyn std::error::Error>> {
    let home = TempDir::new()?;
    let output = Command::cargo_bin("nori")?
        .env_clear()
        .current_dir(home.path())
        .env("PATH", home.path())
        .env("HOME", home.path())
        .env("NORI_HOME", home.path())
        .env("NORI_ACP_REGISTRY_URL", NO_REGISTRY)
        .args(["--agent", "kimi-code", "exec", "hello"])
        .output()?;

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(
        stderr.contains("`npx`, which is not on PATH; install Node.js"),
        "{stderr}"
    );
    Ok(())
}

#[test]
fn exec_prints_only_the_final_agent_response() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .env("MOCK_AGENT_ECHO_PROMPT", "1")
        .args(["exec", "explain this repository"])
        .output()?;

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "explain this repository\n"
    );
    Ok(())
}

#[test]
fn exec_reads_the_prompt_from_stdin() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .env("MOCK_AGENT_ECHO_PROMPT", "1")
        .arg("exec")
        .write_stdin("prompt from a pipe")
        .output()?;

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout)?, "prompt from a pipe\n");
    Ok(())
}

#[test]
fn exec_composes_the_argument_and_piped_stdin_when_asked() -> Result<(), Box<dyn std::error::Error>>
{
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .env("MOCK_AGENT_ECHO_PROMPT", "1")
        .args(["exec", "--stdin", "review this"])
        .write_stdin("diff --git a/x b/x\n")
        .output()?;

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "review this\n\ndiff --git a/x b/x\n"
    );
    Ok(())
}

/// A prompt argument on its own must leave stdin completely alone, or `nori
/// exec` inside a `while read` loop swallows the loop's input.
#[test]
fn exec_leaves_stdin_alone_when_given_a_prompt() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .env("MOCK_AGENT_ECHO_PROMPT", "1")
        .args(["exec", "say hi"])
        .write_stdin("this text must not be consumed")
        .output()?;

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout)?, "say hi\n");
    Ok(())
}

#[test]
fn exec_reads_the_prompt_from_the_stdin_sentinel() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .env("MOCK_AGENT_ECHO_PROMPT", "1")
        .args(["exec", "-"])
        .write_stdin("prompt from a pipe")
        .output()?;

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout)?, "prompt from a pipe\n");
    Ok(())
}

#[test]
fn print_rejects_a_subcommand() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .args(["-p", "resume", "--last"])
        .output()?;

    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("--print cannot be combined with a subcommand")
    );
    Ok(())
}

#[test]
fn print_rejects_images_it_cannot_attach() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .args(["-p", "--image", "/tmp/example.png", "describe this"])
        .output()?;

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--print does not support --image"));
    Ok(())
}

#[test]
fn print_flag_is_an_alias_for_exec() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .env("MOCK_AGENT_ECHO_PROMPT", "1")
        .args(["-p", "explain this repository"])
        .output()?;

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "explain this repository\n"
    );
    Ok(())
}

#[test]
fn exec_requires_a_prompt_from_some_source() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .arg("exec")
        .write_stdin("   \n")
        .output()?;

    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("a prompt argument or piped stdin is required")
    );
    Ok(())
}

#[test]
fn exec_fails_closed_without_waiting_for_an_approval() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .arg("exec")
        .arg("mock:request-permission")
        .timeout(Duration::from_secs(10))
        .output()?;

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("option: reject"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("permission request was rejected"));
    Ok(())
}

#[test]
fn exec_reports_why_the_agent_could_not_start() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    std::fs::write(
        nori_home.path().join("config.toml"),
        "[[token_providers]]\nname = 'subconscious'\npreset = 'subconscious'\nprotocol = 'openai-completions'\nbase_url = 'https://api.subconscious.dev/v1'\nenv_key = 'NORI_EXEC_TEST_SUBC_KEY_UNSET'\nmodel = 'subconscious/glm-5.2'\n\n[agent_token_providers]\npi = 'subconscious'\n",
    )?;
    let output = Command::cargo_bin("nori")?
        .env("NORI_HOME", nori_home.path())
        .env_remove("NORI_EXEC_TEST_SUBC_KEY_UNSET")
        .args(["--agent", "pi", "exec", "hello"])
        .output()?;

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.contains("NORI_EXEC_TEST_SUBC_KEY_UNSET"), "{stderr}");
    Ok(())
}

#[test]
fn exec_reports_agent_prompt_failures_on_stderr() -> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .env("MOCK_AGENT_PROMPT_FAIL", "1")
        .args(["exec", "fail this prompt"])
        .output()?;

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Mock prompt failure for testing"));
    Ok(())
}

/// The agents' own setup instructions are often all a user has to go on.
#[test]
fn exec_shows_the_reason_an_agent_put_in_its_error_data() -> Result<(), Box<dyn std::error::Error>>
{
    let error = r#"{"code":-32603,"message":"Internal error","data":{"details":"No key found. Set EXAMPLE_KEY."}}"#;
    for stage in [
        "MOCK_AGENT_PROMPT_ERROR_JSON",
        "MOCK_AGENT_NEW_SESSION_ERROR_JSON",
    ] {
        let nori_home = TempDir::new()?;
        let output = nori_command(&nori_home)?
            .env(stage, error)
            .args(["exec", "hello"])
            .output()?;

        let stderr = String::from_utf8(output.stderr)?;
        assert!(!output.status.success(), "{stage}");
        assert_eq!(
            stderr.matches("No key found. Set EXAMPLE_KEY.").count(),
            1,
            "{stage}: {stderr}"
        );
        assert!(!stderr.contains("Internal error"), "{stage}: {stderr}");
    }
    Ok(())
}

#[test]
fn exec_prints_what_the_agent_said_before_its_prompt_failed()
-> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let output = nori_command(&nori_home)?
        .env(
            "MOCK_AGENT_PROMPT_ERROR_TEXT",
            "Run `example --setup` first.",
        )
        .env(
            "MOCK_AGENT_PROMPT_ERROR_JSON",
            r#"{"code":-32603,"message":"Internal error","data":"No key found"}"#,
        )
        .args(["exec", "hello"])
        .output()?;

    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "Run `example --setup` first.\n"
    );
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.contains("No key found"), "{stderr}");
    Ok(())
}

/// A slow hook holds back the agent's text, never drops it: the reply is
/// printed before the failure ends the run.
#[cfg(unix)]
#[test]
fn exec_prints_what_the_agent_said_when_a_slow_hook_runs_during_the_failing_turn()
-> Result<(), Box<dyn std::error::Error>> {
    let nori_home = TempDir::new()?;
    let hook = nori_home.path().join("slow-hook.sh");
    let hook_ran = nori_home.path().join("hook-ran");
    std::fs::write(&hook, format!("touch '{}'\nsleep 1\n", hook_ran.display()))?;
    std::fs::write(
        nori_home.path().join("config.toml"),
        format!("[hooks]\npost_user_prompt = ['{}']\n", hook.display()),
    )?;
    let output = nori_command(&nori_home)?
        .env(
            "MOCK_AGENT_PROMPT_ERROR_TEXT",
            "Run `example --setup` first.",
        )
        .env(
            "MOCK_AGENT_PROMPT_ERROR_JSON",
            r#"{"code":-32603,"message":"Internal error","data":"No key found"}"#,
        )
        .args(["exec", "hello"])
        .output()?;

    assert!(hook_ran.exists(), "the slow hook must run during the turn");
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout)?,
        "Run `example --setup` first.\n"
    );
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.contains("No key found"), "{stderr}");
    Ok(())
}

#[cfg(unix)]
mod cursor_startup {
    use super::*;

    fn exec(home: &TempDir) -> StdCommand {
        let mut cmd = StdCommand::new(assert_cmd::cargo::cargo_bin("nori"));
        cmd.env_clear()
            .env("HOME", home.path())
            .env("NORI_HOME", home.path())
            .env("PATH", home.path())
            .current_dir(home.path())
            .args(["exec", "--agent", "cursor", "Describe the sample."]);
        cmd
    }

    #[test]
    fn missing_cursor_executable_explains_installation() {
        let home = TempDir::new().unwrap();
        let output = exec(&home).output().unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(!output.status.success() && output.stdout.is_empty());
        assert!(
            stderr.contains("https://cursor.com/docs/cli/installation"),
            "{stderr}"
        );
        assert!(stderr.contains("PATH"), "{stderr}");
        assert!(!stderr.contains("install it with: install"), "{stderr}");
    }

    #[test]
    fn session_creation_auth_failure_uses_the_selected_agents_hint() {
        let custom = r#"[[agents]]
name = "Example"
slug = "cursor"
auth_hint = "Use the example sign-in command."
[agents.distribution.local]
command = "cursor-agent"
"#;
        for (config, hints) in [
            ("", &["agent login", "CURSOR_API_KEY"][..]),
            (custom, &["Use the example sign-in command."][..]),
        ] {
            let home = TempDir::new().unwrap();
            std::fs::write(home.path().join("config.toml"), config).unwrap();
            std::os::unix::fs::symlink(
                std::fs::canonicalize(mock_agent_bin().unwrap()).unwrap(),
                home.path().join("cursor-agent"),
            )
            .unwrap();
            let output = exec(&home)
                .env("MOCK_AGENT_NEW_SESSION_REQUIRE_AUTH", "1")
                .output()
                .unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(!output.status.success() && output.stdout.is_empty());
            assert!(hints.iter().all(|hint| stderr.contains(hint)), "{stderr}");
        }
    }
}

#[cfg(unix)]
#[test]
fn exec_preserves_local_launch_inputs_for_two_stdio_servers()
-> Result<(), Box<dyn std::error::Error>> {
    let output = StdCommand::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/server_launch/local.py"
        ))
        .arg(env!("CARGO_BIN_EXE_nori"))
        .arg(mock_agent_bin()?)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
