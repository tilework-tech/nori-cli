//! `nori exec` with an agent that only the ACP registry knows. The registry,
//! its server and the agent's download are synthetic.
#![cfg(unix)]

use std::io;
use std::path::Path;
use std::process::Output;

use assert_cmd::Command;
use nori_harness::remote_agent::ManagedClient;
use pretty_assertions::assert_eq;
use serde_json::json;
use sha2::Digest;
use tempfile::TempDir;
use wiremock::Mock;
use wiremock::MockServer;
use wiremock::ResponseTemplate;
use wiremock::matchers::path;

/// What the registry publishes for the agent: a bare executable that runs the
/// mock ACP agent.
const PROGRAM: &str = r#"#!/bin/sh
[ "$*" = "acp --quiet" ] && [ "$MAPLE_MODE" = "registry" ] || exit 64
export MOCK_AGENT_ECHO_PROMPT=1
exec "$FIXTURE_BIN"
"#;

async fn publish(server: &MockServer, version: &str) {
    let digest: String = sha2::Sha256::digest(PROGRAM)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let target = json!({
        "archive": format!("{}/{version}/maple", server.uri()),
        "sha256": digest,
        "cmd": "./maple",
        "args": ["acp", "--quiet"],
        "env": {"MAPLE_MODE": "registry"},
    });
    let targets: serde_json::Map<String, serde_json::Value> = [
        "darwin-aarch64",
        "darwin-x86_64",
        "linux-aarch64",
        "linux-aarch64-musl",
        "linux-x86_64",
        "linux-x86_64-musl",
    ]
    .into_iter()
    .map(|platform| (platform.to_owned(), target.clone()))
    .collect();
    Mock::given(path("/registry.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "version": "1.0.0",
            "agents": [{
                "id": "maple", "name": "Maple", "version": version, "description": "Synthetic",
                "distribution": {"binary": targets},
            }],
        })))
        .mount(server)
        .await;
    Mock::given(path(format!("/{version}/maple")))
        .respond_with(ResponseTemplate::new(200).set_body_string(PROGRAM))
        .mount(server)
        .await;
}

/// Run `nori exec` with the registry agent, off this test's async runtime.
async fn exec(home: &Path, registry: String) -> Result<Output, Box<dyn std::error::Error>> {
    let agent = std::env::var("MOCK_ACP_AGENT_BIN").map_err(|_| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "MOCK_ACP_AGENT_BIN must point to the built mock_acp_agent binary",
        )
    })?;
    let mut command = Command::cargo_bin("nori")?;
    command
        .env_clear()
        .current_dir(home)
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("NORI_HOME", home)
        .env("NORI_ACP_REGISTRY_URL", registry)
        .env("FIXTURE_BIN", agent)
        .args(["--agent", "maple", "exec", "registry fixture"]);
    Ok(tokio::task::spawn_blocking(move || command.output()).await??)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_registry_agent_starts_by_its_id_and_then_without_a_network()
-> Result<(), Box<dyn std::error::Error>> {
    let home = TempDir::new()?;
    let server = MockServer::start().await;
    publish(&server, "1.0.0").await;
    let registry = format!("{}/registry.json", server.uri());

    let first = exec(home.path(), registry.clone()).await?;
    let stderr = String::from_utf8(first.stderr)?;
    assert!(first.status.success(), "{stderr}");
    assert_eq!(String::from_utf8(first.stdout)?, "registry fixture\n");
    assert!(
        stderr.contains("Downloading Maple 1.0.0 from 127.0.0.1…"),
        "{stderr}"
    );

    drop(server);
    let offline = exec(home.path(), registry).await?;
    assert!(offline.status.success());
    assert_eq!(
        (
            String::from_utf8(offline.stdout)?,
            String::from_utf8(offline.stderr)?
        ),
        ("registry fixture\n".to_owned(), String::new())
    );
    Ok(())
}

/// A background host outlives registry updates, so it looks an agent up before
/// it refuses it.
#[tokio::test(flavor = "multi_thread")]
async fn a_running_host_accepts_an_agent_it_had_not_heard_of()
-> Result<(), Box<dyn std::error::Error>> {
    let home = TempDir::new()?;
    let server = MockServer::start().await;
    publish(&server, "1.0.0").await;
    let host = |args: &'static [&'static str]| {
        let mut command = Command::cargo_bin("nori").expect("nori is built");
        command
            .env_clear()
            .current_dir(home.path())
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("NORI_HOME", home.path())
            .env(
                "NORI_ACP_REGISTRY_URL",
                format!("{}/registry.json", server.uri()),
            )
            .args(args);
        tokio::task::spawn_blocking(move || command.output())
    };
    let started = host(&["host", "--port", "0"]).await??;
    assert!(started.status.success(), "{started:?}");
    let asked = async {
        let read = |file: &str| std::fs::read_to_string(home.path().join("host").join(file));
        let state: serde_json::Value = serde_json::from_str(&read("state.json")?)?;
        let endpoint = state["endpoint"].as_str().ok_or("no endpoint")?;
        let mut client = ManagedClient::connect(endpoint, read("token")?.trim()).await?;
        client.request("initialize", json!({})).await?;
        let mut accepted = Vec::new();
        for agent in ["maple", "no-such-agent"] {
            let params = json!({"cwd": home.path().canonicalize()?, "agent": agent});
            let reply = client.request("_nori/host/prepare_agent", params).await;
            accepted.push(reply.is_ok());
        }
        Ok::<_, Box<dyn std::error::Error>>(accepted)
    }
    .await;
    host(&["host", "stop"]).await??;

    assert_eq!(asked?, [true, false]);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_no_registry_knows_is_reported_as_unknown()
-> Result<(), Box<dyn std::error::Error>> {
    let home = TempDir::new()?;

    let output = exec(home.path(), "http://127.0.0.1:9/registry.json".into()).await?;

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.contains("unknown agent maple"), "{stderr}");
    Ok(())
}
