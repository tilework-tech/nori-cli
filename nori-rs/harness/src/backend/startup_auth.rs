//! Warns at session start when the agent reports it is not signed in, so the
//! user learns why before the first prompt fails.

use super::*;
use crate::connection::AgentAuthStatus;

impl AcpBackend {
    /// Publish a sign-in notice when the agent answers ACP `auth/status`
    /// with "unauthenticated". Silent when the agent is signed in, does not
    /// support the method, or does not answer in time.
    pub(super) async fn publish_startup_auth_notice(&self) {
        let Some(AgentAuthStatus::Unauthenticated { message }) =
            self.connection.auth_status().await
        else {
            return;
        };
        let display_name = &self.agent_config.display_name;
        let auth_hint = &self.agent_config.auth_hint;
        let reason = message
            .map(|message| format!(" ({message})"))
            .unwrap_or_default();
        self.backend_event_tx
            .send(BackendEvent::Public(SessionEvent::Nori(
                nori_protocol::NoriEvent::Notice(nori_protocol::Notice {
                    message: format!(
                        "{display_name} is not signed in{reason}, so prompts will fail. {auth_hint}"
                    ),
                }),
            )))
            .await
            .ok();
    }
}
