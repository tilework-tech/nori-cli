//! Antigravity reports a failed turn as a reply that ends normally, and
//! records the failure in its conversation database. These tests run a
//! scripted agent that does both the way `agy` 1.5.13 does.
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::time::Duration;

use nori_acp_host::agent_error::agent_error;
use nori_acp_host::agent_error::agent_error_message;
use nori_acp_host::connection::ConnectionEvent;
use nori_acp_host::connection::acp_connection::AcpConnection;
use nori_acp_host::registry::get_agent_config;
use nori_protocol::AcpEvent;
use nori_protocol::acp::v1 as acp;
use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/antigravity");

/// What a client sees of one turn: the agent's text, and how the turn ended.
#[derive(Debug, PartialEq)]
struct Seen {
    text: Vec<String>,
    end: Result<acp::StopReason, Value>,
}

fn reply(text: &[&str]) -> Seen {
    Seen {
        text: text.iter().map(ToString::to_string).collect(),
        end: Ok(acp::StopReason::EndTurn),
    }
}

fn failed(text: &[&str], code: i32, message: &str, fields: Value) -> Seen {
    Seen {
        end: Err(json!({
            "code": code,
            "message": message,
            "data": {"nori/modelProviderError": fields},
        })),
        ..reply(text)
    }
}

