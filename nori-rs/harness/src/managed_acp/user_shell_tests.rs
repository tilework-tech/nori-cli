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
            ManagedSessionAdditions::new(cwd.into(), cwd.into(), "fixture".into(), false, false)
                .with_user_shell(
                    [("PATH", "/usr/bin:/bin"), ("BINDING", "aster")]
                        .map(|(name, value)| (name.to_owned(), value.to_owned()))
                        .into(),
                );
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
        let mut output = String::new();
        loop {
            let message = self.next().await;
            let event = &message["params"]["update"]["_meta"]["nori/userShell"];
            if event["operationId"] != operation {
                continue;
            }
            match event["state"].as_str() {
                Some("output") => output.push_str(event["text"].as_str().expect("text")),
                Some("finished") => {
                    return (output, event["exitCode"].as_i64().expect("exit code"));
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
                "state":"started","operationId":"op","command":"pwd -P; exit 3","cwd":cwd,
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
            "_meta":{"nori/userShell":{"state":"finished","operationId":"x","exitCode":0},"other":1}}}}),
        )
        .await;
    assert_eq!(
        binding.next().await["params"]["update"],
        json!({"sessionUpdate":"session_info_update","title":"kept","_meta":{"other":1}})
    );
}

fn user(text: &str) -> Value {
    json!([{"type":"text","text":text}])
}

/// The text blocks of a request the agent got, and who each is for.
fn blocks(request: &Value) -> Vec<(String, Value)> {
    request["params"]["prompt"]
        .as_array()
        .expect("a prompt")
        .iter()
        .map(|block| {
            (
                block["text"].as_str().expect("text").to_owned(),
                block["annotations"]["audience"].clone(),
            )
        })
        .collect()
}

impl Binding {
    async fn run(&mut self, operation: &str, command: &str) {
        self.shell(operation, command).await;
        self.finished(operation).await;
    }

    /// Send a message, and return what the agent got for it.
    async fn say(&mut self, method: &str, text: &str, answer: Value) -> Vec<(String, Value)> {
        let id = self
            .send(method, json!({"sessionId":"s","prompt":user(text)}))
            .await;
        let request = self.agent_receives().await;
        assert_eq!(request["method"], method);
        let mut reply = json!({"jsonrpc":"2.0","id":id});
        for (key, value) in answer.as_object().expect("an answer") {
            reply[key] = value.clone();
        }
        self.agent_sends(reply).await;
        self.reply(id).await;
        blocks(&request)
    }

    async fn prompt(&mut self, text: &str) -> Vec<(String, Value)> {
        let done = json!({"result":{"stopReason":"end_turn"}});
        self.say("session/prompt", text, done).await
    }
}

#[tokio::test]
async fn the_agent_gets_the_output_with_the_next_message_only() {
    let mut binding = Binding::open().await;
    binding.run("op", "echo two failed; exit 1").await;

    let first = binding.prompt("fix that").await;
    assert_eq!(first[0], ("fix that".to_string(), Value::Null));
    assert_eq!(first.len(), 2);
    let (context, audience) = &first[1];
    assert!(
        context.contains("$ echo two failed; exit 1\nexit code: 1\ntwo failed"),
        "{context}"
    );
    assert_eq!(audience, &json!(["assistant"]));

    assert_eq!(
        binding.prompt("thanks").await,
        vec![("thanks".to_string(), Value::Null)]
    );
}

#[tokio::test]
async fn a_private_command_never_reaches_the_agent() {
    let mut binding = Binding::open().await;
    let id = binding
        .send(
            "_nori/session/shell",
            json!({"sessionId":"s","operationId":"op","command":"echo secret","private":true}),
        )
        .await;
    assert_eq!(
        binding.next().await["params"]["update"]["_meta"]["nori/userShell"]["private"],
        true
    );
    assert_eq!(binding.reply(id).await["result"], json!({}));
    binding.finished("op").await;
    assert_eq!(binding.prompt("hi").await.len(), 1);
}

#[tokio::test]
async fn a_slash_command_does_not_take_the_output() {
    let mut binding = Binding::open().await;
    binding.run("op", "echo kept").await;
    assert_eq!(binding.prompt("/compact").await.len(), 1);
    assert_eq!(binding.prompt("now fix it").await.len(), 2);
}

