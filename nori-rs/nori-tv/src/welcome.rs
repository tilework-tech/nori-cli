//! The page a TV shows when its link works.

use reqwest::header::ACCEPT;
use serde_json::Value;
use serde_json::json;

use crate::LinkError;
use crate::LinkedTv;
use crate::TvLink;

/// The same page as `agents/welcome.html` in the `nori-tv-releases` repository.
const WELCOME_PAGE: &str = include_str!("welcome.html");

impl TvLink {
    /// Put the welcome page on `tv`.
    pub async fn show_welcome_page(&self, tv: &LinkedTv) -> Result<(), LinkError> {
        self.call_tool(
            "provider_send_html",
            json!({
                "connection_id": tv.connection_id,
                "request_id": uuid::Uuid::new_v4(),
                "html": WELCOME_PAGE,
            }),
        )
        .await?;
        self.call_tool(
            "provider_show_display",
            json!({
                "connection_id": tv.connection_id,
                "request_id": uuid::Uuid::new_v4(),
            }),
        )
        .await
    }

    async fn call_tool(&self, name: &str, arguments: Value) -> Result<(), LinkError> {
        let call = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        });
        let response = self
            .send(|client, endpoint| {
                client
                    .post(endpoint)
                    .header(ACCEPT, "application/json, text/event-stream")
                    .json(&call)
            })
            .await?;
        let status = response.status();
        let body = response.text().await?;
        // The answer is JSON, or the same JSON in an event stream.
        let answer = std::iter::once(body.as_str())
            .chain(body.lines().filter_map(|line| line.strip_prefix("data:")))
            .filter_map(|text| serde_json::from_str::<Value>(text).ok())
            .find(|message| message["id"] == 1);
        match answer {
            Some(answer)
                if status.is_success()
                    && answer["result"].is_object()
                    && answer["result"]["isError"] != true =>
            {
                Ok(())
            }
            _ => Err(LinkError::Unavailable(format!(
                "{name} failed (HTTP {})",
                status.as_u16()
            ))),
        }
    }
}
