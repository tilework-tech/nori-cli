//! `MOCK_AGENT_AUTH_STATUS` (`authenticated` | `unauthenticated`): advertise
//! ACP `auth/status` and answer it with that state, the way Claude Agent does.
//!
//! The pinned ACP schema has no `agentCapabilities.auth.status` field, so the
//! advertisement is spliced into the serialized initialize response on its
//! way to stdout.

use agent_client_protocol::Lines;
use futures::AsyncBufReadExt;
use futures::AsyncWriteExt;
use futures::io::BufReader;
use serde_json::Value;
use serde_json::json;
use tokio_util::compat::TokioAsyncReadCompatExt;
use tokio_util::compat::TokioAsyncWriteCompatExt;

use crate::ExitOnEof;

pub(crate) fn state() -> Option<String> {
    std::env::var("MOCK_AGENT_AUTH_STATUS").ok()
}

/// A line transport over stdio that advertises `auth.status` in the
/// initialize response.
pub(crate) fn transport() -> Lines<
    impl futures::Sink<String, Error = std::io::Error> + Send + 'static,
    impl futures::Stream<Item = std::io::Result<String>> + Send + 'static,
> {
    let outgoing = futures::sink::unfold(
        Box::pin(tokio::io::stdout().compat_write()),
        async |mut writer, line: String| {
            let mut bytes = advertise(line).into_bytes();
            bytes.push(b'\n');
            writer.write_all(&bytes).await?;
            writer.flush().await?;
            Ok::<_, std::io::Error>(writer)
        },
    );
    let incoming = Box::pin(BufReader::new(ExitOnEof::new(tokio::io::stdin().compat())).lines());
    Lines::new(outgoing, incoming)
}

fn advertise(line: String) -> String {
    let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
        return line;
    };
    if message["result"]["protocolVersion"].is_null() {
        return line;
    }
    message["result"]["agentCapabilities"]["auth"]["status"] = json!({});
    message.to_string()
}
