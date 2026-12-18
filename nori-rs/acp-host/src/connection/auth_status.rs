//! Asks the agent whether it is signed in, over ACP `auth/status`.
//!
//! `auth/status` is a draft ACP method (RFD "auth/status"). Agents that
//! support it advertise `agentCapabilities.auth.status` at initialize. The
//! RFD's response carries `authenticated: bool`; Claude Agent answers with
//! `state: "authenticated" | "unauthenticated"`. Both shapes are accepted.
//!
//! The check is advisory. It must never delay or fail session startup, so it
//! is bounded by a short timeout and every failure means "unknown".

use std::time::Duration;

use serde_json::Value;
use tracing::debug;

use super::acp_connection::AcpConnection;

/// Longest a startup waits for `auth/status`.
const AUTH_STATUS_TIMEOUT: Duration = Duration::from_secs(3);

/// What an agent reports about its own sign-in state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentAuthStatus {
    Authenticated,
    /// `message` is the agent's own description, when it gives one.
    Unauthenticated {
        message: Option<String>,
    },
}

impl AcpConnection {
    /// Ask the agent whether it is signed in. `None` when the agent does not
    /// advertise `auth/status`, the request fails or times out, or the
    /// answer is not understood.
    pub async fn auth_status(&self) -> Option<AgentAuthStatus> {
        let advertised = &self.initialize_result()["agentCapabilities"]["auth"]["status"];
        if !(advertised.is_object() || advertised == &Value::Bool(true)) {
            return None;
        }
        let request = self.send_ext_request("auth/status", serde_json::json!({}));
        match tokio::time::timeout(AUTH_STATUS_TIMEOUT, request).await {
            Ok(Ok(response)) => parse_auth_status(&response),
            Ok(Err(error)) => {
                debug!("auth/status failed: {error:#}");
                None
            }
            Err(_) => {
                debug!("auth/status timed out after {AUTH_STATUS_TIMEOUT:?}");
                None
            }
        }
    }
}

fn parse_auth_status(response: &Value) -> Option<AgentAuthStatus> {
    let authenticated = match (
        response["authenticated"].as_bool(),
        response["state"].as_str(),
    ) {
        (Some(authenticated), _) => authenticated,
        (None, Some("authenticated")) => true,
        (None, Some("unauthenticated")) => false,
        (None, _) => return None,
    };
    Some(if authenticated {
        AgentAuthStatus::Authenticated
    } else {
        AgentAuthStatus::Unauthenticated {
            message: response["message"].as_str().map(str::to_string),
        }
    })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn accepts_the_rfd_and_claude_agent_response_shapes() {
        let responses = [
            json!({"authenticated": false, "message": "No credentials configured"}),
            json!({"authenticated": true}),
            json!({"state": "unauthenticated"}),
            json!({"state": "authenticated", "accounts": []}),
            json!({"state": "refreshing"}),
        ];
        assert_eq!(
            responses.iter().map(parse_auth_status).collect::<Vec<_>>(),
            vec![
                Some(AgentAuthStatus::Unauthenticated {
                    message: Some("No credentials configured".to_string()),
                }),
                Some(AgentAuthStatus::Authenticated),
                Some(AgentAuthStatus::Unauthenticated { message: None }),
                Some(AgentAuthStatus::Authenticated),
                None,
            ]
        );
    }
}
