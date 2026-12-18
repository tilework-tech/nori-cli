//! Under `agent`, an adapter keeps the mode it started in, which follows the
//! user's own adapter settings. The host moves it only out of its strict
//! mode, into its auto mode. A resumed session gets back the adapter options
//! its transcript last recorded.
//!
//! The adapter's own mode is hidden from host clients, so these tests read
//! it from the session's transcript, which records every adapter event.

use super::acp_client::Acp;
use super::*;
use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;

fn mock_agent_binary() -> String {
    std::env::var("MOCK_ACP_AGENT_BIN").unwrap_or_else(|_| {
        std::path::Path::new(env!("CARGO_BIN_EXE_nori"))
            .with_file_name("mock_acp_agent")
            .display()
            .to_string()
    })
}

/// A running host in `agent` whose Claude Code and Codex stand-ins start in
/// the first of `claude_modes` and `codex_modes`.
fn host_with_modes(claude_modes: &str, codex_modes: &str) -> Host {
    let host = Host::new();
    let adapter = |name: &str, slug: &str, modes: &str| {
        format!(
            "\n[[agents]]\nname = \"{name}\"\nslug = \"{slug}\"\n\
             [agents.distribution.local]\ncommand = \"{}\"\n\
             [agents.distribution.local.env]\nMOCK_AGENT_MODES = \"{modes}\"\n",
            mock_agent_binary()
        )
    };
    std::fs::write(
        host.0.path().join("config.toml"),
        format!(
            "agent = \"claude-code\"\napproval_policy = \"on-request\"\n{}{}",
            adapter("Claude Code", "claude-code", claude_modes),
            adapter("Codex", "codex", codex_modes),
        ),
    )
    .unwrap();
    success(host.run(&["host", "--port", "0"]));
    host
}

fn controller(host: &Host) -> Acp {
    Acp::new(tokio::task::block_in_place(|| host.client()))
}

async fn new_session(acp: &mut Acp, folder: &std::path::Path, agent: &str) -> String {
    let created = acp
        .call(
            "session/new",
            json!({"cwd": canonical(folder), "mcpServers": []}),
        )
        .await
        .unwrap();
    let id = created["sessionId"].as_str().unwrap().to_owned();
    if agent != "claude-code" {
        acp.call(
            "session/set_config_option",
            json!({"sessionId": id, "configId": "agent", "value": agent}),
        )
        .await
        .unwrap();
    }
    id
}

/// Run one turn so every earlier adapter event is in the transcript.
async fn finish_turn(acp: &mut Acp, id: &str, text: &str) {
    acp.call(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": text}]}),
    )
    .await
    .unwrap();
}

