//! Switch the checkout behind one conversation without exposing a child.
use super::session_swap::SessionSwapMode;
use super::*;
use crate::auto_worktree;
use anyhow::Context;
use std::path::Path;
use std::process::Command;

impl AcpBackend {
    pub(super) fn cwd(&self) -> &PathBuf {
        self.connection.worktree().unwrap_or(&self.cwd)
    }

    pub(crate) async fn move_to_worktree(&self) -> Result<(PathBuf, String)> {
        anyhow::ensure!(
            matches!(
                self.session_driver.lock().await.public_phase(),
                nori_protocol::SessionPhase::Idle
            ),
            "Cannot move the chat during an active turn"
        );
        anyhow::ensure!(
            self.transcript_recorder.read().await.is_some(),
            "Cannot move a chat without a saved transcript"
        );
        let cwd = self.cwd().clone();
        let (root, destination) = tokio::task::spawn_blocking(move || {
            auto_worktree::can_create_worktree(&cwd)
                .map_err(|reason| anyhow::anyhow!("{reason}"))?;
            let root = auto_worktree::repository_root(&cwd)?;
            let checkout = auto_worktree::create_checkout(&root)?;
            Ok::<_, anyhow::Error>((root, checkout))
        })
        .await??;
        let from = self.session_id().await;
        let swap = self
            .swap_active_session(SessionSwapMode::Worktree {
                from: from.clone(),
                cwd: destination.clone(),
            })
            .await;
        let session = match swap {
            Ok(id) => id,
            Err(error) => {
                let path = destination.clone();
                if tokio::task::spawn_blocking(move || discard_unused_checkout(&root, &path))
                    .await?
                {
                    return Err(
                        error.context("Could not move this chat. The original chat remains active")
                    );
                }
                anyhow::bail!(
                    "Could not move this chat ({error:#}). The original chat remains active. Check the unused worktree at {}.",
                    destination.display()
                )
            }
        };
        if let Err(error) = self.hide_private_session(&from).await {
            warn!("Could not hide previous ACP session from resume after move: {error}");
        }
        let release = self.connection.release_inactive_session(from, &session);
        if !matches!(
            tokio::time::timeout(std::time::Duration::from_secs(5), release).await,
            Ok(Ok(()))
        ) {
            warn!("Could not release previous ACP session after moving the chat");
        }
        if let Err(error) = tokio::task::spawn_blocking(move || {
            codex_git::ensure_gitignore_entry(&root, ".worktrees/")
        })
        .await?
        {
            self.worktree_notice(format!(
                "Moved the chat, but could not add .worktrees/ to .gitignore ({error})."
            ))
            .await;
        }
        Ok((destination, session.to_string()))
    }

    pub(super) async fn activate_worktree(&self, cwd: PathBuf, id: &acp::SessionId) -> Result<()> {
        let mut slot = self.transcript_recorder.write().await;
        let active = slot.as_ref().context("Missing active transcript")?;
        active.durable_flush().await?;
        let transcript =
            crate::transcript::load_transcript_from_path(active.transcript_path()).await?;
        let mut meta = transcript.meta.clone();
        meta.cwd = cwd.clone();
        meta.git = None;
        let fallback = self
            .connection
            .capabilities()
            .session_capabilities
            .fork
            .is_none();
        let summary = fallback.then(|| transcript_to_summary(&transcript));
        let moved =
            TranscriptRecorder::resume(&self.nori_home, &transcript, meta, id.to_string(), None)
                .await?;
        *slot = Some(Arc::new(moved));
        drop(slot);
        self.connection.activate_worktree(cwd);
        self.ghost_snapshots.clear().await;
        if let Some(summary) = summary {
            *self.pending_compact_summary.lock().await = (!summary.is_empty()).then_some(summary);
            self.worktree_notice("Native agent fork unavailable. Moving this chat using transcript history. Some tool context may be missing.".to_owned()).await;
        }
        Ok(())
    }

    async fn worktree_notice(&self, message: String) {
        let notice = nori_protocol::Notice { message };
        let _ = self
            .backend_event_tx
            .send(BackendEvent::Public(SessionEvent::Nori(
                nori_protocol::NoriEvent::Notice(notice),
            )))
            .await;
    }
}

/// Never force-remove a checkout. A hook or an agent could have created files,
/// including ignored files, while the replacement session was starting.
fn discard_unused_checkout(root: &Path, path: &Path) -> bool {
    let pristine = Command::new("git")
        .current_dir(path)
        .args(["status", "--porcelain", "--ignored"])
        .output()
        .is_ok_and(|o| o.status.success() && o.stdout.is_empty());
    if !pristine {
        return false;
    }
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    Command::new("git")
        .current_dir(root)
        .args(["worktree", "remove"])
        .arg(path)
        .output()
        .is_ok_and(|o| o.status.success())
        && Command::new("git")
            .current_dir(root)
            .args(["branch", "-d", &format!("auto/{name}")])
            .output()
            .is_ok_and(|o| o.status.success())
}
