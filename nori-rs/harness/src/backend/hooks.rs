use super::*;

/// Spawn a separate ACP connection, send a summarization prompt, and emit a
/// `PromptSummary` event with the result. Designed to be called as a
/// fire-and-forget task from `handle_user_input`.
pub(super) async fn run_prompt_summary(
    event_tx: &mpsc::Sender<BackendEvent>,
    agent: &crate::registry::AcpAgentConfig,
    cwd: &std::path::Path,
    user_prompt: &str,
    auto_worktree: crate::config::AutoWorktree,
    auto_worktree_repo_root: Option<&std::path::Path>,
    acp_proxy: crate::config::AcpProxyConfig,
) -> Result<()> {
    use tokio::time::Duration;
    use tokio::time::timeout;

    let mut connection =
        AcpConnection::spawn_without_client_services(agent, cwd, acp_proxy).await?;
    let session_id = connection.create_session(cwd, vec![]).await?;

    let summarization_prompt = format!(
        "Summarize the following user request in 5 words or fewer. \
         Reply with ONLY the summary, no extra text.\n\n{user_prompt}"
    );
    let prompt = vec![acp::ContentBlock::Text(acp::TextContent::new(
        summarization_prompt,
    ))];

    // Take the ordered event receiver so we can collect updates from this
    // throwaway connection. The main session uses the reducer loop instead.
    let mut event_rx = connection.take_event_receiver();

    // Consume updates in a task to accumulate the agent's text response
    let collector = tokio::spawn(async move {
        let mut text = String::new();
        while let Some(event) = event_rx.recv().await {
            if let crate::connection::ConnectionEvent::SessionUpdate(
                acp::SessionUpdate::AgentMessageChunk(chunk),
            ) = &event
                && let acp::ContentBlock::Text(t) = &chunk.content
            {
                text.push_str(&t.text);
            }
        }
        text
    });

    // Send the prompt with a timeout to prevent indefinite hangs
    let prompt_result = timeout(
        Duration::from_secs(30),
        connection.prompt(session_id, prompt),
    )
    .await;

    // Drop the connection to clean up the subprocess.
    drop(connection);

    match prompt_result {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => {
            debug!("Prompt summary timed out");
            return Ok(());
        }
    }

    let mut summary = collector.await.unwrap_or_default().trim().to_string();
    // Truncate to prevent a runaway response from dominating the footer
    if summary.chars().count() > 40 {
        summary = summary.chars().take(37).collect::<String>();
        summary.push_str("...");
    }
    if !summary.is_empty() {
        // If auto_worktree is enabled, rename the branch based on the summary.
        // Only the branch is renamed; the directory stays unchanged so that
        // processes running inside the worktree are not disrupted.
        if auto_worktree.is_enabled()
            && let Some(repo_root) = auto_worktree_repo_root
        {
            let cwd_owned = cwd.to_path_buf();
            let repo_root = repo_root.to_path_buf();
            let summary_for_rename = summary.clone();
            let rename_result = tokio::task::spawn_blocking(move || {
                let dir_name = cwd_owned.file_name().and_then(|n| n.to_str()).unwrap_or("");
                let old_branch = format!("auto/{dir_name}");
                crate::auto_worktree::rename_auto_worktree_branch(
                    &repo_root,
                    &old_branch,
                    &summary_for_rename,
                )
            })
            .await;

            match rename_result {
                Ok(Ok(())) => {
                    debug!("Auto-worktree branch renamed based on summary");
                }
                Ok(Err(e)) => {
                    warn!("Failed to rename auto-worktree branch (non-fatal): {e}");
                }
                Err(e) => {
                    warn!("Auto-worktree branch rename task panicked (non-fatal): {e}");
                }
            }
        }

        let _ = event_tx
            .send(BackendEvent::Public(SessionEvent::Nori(
                nori_protocol::NoriEvent::PromptSummaryUpdated(nori_protocol::PromptSummary {
                    summary,
                }),
            )))
            .await;
    }

    Ok(())
}

/// Generate a unique ID for operations
pub(super) fn generate_id() -> String {
    use std::sync::atomic::AtomicU64;
    use std::sync::atomic::Ordering;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!("acp-{}", COUNTER.fetch_add(1, Ordering::Relaxed))
}
