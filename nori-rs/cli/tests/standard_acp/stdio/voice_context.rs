use std::fs;
use std::os::unix::fs::PermissionsExt;

use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;

use super::FIXTURE;
use super::StdioHost;

const APPEND: &str = "_nori/session/append_context";
const CAPABILITY: &str = "/result/agentCapabilities/_meta/nori~1voiceContext";

fn start(broker: bool, version: Option<i32>, unsolicited: bool) -> StdioHost {
    let marker = if broker { "1" } else { "0" };
    let host = StdioHost::start_with_launch(
        json!({}),
        &[
            ("NORI_ACP_BROKER_LAUNCH", marker),
            (
                "RUST_LOG",
                "tungstenite::protocol=trace,tungstenite::protocol::frame=trace",
            ),
        ],
        &["--inherit-env"],
        |spec, home| {
            let adapter = home.join("codex-acp");
            fs::write(
                &adapter,
                format!(
                    "#!{}\n{}",
                    which::which("python3").unwrap().display(),
                    fs::read_to_string(FIXTURE).unwrap()
                ),
            )
            .unwrap();
            fs::set_permissions(&adapter, fs::Permissions::from_mode(0o700)).unwrap();
            spec["agent"] = json!("codex");
            spec["adapter"] = json!({"path":adapter,"version":"2.7.0"});
        },
    );
    if let Some(version) = version {
        fs::write(host.cwd.join("fixture-voice-version"), version.to_string()).unwrap();
    }
    if unsolicited {
        fs::write(host.cwd.join("fixture-voice-unsolicited"), "").unwrap();
    }
    fs::write(host.cwd.join("fixture-traffic"), "").unwrap();
    host
}

fn append(sid: &str, defer: bool) -> Value {
    json!({"sessionId":sid,"defer":defer,"entries":[{
        "id":"voice/final","role":"companion","text":"Private fixture line","revision":2
    }]})
}

#[tokio::test]
async fn voice_context_reaches_only_the_open_main_before_and_during_a_turn() {
    let mut host = start(true, Some(1), false);
    let initialized = host
        .call(1, "initialize", json!({"protocolVersion":1}))
        .await;
    assert_eq!(initialized.pointer(CAPABILITY), Some(&json!({"version":1})));
    assert_eq!(
        host.call(2, APPEND, append("0", false)).await["error"]["code"],
        -32602
    );

    let open = json!({"cwd":host.cwd,"mcpServers":[]});
    assert_eq!(
        host.call(3, "session/new", open.clone()).await["result"]["sessionId"],
        "0"
    );
    assert_eq!(
        host.call(4, "session/new", open).await["result"]["sessionId"],
        "1"
    );
    assert_eq!(
        host.call(5, APPEND, append("1", false)).await["error"]["code"],
        -32602
    );
    assert!(
        host.call(6, APPEND, append("nori-side-unknown", false))
            .await["error"]
            .is_object()
    );
    let before_idle = host.observed.len();
    let idle = host.call(7, APPEND, append("0", false)).await;
    assert_eq!(idle["result"], json!({"outcome":"appended"}));
    assert_eq!(host.observed[before_idle..], [idle]);
    assert_eq!(
        host.call(
            8,
            "session/fork",
            json!({"cwd":host.cwd,"sessionId":"0","mcpServers":[]})
        )
        .await["error"]["code"],
        -32601
    );

    host.send(
        json!({"jsonrpc":"2.0","id":9,"method":"session/prompt","params":{
            "sessionId":"0","prompt":[{"type":"text","text":"Independent turn"}]
        }}),
    )
    .await;
    let permission = host
        .receive(|message| message["method"] == "session/request_permission")
        .await;
    let before_busy = host.observed.len();
    let busy = host.call(10, APPEND, append("0", true)).await;
    assert_eq!(busy["result"], json!({"outcome":"staged"}));
    assert_eq!(host.observed[before_busy..], [busy]);
    host.send(json!({"jsonrpc":"2.0","id":permission["id"],"result":{
        "outcome":{"outcome":"selected","optionId":"allow-codex"}
    }}))
    .await;
    assert_eq!(
        host.receive(|message| message["id"] == 9).await["result"]["stopReason"],
        "end_turn"
    );
    assert_eq!(
        host.call(11, APPEND, append("0", false)).await["result"],
        json!({"outcome":"appended"})
    );

    let mut rejected = append("0", false);
    rejected["entries"][0]["id"] = json!("voice/error");
    let error = host.call(12, APPEND, rejected).await;
    assert_eq!(error["error"]["code"], -32603);
    assert!(error["error"].get("data").is_none());
    assert!(!error.to_string().contains("Private fixture line"));

    assert!(
        host.call(13, "session/close", json!({"sessionId":"0"}))
            .await["result"]
            .is_object()
    );
    assert_eq!(
        host.call(14, APPEND, append("0", false)).await["error"]["code"],
        -32602
    );
    let trace = fs::read_to_string(host.cwd.join("fixture-traffic")).unwrap();
    assert_eq!(
        trace.lines().collect::<Vec<_>>(),
        vec![
            "initialize -",
            "session/new -",
            "session/new -",
            "_nori/session/append_context 0",
            "session/prompt 0",
            "_nori/session/append_context 0",
            "_nori/session/append_context 0",
            "_nori/session/append_context 0",
            "session/close 0",
        ]
    );
    let (status, files) = host.finish().await;
    assert!(status.success());
    for file in fs::read_dir(files.0.path().join("log")).unwrap() {
        let log = fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(
            !log.contains("Private fixture line"),
            "managed transport logs include dialogue"
        );
    }
}