/// One conversation with `agent`, a turn for each entry of `turns`.
async fn converse(agent: &str, env: &[&str], turns: Value) -> Vec<Seen> {
    let home = tempfile::tempdir().unwrap();
    let mut config = get_agent_config(agent).expect("built-in agent");
    config.command = "python3".to_string();
    config.args = vec![format!("{FIXTURES}/agent.py")];
    config
        .env
        .insert("HOME".into(), home.path().display().to_string());
    config.env.insert("TURNS".into(), turns.to_string());
    for key in env {
        config.env.insert((*key).into(), "1".into());
    }
    let mut connection = AcpConnection::spawn(
        &config,
        home.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("the scripted agent starts");
    let mut events = connection.take_event_receiver();
    let session = connection
        .create_session(home.path(), vec![])
        .await
        .expect("a session");

    let mut seen = Vec::new();
    for _ in turns.as_array().unwrap() {
        let (request, end) = connection
            .prompt_with_request_id(session.clone(), vec!["hi".into()], None, None)
            .await;
        let end = end.map_err(|error| {
            serde_json::to_value(agent_error(&error).expect("the agent's error")).unwrap()
        });
        let mut text = Vec::new();
        let recorded = loop {
            let event = tokio::time::timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("the turn's events arrive")
                .expect("the event stream stays open");
            let ConnectionEvent::Acp(event) = event else {
                continue;
            };
            match *event {
                AcpEvent::Notification(acp::AgentNotification::SessionNotification(
                    notification,
                )) => {
                    if let acp::SessionUpdate::AgentMessageChunk(chunk) = notification.update
                        && let acp::ContentBlock::Text(chunk) = chunk.content
                    {
                        text.push(chunk.text);
                    }
                }
                AcpEvent::Response {
                    request_id,
                    response,
                } if request_id == request => break response,
                _ => {}
            }
        };
        assert_eq!(
            recorded
                .err()
                .map(|error| serde_json::to_value(error).unwrap()),
            end.clone().err(),
            "the event stream and the caller agree on how the turn ended"
        );
        seen.push(Seen { text, end });
    }
    seen
}

fn google_error(code: i64, message: &str) -> Value {
    json!({
        "code": code,
        "short_error": format!("STATUS (code {code}): {message}"),
        "body": json!({"error": {"code": code, "message": message}}).to_string(),
    })
}

#[tokio::test]
async fn a_recorded_failure_fails_the_turn_with_its_status_and_reason() {
    let captured = json!({"captured": format!("{FIXTURES}/quota_step.bin")});
    let api_key = json!({
        "code": 400,
        "short_error": "agent executor error: Error 400, Message: API key not valid.",
        "info": json!({
            "@type": "type.googleapis.com/google.rpc.ErrorInfo",
            "reason": "API_KEY_INVALID",
        }).to_string(),
    });
    assert_eq!(
        converse(
            "gemini",
            &[],
            json!([
                [{"fail": google_error(401, "Bad login."), "say": "any text"}],
                [{"fail": captured, "say": "any text"}],
                [{"fail": api_key, "say": "any text"}],
            ])
        )
        .await,
        vec![
            failed(&[], -32000, "Bad login.", json!({"httpStatus": 401})),
            failed(
                &[],
                -32603,
                "You have exhausted your quota on this model.",
                json!({
                    "httpStatus": 429,
                    "reason": "QUOTA_EXHAUSTED",
                })
            ),
            failed(
                &[],
                -32603,
                "agent executor error: Error 400, Message: API key not valid.",
                json!({"httpStatus": 400, "reason": "API_KEY_INVALID"})
            ),
        ]
    );
}

#[tokio::test]
async fn a_failure_keeps_the_answer_before_it_and_the_conversation_goes_on() {
    assert_eq!(
        converse(
            "gemini",
            &[],
            json!([
                [{"answer": "I ran the tests."}, {"fail": google_error(503, "Down."), "say": "any text"}],
                [{"answer": "Back again."}],
                // Nothing is recorded, so the last step is not an error.
                [{"say": "A notice."}],
            ])
        )
        .await,
        vec![
            failed(&["I ran the tests."], -32603, "Down.", json!({"httpStatus": 503})),
            reply(&["Back again."]),
            reply(&["A notice."]),
        ]
    );
}

#[tokio::test]
async fn a_turn_that_recovers_from_an_error_is_not_a_failure() {
    let retry = json!({"short_error": "API error (attempt 1): STATUS (code 429)"});
    assert_eq!(
        converse(
            "gemini",
            &[],
            json!([[{"fail": retry, "say": "Working on it."}, {"answer": "Done."}]])
        )
        .await,
        vec![reply(&["Working on it.", "Done."])]
    );
}

#[tokio::test]
async fn a_stopped_turn_stays_stopped() {
    assert_eq!(
        converse(
            "gemini",
            &[],
            json!([[{"fail": google_error(503, "Down."), "say": "Down."}, {"stop": "cancelled"}]])
        )
        .await,
        vec![Seen {
            text: vec!["Down.".to_string()],
            end: Ok(acp::StopReason::Cancelled),
        }]
    );
}

#[tokio::test]
async fn a_failure_with_no_models_to_run_says_so() {
    // A failure inside `agy` has a gRPC code, not an HTTP status.
    let failure = json!({"code": 2, "short_error": "plan model not specified"});
    let turns = json!([[{"fail": failure, "say": "any text"}]]);
    assert_eq!(
        converse("gemini", &["NO_MODELS"], turns.clone()).await,
        vec![failed(
            &[],
            -32603,
            "Google returned no models. Check your sign-in and quota.",
            json!({"noModels": true})
        )]
    );
    assert_eq!(
        converse("gemini", &[], turns).await,
        vec![failed(&[], -32603, "plan model not specified", json!({}))]
    );
}

#[tokio::test]
async fn text_that_looks_like_an_error_is_a_reply_unless_one_is_recorded() {
    let text = "\n⚠ UNAVAILABLE (code 503): The service is currently unavailable.\n";
    let turns = json!([[{"answer": text}]]);
    assert_eq!(
        converse("gemini", &[], turns.clone()).await,
        vec![reply(&[text])]
    );
    assert_eq!(
        converse("gemini", &["NO_DATABASE"], turns).await,
        vec![reply(&[text])]
    );
}

#[tokio::test]
async fn other_agents_are_left_alone() {
    assert_eq!(
        converse(
            "opencode",
            &[],
            json!([[{"fail": google_error(503, "Down."), "say": "Down."}]])
        )
        .await,
        vec![reply(&["Down."])]
    );
}

#[test]
fn the_fields_for_programs_are_not_shown() {
    let error: acp::Error = serde_json::from_value(json!({
        "code": -32603,
        "message": "Your credits are spent.",
        "data": {"nori/modelProviderError": {"httpStatus": 402}},
    }))
    .unwrap();
    assert_eq!(
        agent_error_message(&error, "Antigravity", ""),
        "Antigravity couldn't complete the request: Your credits are spent."
    );
}
