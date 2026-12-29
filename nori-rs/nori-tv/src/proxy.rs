//! The loopback route agents use to reach the TV service.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::body::to_bytes;
use axum::extract::Request;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::HeaderName;
use axum::http::StatusCode;
use axum::http::header;
use axum::response::IntoResponse;
use axum::response::Response;

use crate::TvLink;

/// The service takes pictures of up to 10 MiB, which grow when encoded.
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const SESSION_ID: HeaderName = HeaderName::from_static("mcp-session-id");
const REQUEST_HEADERS: [HeaderName; 5] = [
    header::ACCEPT,
    header::CONTENT_TYPE,
    SESSION_ID,
    HeaderName::from_static("mcp-protocol-version"),
    HeaderName::from_static("last-event-id"),
];
const RESPONSE_HEADERS: [HeaderName; 4] = [
    header::ALLOW,
    header::CONTENT_TYPE,
    header::RETRY_AFTER,
    SESSION_ID,
];

/// Forward requests on `path` to the TV service, with Nori's sign-in. The
/// caller must keep everyone but the session's own agent out.
pub fn router(path: &str, link: Arc<TvLink>) -> Router {
    Router::new()
        .route(path, axum::routing::any(forward))
        .with_state(link)
}

async fn forward(State(link): State<Arc<TvLink>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let Ok(body) = to_bytes(body, MAX_BODY_BYTES).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let headers = pick(&parts.headers, &REQUEST_HEADERS);
    let answer = link
        .send(|client, endpoint| {
            client
                .request(parts.method.clone(), endpoint)
                .headers(headers.clone())
                .body(body.clone())
        })
        .await;
    match answer {
        // The agent's own access is fine, so do not send it to sign in.
        Ok(answer) if answer.status() == StatusCode::UNAUTHORIZED => (
            StatusCode::BAD_GATEWAY,
            "The Nori TV service refused Nori's sign-in.",
        )
            .into_response(),
        Ok(answer) => {
            let status = answer.status();
            let headers = pick(answer.headers(), &RESPONSE_HEADERS);
            (status, headers, Body::from_stream(answer.bytes_stream())).into_response()
        }
        Err(error) => (StatusCode::BAD_GATEWAY, error.to_string()).into_response(),
    }
}

fn pick(headers: &HeaderMap, names: &[HeaderName]) -> HeaderMap {
    names
        .iter()
        .filter_map(|name| Some((name.clone(), headers.get(name)?.clone())))
        .collect()
}