#[tokio::test]
async fn a_message_that_steers_a_turn_carries_the_output_unless_it_is_refused() {
    let mut binding = Binding::open().await;
    binding.run("op", "echo kept").await;
    for (answer, carried) in [
        (
            json!({"result":{"outcome":"promptRequired","reason":"noRunningTurn"}}),
            2,
        ),
        (json!({"error":{"code":-32601,"message":"no"}}), 2),
        (json!({"result":{"outcome":"injected"}}), 2),
        (json!({"result":{"outcome":"injected"}}), 1),
    ] {
        let sent = binding.say("_session/steering", "look", answer).await;
        assert_eq!(sent.len(), carried);
    }
}

#[tokio::test]
async fn a_failed_prompt_keeps_the_output_for_the_next_one() {
    let mut binding = Binding::open().await;
    binding.run("op", "echo kept").await;
    let refused = json!({"error":{"code":-32000,"message":"sign in"}});
    assert_eq!(binding.say("session/prompt", "one", refused).await.len(), 2);
    assert_eq!(binding.prompt("two").await.len(), 2);
    assert_eq!(binding.prompt("three").await.len(), 1);
}

#[tokio::test]
async fn unsent_output_outlives_the_host() {
    let mut binding = Binding::open().await;
    binding.run("op", "echo yesterday").await;
    let root = binding.root;
    drop(binding.client);

    let mut binding = Binding::connect(root);
    binding
        .relayed(
            "initialize",
            json!({"protocolVersion":1}),
            json!({"protocolVersion":1}),
        )
        .await;
    let cwd = binding.root.path().to_owned();
    binding
        .relayed(
            "session/load",
            json!({"sessionId":"s","cwd":cwd,"mcpServers":[]}),
            json!({}),
        )
        .await;
    let sent = binding.prompt("fix that").await;
    assert!(sent[1].0.contains("yesterday"), "{sent:?}");
}

#[tokio::test]
async fn clients_never_see_the_added_context_as_a_message() {
    let mut binding = Binding::open().await;
    binding.run("op", "echo kept").await;
    let sent = binding.prompt("fix that").await;
    let echo = |text: &str| {
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{
            "sessionUpdate":"user_message_chunk","content":{"type":"text","text":text}}}})
    };
    binding.agent_sends(echo("fix that")).await;
    binding.agent_sends(echo(&sent[1].0)).await;
    binding
        .agent_sends(echo(&format!("again\n{}", sent[1].0)))
        .await;
    assert_eq!(binding.next().await, echo("fix that"));
    assert_eq!(binding.next().await, echo("again"));
}

#[tokio::test]
async fn commands_run_in_the_bindings_environment_only() {
    let mut binding = Binding::open().await;
    binding
        .shell("op", "echo $BINDING:${CARGO_MANIFEST_DIR-unset}")
        .await;
    assert_eq!(binding.finished("op").await, ("aster:unset\n".into(), 0));
}

#[tokio::test]
async fn a_follow_up_that_steers_carries_the_output_too() {
    let mut binding = Binding::open().await;
    binding.run("op", "echo kept").await;
    let turn = binding
        .send(
            "session/prompt",
            json!({"sessionId":"s","prompt":user("/start")}),
        )
        .await;
    binding.agent_receives().await;
    for (message, answer, carried) in [
        ("one", json!({"outcome":"rejected"}), 2),
        ("two", json!({"outcome":"injected"}), 2),
        ("three", json!({"outcome":"injected"}), 1),
    ] {
        let id = binding
            .send(
                "_nori/session/follow_up",
                json!({"session_id":"s","expected_turn":turn,"message_id":message,
                    "intent":"steer","prompt":user(message)}),
            )
            .await;
        let steer = binding.agent_receives().await;
        assert_eq!(steer["method"], "_session/steering");
        assert_eq!(blocks(&steer).len(), carried, "{message}");
        binding
            .agent_sends(json!({"jsonrpc":"2.0","id":steer["id"],"result":answer}))
            .await;
        binding.reply(id).await;
    }
}
