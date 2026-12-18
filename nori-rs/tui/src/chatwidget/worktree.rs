use super::*;

impl ChatWidget {
    pub(super) fn move_to_worktree(&mut self) {
        let Some(handle) = self.harness_handle.clone() else {
            self.add_error_message("Start a local chat before using /worktree.".to_string());
            return;
        };
        let managed = self
            .session_manager
            .clone()
            .zip(self.managed_conversation_id);
        let tx = self.app_event_tx.clone();
        let generation = self.session_generation;
        tokio::spawn(async move {
            let result = if let Some((manager, id)) = managed {
                manager.move_to_worktree(&id).await
            } else {
                handle.move_to_worktree().await.map(|(cwd, _)| cwd)
            };
            match result {
                Ok(cwd) => tx.send(AppEvent::WorktreeMoved { generation, cwd }),
                Err(error) => tx.send(AppEvent::HarnessActionFailed(format!("{error:#}"))),
            }
        });
    }

    pub(crate) fn on_worktree_moved(&mut self, cwd: PathBuf) {
        self.config.cwd = cwd.clone();
        self.effective_cwd_tracker = EffectiveCwdTracker::with_initial_cwd(cwd.clone());
        self.seed_system_info();
        self.refresh_terminal_title();
        self.add_info_message(
            format!("Moved this chat to {}", cwd.display()),
            Some(
                "The worktree starts at HEAD. Uncommitted edits stay in the original checkout."
                    .to_string(),
            ),
        );
    }
}
