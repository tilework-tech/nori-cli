//! `_nori/session/shell` on a managed binding, seen from both sides: the
//! client that asks, and the agent that must not be involved.

use std::path::Path;
use std::time::Duration;

use futures::SinkExt;
use futures::StreamExt;
use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;
use tokio_util::codec::Framed;
use tokio_util::codec::LinesCodec;

use super::StandardAcpConnection;
use super::connect;
use crate::backend::managed_additions::ManagedSessionAdditions;

struct Binding {
    root: tempfile::TempDir,
    client: StandardAcpConnection,
    agent: Framed<tokio::io::DuplexStream, LinesCodec>,
    next_id: i64,
}

impl Binding {
    /// A binding with one open session, `s`.
    async fn open() -> Self {
        let root = tempfile::tempdir().expect("temp dir");
        let mut binding = Self::connect(root);
        binding
            .relayed(
                "initialize",
                json!({"protocolVersion":1}),
                json!({
                    "protocolVersion":1,
                    "agentCapabilities":{},
                    "_meta":{"steering":{"supported":true}},
                }),
            )
            .await;
        let cwd = binding.root.path().to_owned();
        binding
            .relayed(
                "session/new",
                json!({"cwd":cwd,"mcpServers":[]}),
                json!({"sessionId":"s"}),
            )
            .await;
        binding
    }

    fn connect(root: tempfile::TempDir) -> Self {
        let cwd: &Path = root.path();
        let (agent, host) = tokio::io::duplex(1 << 20);
        let (reader, writer) = tokio::io::split(host);
        let additions =
            ManagedSessionAdditions::new(cwd.into(), cwd.into(), "fixture".into(), false, false);
        let client = connect(reader, writer, cwd.into(), additions, false, false);
        Self {
            root,
            client,
            agent: Framed::new(agent, LinesCodec::new()),
            next_id: 1,
        }
    }

    async fn send(&mut self, method: &str, params: Value) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        self.client
            .input
            .send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await
            .expect("host is running");
        id
    }

    /// The next message the client gets.
    async fn next(&mut self) -> Value {
        tokio::time::timeout(Duration::from_secs(10), self.client.output.recv())
            .await
            .expect("the host should answer")
            .expect("host is running")
    }

    async fn reply(&mut self, id: i64) -> Value {
        loop {
            let message = self.next().await;
            if message["id"] == id {
                return message;
            }
        }
    }

    async fn agent_receives(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(10), self.agent.next())
            .await
            .expect("the agent should be asked")
            .expect("agent connection is open")
            .expect("a line");
        serde_json::from_str(&line).expect("JSON")
    }

    async fn agent_sends(&mut self, message: Value) {
        self.agent.send(message.to_string()).await.expect("send");
    }

    async fn relayed(&mut self, method: &str, params: Value, result: Value) -> Value {
        let id = self.send(method, params).await;
        let request = self.agent_receives().await;
        assert_eq!(request["method"], method);
        self.agent_sends(json!({"jsonrpc":"2.0","id":id,"result":result}))
            .await;
        self.reply(id).await;
        request
    }

    async fn shell(&mut self, operation: &str, command: &str) -> i64 {
        self.send(
            "_nori/session/shell",
            json!({"sessionId":"s","operationId":operation,"command":command}),
        )
        .await
    }

    /// The shell events up to and including `finished`, output joined.
    async fn finished(&mut self, operation: &str) -> (String, i64) {
        let mut output = Vec::new();
        loop {
            let message = self.next().await;
            let event = &message["params"]["update"]["_meta"]["nori/userShell"];
            if event["operation_id"] != operation {
                continue;
            }
            match event["state"].as_str() {
                Some("output") => output.extend(
                    serde_json::from_value::<Vec<u8>>(event["chunk"].clone()).expect("bytes"),
                ),
                Some("finished") => {
                    return (
                        String::from_utf8(output).expect("text"),
                        event["exit_code"].as_i64().expect("exit code"),
                    );
                }
                _ => {}
            }
        }
    }
}

