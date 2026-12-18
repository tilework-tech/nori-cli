//! The adapter options a reopened session gets back after the host settles
//! its adapter's mode, so a mode the user chose wins over the host's move
//! out of the strict mode. The options come from the session's transcript,
//! read before a restart appends to it
//! (`nori_harness::remembered_options`).

use std::path::Path;

use nori_harness::ConversationId;
use nori_harness::permission_mode::PermissionMode;
use nori_harness::remembered_options::needs;
use nori_harness::remembered_options::wanted;
use nori_harness::runtime::HarnessHandle;
use nori_protocol::acp::v1 as acp;

pub(crate) use nori_harness::remembered_options::last_options;

/// The adapter options the stored transcript of `id` last recorded; empty
/// when there is none.
pub(crate) async fn remembered(
    nori_home: &Path,
    id: &ConversationId,
) -> Vec<acp::SessionConfigOption> {
    match crate::host::transcripts::load_stored(nori_home, id).await {
        Ok(Some(transcript)) => last_options(&transcript),
        Ok(None) => Vec::new(),
        Err(error) => {
            tracing::warn!(%error, "could not read the options a session last had");
            Vec::new()
        }
    }
}

/// Set each remembered option the running adapter offers and does not
/// already have. Under `ask` the host owns the adapter's mode.
pub(crate) async fn restore(
    handle: &HarnessHandle,
    mode: PermissionMode,
    remembered: &[acp::SessionConfigOption],
) {
    for (option, value) in wanted(remembered, mode == PermissionMode::Ask) {
        let Some(live) = handle.get_session_config().await else {
            return;
        };
        if needs(&live, &option, &value)
            && let Err(error) = handle
                .set_session_config_option(option.clone(), value)
                .await
        {
            tracing::warn!(%error, option, "could not restore a session option");
        }
    }
}