/// The adapter mode the session's transcript last recorded.
fn adapter_mode(host: &Host, id: &str) -> String {
    fn walk(value: &Value, last: &mut Option<String>) {
        match value {
            Value::Object(object) => {
                if object.get("sessionUpdate") == Some(&json!("current_mode_update"))
                    && let Some(mode) = object["currentModeId"].as_str()
                {
                    *last = Some(mode.to_owned());
                }
                if let Some(options) = object.get("configOptions").and_then(Value::as_array)
                    && let Some(mode) = options.iter().find(|option| option["id"] == "mode")
                    && let Some(current) = mode["currentValue"].as_str()
                {
                    *last = Some(current.to_owned());
                }
                object.values().for_each(|value| walk(value, last));
            }
            Value::Array(values) => values.iter().for_each(|value| walk(value, last)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
    let path = std::fs::read_dir(host.0.path().join("transcripts/by-project"))
        .unwrap()
        .map(|project| project.unwrap().path().join(format!("sessions/{id}.jsonl")))
        .find(|path| path.exists())
        .unwrap_or_else(|| panic!("no transcript for {id}"));
    let mut last = None;
    for line in std::fs::read_to_string(&path).unwrap().lines() {
        walk(&serde_json::from_str(line).unwrap(), &mut last);
    }
    last.unwrap_or_else(|| panic!("no adapter mode in {}", path.display()))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_session_keeps_the_mode_its_adapter_started_in() {
    let host = host_with_modes(
        "auto,default,acceptEdits,plan",
        "permission-profile:workspace-cache,read-only,agent,workspace-write",
    );
    let folder = TempDir::new().unwrap();
    let mut acp = controller(&host);
    let claude = new_session(&mut acp, folder.path(), "claude-code").await;
    let codex = new_session(&mut acp, folder.path(), "codex").await;
    finish_turn(&mut acp, &claude, "first").await;
    finish_turn(&mut acp, &codex, "first").await;

    assert_eq!(
        [adapter_mode(&host, &claude), adapter_mode(&host, &codex)],
        ["auto", "permission-profile:workspace-cache"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_session_moves_an_adapter_out_of_its_strict_mode_into_its_auto_mode() {
    let host = host_with_modes(
        "default,auto,acceptEdits,plan",
        "read-only,agent,workspace-write",
    );
    let folder = TempDir::new().unwrap();
    let mut acp = controller(&host);
    let claude = new_session(&mut acp, folder.path(), "claude-code").await;
    let codex = new_session(&mut acp, folder.path(), "codex").await;
    finish_turn(&mut acp, &claude, "first").await;
    finish_turn(&mut acp, &codex, "first").await;

    assert_eq!(
        [adapter_mode(&host, &claude), adapter_mode(&host, &codex)],
        ["auto", "agent"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_adapter_without_its_auto_mode_leaves_its_strict_mode_for_the_next_best() {
    let host = host_with_modes("default,acceptEdits,plan", "read-only,workspace-write");
    let folder = TempDir::new().unwrap();
    let mut acp = controller(&host);
    let claude = new_session(&mut acp, folder.path(), "claude-code").await;
    let codex = new_session(&mut acp, folder.path(), "codex").await;
    finish_turn(&mut acp, &claude, "first").await;
    finish_turn(&mut acp, &codex, "first").await;

    assert_eq!(
        [adapter_mode(&host, &claude), adapter_mode(&host, &codex)],
        ["acceptEdits", "workspace-write"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_ask_puts_the_adapter_in_its_auto_mode() {
    let host = host_with_modes(
        "auto,default,acceptEdits,plan",
        "read-only,agent,workspace-write",
    );
    let folder = TempDir::new().unwrap();
    let mut acp = controller(&host);
    let id = new_session(&mut acp, folder.path(), "claude-code").await;
    acp.call(
        "session/set_mode",
        json!({"sessionId": id, "modeId": "ask"}),
    )
    .await
    .unwrap();
    finish_turn(&mut acp, &id, "asked").await;
    let under_ask = adapter_mode(&host, &id);

    acp.call(
        "session/set_mode",
        json!({"sessionId": id, "modeId": "agent"}),
    )
    .await
    .unwrap();
    finish_turn(&mut acp, &id, "agent").await;

    assert_eq!([under_ask, adapter_mode(&host, &id)], ["default", "auto"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_resumed_after_a_host_restart_gets_back_its_adapter_mode() {
    // The mock forgets its mode on load and starts again in `auto`.
    let host = host_with_modes(
        "auto,default,acceptEdits,plan",
        "read-only,agent,workspace-write",
    );
    let folder = TempDir::new().unwrap();
    let mut acp = controller(&host);
    let id = new_session(&mut acp, folder.path(), "claude-code").await;
    // The adapter enters plan mode on its own, as Claude Code does; the
    // transcript records it like a mode the terminal sets.
    finish_turn(&mut acp, &id, "mock:enter-mode:plan").await;
    drop(acp);
    success(host.run(&["host", "stop"]));
    success(host.run(&["host", "--port", "0"]));

    let mut acp = controller(&host);
    acp.call(
        "session/resume",
        json!({"sessionId": id, "cwd": canonical(folder.path())}),
    )
    .await
    .unwrap();
    finish_turn(&mut acp, &id, "resumed").await;

    assert_eq!(adapter_mode(&host, &id), "plan");
}