#[tokio::test]
async fn the_host_runs_the_command_itself_and_the_agent_hears_nothing() {
    let mut binding = Binding::open().await;
    let cwd = binding.root.path().to_owned();
    let id = binding.shell("op", "pwd -P; exit 3").await;

    let started = binding.next().await;
    assert_eq!(
        started,
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{
            "sessionUpdate":"session_info_update",
            "_meta":{"nori/userShell":{
                "state":"started","operation_id":"op","command":"pwd -P; exit 3","cwd":cwd,
            }},
        }}})
    );
    assert_eq!(
        binding.next().await,
        json!({"jsonrpc":"2.0","id":id,"result":{}})
    );
    let folder = cwd.canonicalize().expect("real path");
    assert_eq!(
        binding.finished("op").await,
        (format!("{}\n", folder.display()), 3)
    );

    // The next thing the agent hears is the next prompt.
    binding
        .send("session/prompt", json!({"sessionId":"s","prompt":[]}))
        .await;
    assert_eq!(binding.agent_receives().await["method"], "session/prompt");
}

#[tokio::test]
async fn a_slow_command_and_a_running_turn_do_not_hold_each_other_up() {
    let mut binding = Binding::open().await;
    let turn = binding
        .send("session/prompt", json!({"sessionId":"s","prompt":[]}))
        .await;
    binding.agent_receives().await;
    let shell = binding.shell("slow", "sleep 60").await;
    assert_eq!(binding.reply(shell).await["result"], json!({}));

    let update = json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{
        "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"still here"}}}});
    binding.agent_sends(update.clone()).await;
    assert_eq!(binding.next().await, update);
    binding
        .agent_sends(json!({"jsonrpc":"2.0","id":turn,"result":{"stopReason":"end_turn"}}))
        .await;
    assert_eq!(
        binding.reply(turn).await["result"]["stopReason"],
        "end_turn"
    );

    let cancel = binding
        .send(
            "_nori/session/shell/cancel",
            json!({"sessionId":"s","operationId":"slow"}),
        )
        .await;
    let (_, code) = binding.finished("slow").await;
    assert_eq!(code, 130);
    let _ = cancel;
}

#[tokio::test]
async fn a_resent_request_does_not_run_the_command_again() {
    let mut binding = Binding::open().await;
    binding.shell("op", "echo run >> log").await;
    binding.finished("op").await;
    let again = binding.shell("op", "echo run >> log").await;
    assert_eq!(binding.reply(again).await["result"], json!({}));
    let marker = binding.shell("after", "true").await;
    binding.reply(marker).await;
    binding.finished("after").await;
    let log = std::fs::read_to_string(binding.root.path().join("log")).expect("log");
    assert_eq!(log, "run\n");
}

#[tokio::test]
async fn closing_the_session_stops_its_commands() {
    let mut binding = Binding::open().await;
    let shell = binding
        .shell("op", "(sleep 2; touch survived) & wait")
        .await;
    assert_eq!(binding.reply(shell).await["result"], json!({}));
    binding
        .relayed("session/close", json!({"sessionId":"s"}), json!({}))
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!binding.root.path().join("survived").exists());
}

#[tokio::test]
async fn bad_requests_run_nothing() {
    let mut binding = Binding::open().await;
    for (params, code) in [
        (json!({"sessionId":"other","command":"touch ran"}), -32002),
        (json!({"sessionId":"s","command":"  "}), -32602),
        (json!({"sessionId":"s"}), -32602),
    ] {
        let id = binding.send("_nori/session/shell", params).await;
        assert_eq!(binding.reply(id).await["error"]["code"], code);
    }
    assert!(!binding.root.path().join("ran").exists());
}

#[tokio::test]
async fn an_agent_cannot_pose_as_the_users_shell() {
    let mut binding = Binding::open().await;
    binding
        .agent_sends(
            json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{
            "sessionUpdate":"session_info_update","title":"kept",
            "_meta":{"nori/userShell":{"state":"finished","operation_id":"x","exit_code":0},"other":1}}}}),
        )
        .await;
    assert_eq!(
        binding.next().await["params"]["update"],
        json!({"sessionUpdate":"session_info_update","title":"kept","_meta":{"other":1}})
    );
}
