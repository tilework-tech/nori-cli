//! Native fork of a saved session on the agent that issued its ACP ID.

use anyhow::Result;
use tokio::sync::mpsc;

use super::AcpBackend;
use super::BackendEvent;
use super::CancelAdmission;
use super::prepared::PreparedAgent;
use crate::runtime::SessionFork;

impl AcpBackend {
    /// Ask the agent to fork `fork.acp_session_id` with ACP `session/fork`,
    /// then open the child with `session/load` under a new transcript that
    /// starts with the parent's finished history and records the parent as
    /// its lineage. The agent's load replay is not recorded again. The parent
    /// session and transcript are not touched.
    pub(crate) async fn fork_saved_with_cancel(
        mut prepared: PreparedAgent,
        fork: SessionFork,
        backend_event_tx: mpsc::Sender<BackendEvent>,
        cancel_admission: CancelAdmission,
    ) -> Result<Self> {
        let SessionFork {
            acp_session_id,
            parent_conversation_id,
        } = fork;
        let (agent, cwd, nori_home) = prepared
            .activation_config_mut()
            .map(|config| {
                (
                    config.agent.clone(),
                    config.cwd.clone(),
                    config.nori_home.clone(),
                )
            })
            .ok_or_else(|| anyhow::anyhow!("the prepared agent was already activated"))?;
        let parent_path = crate::transcript::TranscriptLoader::new(nori_home)
            .find_stored_session(&parent_conversation_id)
            .await?
            .map(|stored| stored.path)
            .ok_or_else(|| {
                anyhow::anyhow!("the transcript of session {parent_conversation_id} was not found")
            })?;
        let parent = crate::transcript::load_transcript_from_path(&parent_path).await?;
        let capabilities = prepared.capabilities();
        anyhow::ensure!(
            capabilities.session_capabilities.fork.is_some(),
            "{agent} does not support session/fork"
        );
        anyhow::ensure!(
            capabilities.load_session,
            "{agent} does not support session/load, so a forked session cannot be opened"
        );
        let child = prepared
            .connection()
            .fork_session(&acp_session_id, &cwd, Vec::new())
            .await
            .map_err(|error| {
                anyhow::anyhow!(
                    "{agent} refused to fork session {acp_session_id}: {}",
                    error.root_cause()
                )
            })?
            .to_string();
        anyhow::ensure!(
            child != acp_session_id,
            "{agent} answered the fork with the same session ID as its source ({child}); the parent was left as it was"
        );
        if let Some(config) = prepared.activation_config_mut() {
            config.fork_lineage = Some(crate::transcript::ForkLineage {
                forked_from: parent_conversation_id,
                fork: parent.meta.fork.clone(),
                seed_from: Some(parent_path),
                send_record: super::unsent_record(&parent),
            });
        }
        Self::resume_with_cancel(
            prepared,
            Some(&child),
            None,
            backend_event_tx,
            cancel_admission,
        )
        .await
    }
}
