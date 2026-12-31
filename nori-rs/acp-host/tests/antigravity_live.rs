//! Runs the installed `agy` against a fake Google, to check that it still
//! records failed turns where `antigravity.rs` reads them. Run it whenever the
//! `agy` version changes. It needs no account and no network:
//!
//! `cargo test -p nori-acp-host --test antigravity_live -- --ignored`
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use nori_acp_host::agent_error::agent_error;
use nori_acp_host::connection::acp_connection::AcpConnection;
use nori_acp_host::registry::get_agent_config;
use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;
use wiremock::Mock;
use wiremock::MockServer;
use wiremock::ResponseTemplate;
use wiremock::matchers::any;
use wiremock::matchers::path_regex;

fn google_error(status: u16, message: &str, details: Value) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({
        "error": {"code": status, "message": message, "details": details},
    }))
}

/// The error one prompt ends with when Google lists `models` and answers the
/// prompt with `answer`.
async fn failure(models: Value, answer: ResponseTemplate) -> Value {
    let google = MockServer::start().await;
    let tier = json!({"id": "g1-pro-tier", "name": "Pro", "isDefault": true});
    for (endpoint, response) in [
        (
            ":loadCodeAssist$",
            ResponseTemplate::new(200).set_body_json(json!({
                "currentTier": tier,
                "paidTier": tier,
                "allowedTiers": [tier],
                "cloudaicompanionProject": "fake-project",
            })),
        ),
        (
            ":fetchAvailableModels$",
            ResponseTemplate::new(200).set_body_json(models),
        ),
        ("[gG]enerateContent$", answer),
    ] {
        Mock::given(path_regex(endpoint))
            .respond_with(response)
            .mount(&google)
            .await;
    }
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .with_priority(10)
        .mount(&google)
        .await;

    let home = tempfile::tempdir().unwrap();
    let store = home.path().join(".gemini/antigravity-cli");
    std::fs::create_dir_all(&store).unwrap();
    std::fs::write(store.join("settings.json"), "{}").unwrap();
    std::fs::write(
        store.join("antigravity-oauth-token"),
        json!({
            "token": {
                "access_token": "dummy",
                "refresh_token": "dummy",
                "token_type": "Bearer",
                "expiry": "2099-01-01T00:00:00Z",
            },
            "auth_method": "consumer",
        })
        .to_string(),
    )
    .unwrap();

    let mut config = get_agent_config("gemini").expect("built-in agent");
    config.command = "agy".to_string();
    config.args = ["acp", "--disable-telemetry", "--cloud_code_endpoint"]
        .map(str::to_string)
        .into();
    config.args.push(google.uri());
    for (key, value) in [
        ("HOME", home.path().to_str().unwrap()),
        // Nothing but the fake is reachable.
        ("HTTPS_PROXY", "http://127.0.0.1:9"),
        ("NO_PROXY", "127.0.0.1"),
    ] {
        config.env.insert(key.into(), value.into());
    }
    let connection = AcpConnection::spawn(
        &config,
        home.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("agy starts");
    let session = connection
        .create_session(home.path(), vec![])
        .await
        .expect("a session");
    let error = connection
        .prompt(session, vec!["hi".into()])
        .await
        .expect_err("the prompt fails");
    serde_json::to_value(agent_error(&error).expect("the agent's error")).unwrap()
}

#[tokio::test]
#[ignore = "needs an installed agy"]
async fn agy_records_why_a_turn_failed() {
    let models = json!({
        "defaultAgentModelId": "gemini-3-flash",
        "models": {"gemini-3-flash": {
            "displayName": "Gemini Flash",
            "model": "MODEL_PLACEHOLDER_M18",
            "apiProvider": "API_PROVIDER_GOOGLE_GEMINI",
            "modelProvider": "MODEL_PROVIDER_GOOGLE",
            "maxTokens": 1000000,
            "maxOutputTokens": 65535,
            "recommended": true,
            "quotaInfo": {"remainingFraction": 1},
        }},
        "agentModelSorts": [{
            "displayName": "Recommended",
            "groups": [{"modelIds": ["gemini-3-flash"]}],
        }],
    });
    assert_eq!(
        failure(
            models.clone(),
            google_error(403, "Not eligible.", json!([]))
        )
        .await,
        json!({
            "code": -32603,
            "message": "Not eligible.",
            "data": {"nori/modelProviderError": {"httpStatus": 403}},
        })
    );
    let quota = json!([{
        "@type": "type.googleapis.com/google.rpc.ErrorInfo",
        "reason": "QUOTA_EXHAUSTED",
        "domain": "cloudcode-pa.googleapis.com",
    }]);
    assert_eq!(
        failure(models, google_error(429, "Quota spent.", quota)).await,
        json!({
            "code": -32603,
            "message": "Quota spent.",
            "data": {"nori/modelProviderError": {
                "httpStatus": 429,
                "reason": "QUOTA_EXHAUSTED",
            }},
        })
    );
    assert_eq!(
        failure(json!({"models": {}}), ResponseTemplate::new(500)).await,
        json!({
            "code": -32603,
            "message": "Google returned no models. Check your sign-in and quota.",
            "data": {"nori/modelProviderError": {"noModels": true}},
        })
    );
}
