//! The link against a small copy of the TV service's rules.
#![allow(clippy::expect_used)]

use std::sync::Arc;
use std::sync::Mutex;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::post;
use nori_tv::LinkError;
use nori_tv::TvLink;
use nori_tv::proxy;
use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

const CODE: &str = "ABCD2345";

/// One connector. Its tokens are `pca_<n>` and `pcr_<n>`.
#[derive(Default)]
struct Service {
    generation: i64,
    lifetime_seconds: i64,
    revoked: bool,
    tvs: Vec<String>,
    refused_by_expiry: bool,
    calls: Vec<Value>,
}

type Shared = Arc<Mutex<Service>>;

fn sign_in(service: &Service) -> Value {
    let expires = chrono::Utc::now() + chrono::Duration::seconds(service.lifetime_seconds);
    json!({
        "connector_id": "connector",
        "access_token": format!("pca_{}", service.generation),
        "refresh_token": format!("pcr_{}", service.generation),
        "access_expires_at": expires.to_rfc3339(),
        "refresh_expires_at": "9999-12-31T23:59:59.999Z",
    })
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("authorization")?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

async fn pair(State(service): State<Shared>, headers: HeaderMap, body: Json<Value>) -> Response {
    let mut service = service.lock().expect("lock");
    if body["pairing_code"] != CODE {
        return StatusCode::CONFLICT.into_response();
    }
    let known = bearer(&headers).map(str::to_string);
    let mut answer = match known {
        Some(token) if token == format!("pca_{}", service.generation) => json!({}),
        Some(_) => return StatusCode::UNAUTHORIZED.into_response(),
        None => {
            service.generation += 1;
            service.revoked = false;
            sign_in(&service)
        }
    };
    let name = body["nickname"].as_str().expect("nickname").to_string();
    answer["connection"] = json!({ "connection_id": format!("tv-{name}") });
    service.tvs.push(name);
    (StatusCode::CREATED, Json(answer)).into_response()
}

async fn refresh(State(service): State<Shared>, headers: HeaderMap) -> Response {
    let mut service = service.lock().expect("lock");
    if service.revoked || bearer(&headers) != Some(&format!("pcr_{}", service.generation)) {
        service.revoked = true;
        return StatusCode::UNAUTHORIZED.into_response();
    }
    service.generation += 1;
    service.lifetime_seconds = 900;
    service.refused_by_expiry = false;
    Json(sign_in(&service)).into_response()
}

async fn mcp(State(service): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let mut service = service.lock().expect("lock");
    let current = format!("pca_{}", service.generation);
    if service.refused_by_expiry || service.revoked || bearer(&headers) != Some(&current) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    service
        .calls
        .push(serde_json::from_slice(&body).expect("json"));
    let answer = json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [] } });
    (
        [
            ("content-type", "text/event-stream"),
            ("mcp-session-id", "session"),
        ],
        format!("event: message\ndata: {answer}\n\n"),
    )
        .into_response()
}

async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind");
    let origin = format!("http://{}", listener.local_addr().expect("address"));
    tokio::spawn(async move { axum::serve(listener, router).await });
    origin
}

async fn start(lifetime_seconds: i64) -> (Shared, String, TempDir) {
    let service: Shared = Arc::new(Mutex::new(Service {
        lifetime_seconds,
        ..Service::default()
    }));
    let origin = serve(
        Router::new()
            .route("/mcp/connector/pair", post(pair))
            .route("/mcp/connector/refresh", post(refresh))
            .route("/mcp/connector", post(mcp))
            .with_state(Arc::clone(&service)),
    )
    .await;
    (service, origin, tempfile::tempdir().expect("tempdir"))
}

fn link(home: &TempDir, origin: &str) -> TvLink {
    TvLink::with_origin(home.path(), origin).expect("link")
}

