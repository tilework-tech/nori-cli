//! A hosted machine runs Antigravity under `nori host --stdio --launch`, which
//! relays its frames to the broker.
use pretty_assertions::assert_eq;
use serde_json::json;

use super::stdio::StdioHost;

const AGENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../acp-host/tests/fixtures/antigravity/agent.py"
);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hosted_antigravity_failure_reaches_the_broker_as_an_error() {
    let failure = json!({
        "code": 402,
        "body": json!({"error": {"message": "Your credits are spent."}}).to_string(),
    });
    let turns = json!([[{"fail": failure, "say": "any text"}]]);
    let env = json!({"TURNS": turns.to_string()});
    let mut host = StdioHost::start_with_launch(env, &[], &[], |spec, _| {
        spec["agent"] = json!("gemini");
        spec["adapter"]["args"] = json!([AGENT]);
    });
    host.call(1, "initialize", json!({"protocolVersion":1}))
        .await;
    let cwd = host.cwd.clone();
    host.call(2, "session/new", json!({"cwd":cwd,"mcpServers":[]}))
        .await;
    let prompt = json!({"sessionId":"s1","prompt":[{"type":"text","text":"hi"}]});
    assert_eq!(
        host.call(3, "session/prompt", prompt).await,
        json!({"jsonrpc":"2.0","id":3,"error":{
            "code":-32603,
            "message":"Your credits are spent.",
            "data":{"nori/modelProviderError":{"httpStatus":402}},
        }})
    );
}