#[tokio::test]
async fn voice_context_can_reach_a_loaded_main_session_before_any_prompt() {
    let mut host = start(true, Some(1), false);
    let initialized = host
        .call(1, "initialize", json!({"protocolVersion":1}))
        .await;
    assert_eq!(initialized.pointer(CAPABILITY), Some(&json!({"version":1})));
    let loaded = host
        .call(
            2,
            "session/load",
            json!({
                "sessionId":"saved-1","cwd":host.cwd,"mcpServers":[]
            }),
        )
        .await;
    assert!(loaded["result"].is_object(), "{loaded}");
    assert_eq!(
        host.call(3, APPEND, append("saved-1", false)).await["result"],
        json!({"outcome":"appended"})
    );
    assert!(
        host.call(4, "session/delete", json!({"sessionId":"saved-1"}))
            .await["result"]
            .is_object()
    );
    assert_eq!(
        host.call(5, APPEND, append("saved-1", false)).await["error"]["code"],
        -32602
    );
    assert_eq!(
        fs::read_to_string(host.cwd.join("fixture-traffic"))
            .unwrap()
            .lines()
            .last(),
        Some("session/delete saved-1")
    );
    assert!(host.finish().await.0.success());
}

#[tokio::test]
async fn voice_context_requires_trusted_launch_and_exact_upstream_capability() {
    for (broker, version, unsolicited) in [
        (true, None, false),
        (true, Some(2), false),
        (false, Some(1), true),
    ] {
        let mut host = start(broker, version, unsolicited);
        let initialized = host
            .call(1, "initialize", json!({"protocolVersion":1}))
            .await;
        assert!(initialized.pointer(CAPABILITY).is_none(), "{initialized}");
        assert!(
            initialized
                .pointer("/result/agentCapabilities/sessionCapabilities/fork")
                .is_some()
        );
        assert_eq!(
            host.call(
                2,
                "session/load",
                json!({"sessionId":"saved-1","cwd":host.cwd,"mcpServers":[]})
            )
            .await["result"]["_meta"]["fixture"],
            "codex"
        );
        assert_eq!(
            host.call(3, APPEND, append("saved-1", false)).await["error"]["code"],
            -32601
        );
        assert!(host.finish().await.0.success());
    }
}