#[tokio::test]
async fn links_a_first_tv_and_adds_a_second_to_the_same_sign_in() {
    let (service, origin, home) = start(900).await;
    let link = link(&home, &origin);
    assert!(!link.is_linked());
    let first = link.pair(CODE, "Living room").await.expect("first TV");
    assert_eq!(first.connection_id, "tv-Living room");
    assert!(link.is_linked());
    link.pair(CODE, "Kitchen").await.expect("second TV");
    let service = service.lock().expect("lock");
    assert_eq!(service.tvs, ["Living room", "Kitchen"]);
    assert_eq!(service.generation, 1);
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_owner_can_read_the_sign_in() {
    use std::os::unix::fs::PermissionsExt;
    let (_service, origin, home) = start(900).await;
    link(&home, &origin).pair(CODE, "TV").await.expect("pair");
    let saved = std::fs::metadata(home.path().join("nori-tv-link.json")).expect("saved");
    assert_eq!(saved.permissions().mode() & 0o777, 0o600);
}

#[tokio::test]
async fn a_refused_code_saves_nothing_and_says_what_to_do() {
    let (_service, origin, home) = start(900).await;
    let link = link(&home, &origin);
    let error = link.pair("WRONG234", "TV").await.expect_err("refused");
    assert!(matches!(&error, LinkError::Refused(message) if message.contains("on the TV now")));
    assert!(!link.is_linked());
}

#[tokio::test(flavor = "multi_thread")]
async fn nori_processes_renew_once_between_them() {
    let (service, origin, home) = start(0).await;
    let first = link(&home, &origin).pair(CODE, "TV").await.expect("pair");
    let mut sends = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let link = link(&home, &origin);
        let tv = first.clone();
        sends.spawn(async move { link.show_welcome_page(&tv).await });
    }
    while let Some(send) = sends.join_next().await {
        send.expect("task").expect("welcome page");
    }
    let service = service.lock().expect("lock");
    assert_eq!(service.generation, 2);
    assert_eq!(service.calls.len(), 16);
}

#[tokio::test]
async fn renews_when_the_service_refuses_a_token_that_looks_fresh() {
    let (service, origin, home) = start(900).await;
    let link = link(&home, &origin);
    let tv = link.pair(CODE, "TV").await.expect("pair");
    service.lock().expect("lock").refused_by_expiry = true;
    link.show_welcome_page(&tv).await.expect("welcome page");
    let service = service.lock().expect("lock");
    assert_eq!(service.generation, 2);
    let tools: Vec<&Value> = service
        .calls
        .iter()
        .map(|call| &call["params"]["name"])
        .collect();
    assert_eq!(tools, ["provider_send_html", "provider_show_display"]);
    assert_eq!(
        service.calls[0]["params"]["arguments"]["html"],
        include_str!("../src/welcome.html")
    );
}

#[tokio::test]
async fn a_link_the_service_ended_can_be_made_again() {
    let (service, origin, home) = start(0).await;
    let link = link(&home, &origin);
    let tv = link.pair(CODE, "TV").await.expect("pair");
    service.lock().expect("lock").revoked = true;
    let error = link.show_welcome_page(&tv).await.expect_err("ended");
    assert!(matches!(error, LinkError::NotLinked));
    assert!(!link.is_linked());
    service.lock().expect("lock").lifetime_seconds = 900;
    let tv = link.pair(CODE, "TV").await.expect("pair again");
    link.show_welcome_page(&tv).await.expect("welcome page");
}

#[tokio::test]
async fn an_unreachable_service_keeps_the_link() {
    let (_service, origin, home) = start(0).await;
    link(&home, &origin).pair(CODE, "TV").await.expect("pair");
    let offline = link(&home, "http://127.0.0.1:1");
    let error = offline.pair(CODE, "TV").await.expect_err("offline");
    assert!(matches!(error, LinkError::Unavailable(_)));
    assert!(offline.is_linked());
}

#[tokio::test]
async fn the_proxy_adds_the_sign_in_and_hides_it_from_the_agent() {
    let (service, origin, home) = start(900).await;
    let link = Arc::new(link(&home, &origin));
    link.pair(CODE, "TV").await.expect("pair");
    let proxy = serve(proxy::router("/nori-tv", Arc::clone(&link))).await;
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let ask = || {
        reqwest::Client::new()
            .post(format!("{proxy}/nori-tv"))
            .bearer_auth("the agent's local token")
            .json(&call)
            .send()
    };
    let answer = ask().await.expect("answer");
    assert_eq!(answer.status(), 200);
    assert_eq!(answer.headers()["content-type"], "text/event-stream");
    assert_eq!(answer.headers()["mcp-session-id"], "session");
    assert!(!format!("{:?}", answer.headers()).contains("pca_"));
    assert!(!answer.text().await.expect("body").contains("pca_"));
    assert_eq!(service.lock().expect("lock").calls, vec![call.clone()]);

    service.lock().expect("lock").revoked = true;
    let answer = ask().await.expect("answer");
    assert_eq!(answer.status(), 502);
    let message = answer.text().await.expect("body");
    assert!(message.contains("/install-nori-tv"), "{message}");
}
