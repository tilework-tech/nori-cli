//! Nori CLI's own link to Nori TV.
//!
//! A person links a TV once, with the code on its screen. The TV service then
//! issues a sign-in that Nori keeps in `$NORI_HOME`. Agents never get that
//! sign-in: they reach the service through [`proxy::router`], a loopback route
//! that adds it to each request and renews it when it runs out.

mod offer;
pub mod proxy;
mod store;
mod welcome;

use std::path::Path;
use std::time::Duration;

use chrono::Utc;
use reqwest::StatusCode;
use reqwest::header::RETRY_AFTER;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tracing::warn;

pub use offer::read_offer;
pub use offer::write_offer;
use store::SignIn;
use store::Store;

const SERVICE_ORIGIN: &str = "https://tv-mcp.noriagentic.com";
const CONNECTOR_PATH: &str = "/mcp/connector";
/// One pairing or renewal request.
const SETUP_DEADLINE: Duration = Duration::from_secs(30);
/// Renew this long before the sign-in runs out.
const RENEW_BEFORE: chrono::Duration = chrono::Duration::seconds(30);

/// None of these ever carry the sign-in.
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error("Nori CLI is not linked to a TV. Run /install-nori-tv to link one.")]
    NotLinked,
    #[error("{0}")]
    Refused(String),
    #[error("Could not reach the Nori TV service: {0}")]
    Unavailable(String),
    #[error("Could not use the saved TV link: {0}")]
    Storage(#[from] std::io::Error),
}

impl From<reqwest::Error> for LinkError {
    fn from(error: reqwest::Error) -> Self {
        Self::Unavailable(error.without_url().to_string())
    }
}

/// A TV that was just linked.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LinkedTv {
    pub connection_id: String,
}

#[derive(Deserialize)]
struct PairAnswer {
    connection: LinkedTv,
}

#[derive(Deserialize)]
struct FirstPairAnswer {
    connection: LinkedTv,
    #[serde(flatten)]
    sign_in: SignIn,
}

#[derive(Debug)]
pub struct TvLink {
    endpoint: String,
    client: reqwest::Client,
    store: Store,
}

impl TvLink {
    pub fn new(nori_home: &Path) -> Result<Self, LinkError> {
        Self::with_origin(nori_home, SERVICE_ORIGIN)
    }

    /// Use another TV service, for tests.
    pub fn with_origin(nori_home: &Path, origin: &str) -> Result<Self, LinkError> {
        Ok(Self {
            endpoint: format!("{origin}{CONNECTOR_PATH}"),
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .read_timeout(Duration::from_secs(120))
                .build()?,
            store: Store::new(nori_home),
        })
    }

    pub fn is_linked(&self) -> bool {
        matches!(self.store.read(), Ok(Some(_)))
    }

    /// Link the TV that shows `pairing_code`. The first TV creates the
    /// sign-in; later ones join it.
    pub async fn pair(&self, pairing_code: &str, nickname: &str) -> Result<LinkedTv, LinkError> {
        let body = serde_json::json!({
            "pairing_code": pairing_code.trim(),
            "nickname": nickname.trim(),
        });
        match self.access(None).await {
            Ok(token) => return self.add_tv(&token, &body).await,
            Err(LinkError::NotLinked) => {}
            Err(error) => return Err(error),
        }
        let lock = self.store.lock().await?;
        if self.store.read()?.is_some() {
            // Another Nori process linked its first TV in the meantime.
            drop(lock);
            let token = self.access(None).await?;
            return self.add_tv(&token, &body).await;
        }
        let answer: FirstPairAnswer = self.setup_request("/pair", None, &body).await?;
        self.store.write(&answer.sign_in)?;
        Ok(answer.connection)
    }

    async fn add_tv(&self, token: &str, body: &serde_json::Value) -> Result<LinkedTv, LinkError> {
        let answer: PairAnswer = self.setup_request("/pair", Some(token), body).await?;
        Ok(answer.connection)
    }

    /// A usable access token, renewed if needed. `rejected` is a token that
    /// the service just refused.
    ///
    /// Each renewal token works once, and using one again ends the link. So
    /// only one Nori process renews at a time, and it looks at the saved
    /// sign-in again once it is its turn.
    async fn access(&self, rejected: Option<&str>) -> Result<String, LinkError> {
        let usable = |sign_in: &SignIn| {
            Some(sign_in.access_token.as_str()) != rejected
                && sign_in.access_expires_at > Utc::now() + RENEW_BEFORE
        };
        let saved = self.store.read()?.ok_or(LinkError::NotLinked)?;
        if usable(&saved) {
            return Ok(saved.access_token);
        }
        let _lock = self.store.lock().await?;
        let saved = self.store.read()?.ok_or(LinkError::NotLinked)?;
        if usable(&saved) {
            return Ok(saved.access_token);
        }
        let response = self
            .setup_send(
                "/refresh",
                Some(&saved.refresh_token),
                &serde_json::json!({}),
            )
            .await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            warn!("the Nori TV service ended this link");
            self.store.remove()?;
            return Err(LinkError::NotLinked);
        }
        let renewed: SignIn = parse_setup_answer(response).await?;
        self.store.write(&renewed)?;
        Ok(renewed.access_token)
    }

    async fn setup_request<T: DeserializeOwned>(
        &self,
        action: &str,
        token: Option<&str>,
        body: &serde_json::Value,
    ) -> Result<T, LinkError> {
        parse_setup_answer(self.setup_send(action, token, body).await?).await
    }

    async fn setup_send(
        &self,
        action: &str,
        token: Option<&str>,
        body: &serde_json::Value,
    ) -> Result<reqwest::Response, LinkError> {
        let mut request = self
            .client
            .post(format!("{}{action}", self.endpoint))
            .timeout(SETUP_DEADLINE)
            .json(body);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        Ok(request.send().await?)
    }

    /// Send an MCP request with the sign-in added. The service refuses an
    /// expired sign-in before it acts, so one more try is safe.
    async fn send(
        &self,
        build: impl Fn(&reqwest::Client, &str) -> reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, LinkError> {
        let token = self.access(None).await?;
        let response = build(&self.client, &self.endpoint)
            .bearer_auth(&token)
            .send()
            .await?;
        if response.status() != StatusCode::UNAUTHORIZED {
            return Ok(response);
        }
        let token = self.access(Some(&token)).await?;
        Ok(build(&self.client, &self.endpoint)
            .bearer_auth(&token)
            .send()
            .await?)
    }
}

async fn parse_setup_answer<T: DeserializeOwned>(
    response: reqwest::Response,
) -> Result<T, LinkError> {
    let status = response.status();
    if status.is_success() {
        // The parser's own message could quote the sign-in.
        return response.json().await.map_err(|_| {
            LinkError::Unavailable("it sent an answer Nori does not understand".to_string())
        });
    }
    let wait = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok());
    Err(match status {
        StatusCode::BAD_REQUEST | StatusCode::CONFLICT => LinkError::Refused(
            "The TV service did not accept this code or name. A code works once and for five \
             minutes. Read the code that is on the TV now and try again."
                .to_string(),
        ),
        StatusCode::TOO_MANY_REQUESTS => LinkError::Refused(match wait {
            Some(seconds) => format!("Too many tries. Wait {seconds} seconds, then try again."),
            None => "Too many tries. Wait a minute, then try again.".to_string(),
        }),
        _ => LinkError::Unavailable(format!("it answered with HTTP {}", status.as_u16())),
    })
}
