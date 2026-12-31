use super::*;

/// Cloud detach gets a short opportunity to finish its stdin-EOF path. Local
/// agents are torn down immediately; they have no remote detach work to flush.
const CLOUD_EXIT_CHILD_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

impl ChatWidget {
    /// Set the vertical footer layout flag for the TUI.
    pub(crate) fn set_vertical_footer(&mut self, enabled: bool) {
        self.bottom_pane.set_vertical_footer(enabled);
    }

    pub(crate) fn set_custom_working_messages(&mut self, enabled: bool) {
        self.config.custom_working_messages = enabled;
        self.bottom_pane.set_custom_working_messages(enabled);
    }

    /// Set the plan drawer mode. The latest plan state is always retained so
    /// that switching to a visible mode shows the most recent plan immediately.
    pub(crate) fn set_plan_drawer_mode(&mut self, mode: PlanDrawerMode) {
        self.plan_drawer_mode = mode;
    }

    /// Cycle the plan drawer: Off -> Collapsed -> Expanded -> Collapsed -> ...
    pub(crate) fn toggle_plan_drawer(&mut self) {
        self.plan_drawer_mode = match self.plan_drawer_mode {
            PlanDrawerMode::Off => PlanDrawerMode::Collapsed,
            PlanDrawerMode::Collapsed => PlanDrawerMode::Expanded,
            PlanDrawerMode::Expanded => PlanDrawerMode::Collapsed,
        };
    }

    /// Return the current plan drawer mode.
    pub(crate) fn plan_drawer_mode(&self) -> PlanDrawerMode {
        self.plan_drawer_mode
    }

    pub(crate) fn add_info_message(&mut self, message: String, hint: Option<String>) {
        self.add_to_history(history_cell::new_info_event(message, hint));
        self.request_redraw();
    }

    /// The agent capability view from the latest SessionCapabilitiesChanged.
    pub(crate) fn agent_capabilities(&self) -> crate::presentation::AgentCapabilitiesView {
        self.session_agent_capabilities.clone()
    }

    /// The cloud session identity. Id presence IS the cloud signal inside the
    /// widget: `on_session_started` retains it only when the top-level CLI
    /// launched handroll in cloud mode.
    pub(crate) fn cloud_session_identity(&self) -> Option<CloudSessionInfo> {
        self.acp_session_id.as_ref().map(|id| CloudSessionInfo {
            id: id.clone(),
            title: self.cloud_session_title.clone(),
        })
    }

    /// Push the current cloud identity (or its absence) into the footer.
    /// Called from SessionConfigured — the only event that changes the id.
    pub(super) fn refresh_cloud_session_indicator(&mut self) {
        let cloud_session = self.cloud_session_identity().map(|info| info.id);
        self.bottom_pane.set_cloud_session(cloud_session);
    }

    /// Begin exiting: immediate feedback, input refused, and bounded backend
    /// cleanup. Idempotent.
    ///
    /// In cloud mode, exit is a *detach*: the connection drop is non-terminal
    /// and the session keeps running server-side, so the feedback says exactly
    /// that.
    pub(crate) fn begin_exit(&mut self) {
        if self.exiting {
            return;
        }
        self.exiting = true;
        self.bottom_pane.show_exit_in_progress();

        if self.cloud_mode && self.acp_session_id.is_some() {
            self.add_to_history(history_cell::new_info_event(
                "This session keeps running in the cloud.".to_string(),
                Some("reattach later from the `nori cloud` picker".to_string()),
            ));
        }
        if self.host_connection.is_some() {
            self.add_to_history(history_cell::new_info_event(
                "Left the host; its sessions keep running.".to_string(),
                Some("join again with `nori attach`".to_string()),
            ));
        }
        self.request_redraw();

        let child_grace = if self.cloud_mode {
            CLOUD_EXIT_CHILD_GRACE
        } else {
            std::time::Duration::ZERO
        };
        self.submit_harness_action(crate::app_event::HarnessAction::Shutdown { child_grace });
    }

    pub(crate) fn add_acp_session_config_set_message(
        &mut self,
        option_name: &str,
        value_name: &str,
        saved_as_default: bool,
    ) {
        self.add_to_history(
            crate::nori::session_config_history::new_agent_option_set_history_cell(
                self.bottom_pane.agent_display_name(),
                option_name,
                value_name,
                saved_as_default,
            ),
        );
        self.request_redraw();
    }

    pub(crate) fn add_plain_history_lines(&mut self, lines: Vec<Line<'static>>) {
        self.add_boxed_history(Box::new(PlainHistoryCell::new(lines)));
        self.request_redraw();
    }

    pub(crate) fn add_error_message(&mut self, message: String) {
        self.add_to_history(history_cell::new_error_event(message));
        self.print_error_payload();
        self.request_redraw();
    }

    pub(crate) fn add_warning_message(&mut self, message: String) {
        self.add_to_history(history_cell::new_warning_event(message));
        self.request_redraw();
    }

    /// Queue a plain text message to be submitted as a user turn. If no task
    /// is currently running the message is submitted immediately; otherwise
    /// it is appended to the pending queue.
    pub(crate) fn queue_text_as_user_message(&mut self, text: String) {
        self.submit_user_message(UserMessage::from(text));
    }

    /// Show "Connecting to [Agent]" status indicator during agent startup.
    ///
    /// Called when an ACP agent is being spawned and may take time
    /// (e.g., npx/bunx resolving dependencies).
    pub(crate) fn show_connecting_status(&mut self, display_name: &str) {
        if self.cloud_mode {
            self.add_info_message(format!("Connecting to {display_name}…"), None);
        }
        let header = format!("Connecting to {display_name}");
        self.bottom_pane.ensure_status_indicator();
        self.bottom_pane.set_interrupt_hint_visible(false); // Can't interrupt during connect
        self.set_status_header(header);
        self.request_redraw();
    }

    pub(crate) fn on_agent_spawn_failed(&mut self, agent_name: &str, error: &str) {
        self.bottom_pane.hide_status_indicator();
        self.add_error_message(format!("Failed to start agent '{agent_name}': {error}"));
        self.open_agent_recovery_popup(error);
    }

    pub(crate) fn add_memory_output(&mut self) {
        let files = crate::nori::session_header::active_instruction_file_contents(
            &self.config.active_agent,
            &self.config.cwd,
        );

        if files.is_empty() {
            self.add_info_message("No active instruction files found.".to_string(), None);
            return;
        }

        let mut lines: Vec<Line<'static>> = vec!["/memory".magenta().into()];

        for (path, contents) in files {
            let display_path = crate::nori::session_header::format_instruction_path(&path);
            lines.push(Line::from(""));
            lines.push(Line::from(display_path.bold()));
            for line in contents.lines() {
                lines.push(Line::from(line.to_string().dim()));
            }
        }

        self.add_plain_history_lines(lines);
    }

    /// Forward file-search results to the bottom pane.
    pub(crate) fn apply_file_search_result(&mut self, query: String, matches: Vec<FileMatch>) {
        self.bottom_pane.on_file_search_result(query, matches);
    }

    /// Fill the footer with the system facts that are cheap to read, so the
    /// first frame already shows them instead of leaving every segment blank
    /// until the background refresh lands.
    pub(crate) fn seed_system_info(&mut self) {
        self.bottom_pane
            .seed_system_info(&self.config.cwd, self.config.skillsets_v2);
    }

    /// Update system info in the footer (for background refresh).
    pub(crate) fn apply_system_info_refresh(&mut self, info: crate::system_info::SystemInfo) {
        if let Some(transcript_location) = &info.transcript_location {
            for subagent in &transcript_location.subagents_used {
                self.session_stats.record_subagent(subagent);
            }
        }
        self.bottom_pane.set_system_info(info);
    }

    pub(crate) fn composer_text(&self) -> String {
        self.bottom_pane.composer_text()
    }

    /// Move the full edit, including buffered input, before replacing this widget.
    pub(crate) fn take_bottom_pane_views(
        &mut self,
    ) -> Vec<Box<dyn crate::bottom_pane::BottomPaneView>> {
        self.bottom_pane.take_views()
    }

    pub(crate) fn restore_bottom_pane_views(
        &mut self,
        views: Vec<Box<dyn crate::bottom_pane::BottomPaneView>>,
    ) {
        self.bottom_pane.restore_views(views);
    }

    pub(crate) fn take_composer_draft(&mut self) -> crate::bottom_pane::ComposerDraft {
        self.bottom_pane.take_composer_draft()
    }

    pub(crate) fn restore_composer_draft(&mut self, draft: crate::bottom_pane::ComposerDraft) {
        self.bottom_pane.restore_composer_draft(draft);
    }

    /// The model the agent runs, as the status bar names it.
    pub(crate) fn model_name(&self) -> Option<String> {
        self.agent_config
            .option_for_category(&nori_protocol::acp::v1::SessionConfigOptionCategory::Model)
            .map(crate::nori::agent_config_state::AgentConfigOption::display_value)
    }

    /// Context use as the status bar shows it.
    pub(crate) fn context_summary(&self) -> Option<String> {
        self.bottom_pane.context_summary()
    }

    /// Returns the first prompt text for this session, used for transcript matching.
    pub(crate) fn first_prompt_text(&self) -> Option<String> {
        self.first_prompt_text.clone()
    }

    pub(crate) fn take_initial_input(&mut self) -> (Option<String>, Vec<PathBuf>) {
        let Some(UserMessage { text, image_paths }) = self.initial_user_message.take() else {
            return (None, Vec::new());
        };
        (Some(text).filter(|text| !text.is_empty()), image_paths)
    }

    /// A failed launch must leave both the original prompt and any newer edit available.
    pub(crate) fn reclaim_initial_input(&mut self) {
        let (text, images) = self.take_initial_input();
        if let Some(text) = text
            && !self.bottom_pane.prepend_reclaimed_text(&text)
        {
            self.add_info_message(format!("Unsent prompt:\n{text}"), None);
        }
        for path in images {
            match image::image_dimensions(&path) {
                Ok((width, height)) => self.attach_image(path, width, height, "image"),
                Err(err) => {
                    self.add_error_message(format!("Could not restore {}: {err}", path.display()))
                }
            }
        }
    }

    /// A prompt submitted before any session existed waits for one.
    pub(crate) fn holds_initial_input(&self) -> bool {
        self.initial_user_message.is_some()
    }

    pub(crate) fn has_harness_session(&self) -> bool {
        self.harness_handle.is_some() || self.follows_host_session()
    }

    pub(crate) fn loop_state(&self) -> Option<(i32, i32)> {
        self.loop_remaining.zip(self.loop_total)
    }

    pub(crate) fn submit_launch_input(
        &mut self,
        prompt: Option<String>,
        image_paths: Vec<PathBuf>,
    ) {
        let Some(message) =
            super::create_initial_user_message(prompt.clone().unwrap_or_default(), image_paths)
        else {
            return;
        };
        if self.first_prompt_text.is_none() {
            self.first_prompt_text = prompt;
        }
        self.submit_user_message(message);
    }

    /// Returns true if a popup or custom view is currently active in the bottom pane.
    pub(crate) fn has_active_popup(&self) -> bool {
        self.bottom_pane.has_active_view()
    }

    pub(crate) fn view_captures_all_keys(&self) -> bool {
        self.bottom_pane.view_captures_all_keys()
    }

    pub(crate) fn has_active_overlay_or_popup(&self) -> bool {
        self.bottom_pane.has_active_overlay_or_popup()
    }

    pub(crate) fn composer_is_empty(&self) -> bool {
        self.bottom_pane.composer_is_empty()
    }

    /// True when the UI is in the regular composer state with no running task,
    /// no modal overlay (e.g. approvals or status indicator), and no composer popups.
    /// In this state Esc-Esc backtracking is enabled.
    pub(crate) fn is_normal_backtrack_mode(&self) -> bool {
        !self.can_control_external_turn()
            && !self
                .submitted_prompt
                .as_ref()
                .is_some_and(crate::host_client::PromptInterrupt::live)
            && self.bottom_pane.is_normal_backtrack_mode()
    }

    pub(crate) fn insert_str(&mut self, text: &str) {
        self.bottom_pane.insert_str(text);
    }

    /// Replace the composer content, placing the cursor at the end.
    /// For widget handoffs, transfer a composer draft instead.
    pub(crate) fn set_composer_text(&mut self, text: String) {
        self.bottom_pane.set_composer_text(text);
    }

    pub(crate) fn show_esc_backtrack_hint(&mut self) {
        self.bottom_pane.show_esc_backtrack_hint();
    }

    pub(crate) fn clear_esc_backtrack_hint(&mut self) {
        self.bottom_pane.clear_esc_backtrack_hint();
    }

    pub(crate) fn shutdown_harness_session(&self) {
        let Some(conversation_id) = self.managed_conversation_id else {
            return;
        };
        let child_grace = if self.cloud_mode {
            CLOUD_EXIT_CHILD_GRACE
        } else {
            std::time::Duration::ZERO
        };
        let Some(manager) = self.session_manager.clone() else {
            self.app_event_tx.send(AppEvent::InsertHistoryCell(Box::new(
                history_cell::new_error_event(NEEDS_OWN_HOST_MESSAGE.to_string()),
            )));
            return;
        };
        tokio::spawn(async move {
            if let Err(error) = manager.close(&conversation_id, child_grace).await {
                tracing::warn!(%error, "failed to shut down replaced harness session");
            }
        });
    }

    pub(crate) fn submit_harness_action(&self, action: crate::app_event::HarnessAction) {
        let Some(action) = self
            .history_action_on_host(action)
            .and_then(|action| self.prompts_action_on_host(action))
            .and_then(|action| self.goal_action_on_host(action))
            .and_then(|action| self.compact_action_on_host(action))
            .and_then(|action| self.shell_action_on_host(action))
        else {
            return;
        };
        let Some(handle) = self.harness_handle.clone() else {
            use crate::app_event::HarnessAction;
            match action {
                // Leaving a joined host ends only this terminal's view.
                HarnessAction::Shutdown { .. } => self.app_event_tx.send(AppEvent::ExitRequest),
                // A joined session's history and prompts live on its host.
                HarnessAction::AddHistory(_)
                | HarnessAction::LoadCustomPrompts
                | HarnessAction::LoadGoal
                | HarnessAction::HistoryEntry { .. }
                | HarnessAction::SearchHistory { .. }
                    if self.follows_host_session() => {}
                HarnessAction::Cancel
                | HarnessAction::ReclaimQueuedPrompt { .. }
                | HarnessAction::ResumeQueue
                | HarnessAction::Compact
                | HarnessAction::Branch(_)
                | HarnessAction::UndoTo(_)
                | HarnessAction::LoadUndoSnapshots
                | HarnessAction::RunUserShell { .. }
                | HarnessAction::CancelUserShell { .. }
                | HarnessAction::SetGoal { .. }
                | HarnessAction::SetGoalStatus(_)
                | HarnessAction::ClearGoal
                    if self.follows_host_session() =>
                {
                    self.app_event_tx.send(AppEvent::HarnessActionFailed(
                        NEEDS_OWN_HOST_MESSAGE.to_string(),
                    ));
                }
                HarnessAction::Cancel
                | HarnessAction::ReclaimQueuedPrompt { .. }
                | HarnessAction::ResumeQueue
                | HarnessAction::Compact
                | HarnessAction::Branch(_)
                | HarnessAction::UndoTo(_)
                | HarnessAction::LoadUndoSnapshots
                | HarnessAction::RunUserShell { .. }
                | HarnessAction::CancelUserShell { .. }
                | HarnessAction::AddHistory(_)
                | HarnessAction::HistoryEntry { .. }
                | HarnessAction::SearchHistory { .. }
                | HarnessAction::LoadCustomPrompts
                | HarnessAction::LoadGoal
                | HarnessAction::SetGoal { .. }
                | HarnessAction::SetGoalStatus(_)
                | HarnessAction::ClearGoal => self.app_event_tx.send(
                    AppEvent::HarnessActionFailed("No active harness session".to_string()),
                ),
            }
            return;
        };
        let app_event_tx = self.app_event_tx.clone();
        let generation = self.session_generation;
        tokio::spawn(async move {
            use crate::app_event::HarnessAction;
            let result = match action {
                HarnessAction::Cancel => handle.cancel().await,
                HarnessAction::ResumeQueue => handle.resume_queue().await,
                HarnessAction::ReclaimQueuedPrompt { event_id, action } => {
                    use crate::app_event::ReclaimOutcome;
                    let result = handle.reclaim_queued_prompt(event_id.clone()).await;
                    let outcome = match &result {
                        Ok(Some(text)) => ReclaimOutcome::Reclaimed(text.clone()),
                        Ok(None) => ReclaimOutcome::AlreadyStarted,
                        Err(_) => ReclaimOutcome::Failed,
                    };
                    app_event_tx.send(AppEvent::QueuedPromptReclaimed {
                        generation,
                        event_id,
                        action,
                        outcome,
                    });
                    result.map(|_| ())
                }
                HarnessAction::Shutdown { child_grace } => {
                    let result = handle.shutdown_with_grace(child_grace).await;
                    if result.is_err() {
                        app_event_tx.send(AppEvent::ExitRequest);
                    }
                    result
                }
                HarnessAction::Compact => handle.compact().await,
                HarnessAction::Branch(None) => handle.branch().await,
                HarnessAction::Branch(Some(turn)) => handle.branch_at(turn).await,
                HarnessAction::UndoTo(index) => handle.undo_to(index).await,
                HarnessAction::LoadUndoSnapshots => match handle.undo_snapshots().await {
                    Ok(snapshots) => {
                        app_event_tx.send(AppEvent::UndoSnapshotsLoaded(snapshots));
                        Ok(())
                    }
                    Err(error) => Err(error),
                },
                HarnessAction::RunUserShell { command, private } => {
                    handle
                        .run_user_shell(nori_harness::runtime::UserShellRequest {
                            command,
                            operation_id: None,
                            private,
                        })
                        .await
                }
                HarnessAction::CancelUserShell { operation_id } => {
                    handle.cancel_user_shell(Some(operation_id)).await
                }
                HarnessAction::AddHistory(text) => handle.add_history(text).await,
                HarnessAction::HistoryEntry { log_id, offset } => {
                    match handle.history_entry(log_id, offset).await {
                        Ok(entry) => {
                            app_event_tx.send(AppEvent::HistoryEntryLoaded {
                                log_id,
                                offset,
                                entry,
                            });
                            Ok(())
                        }
                        Err(error) => Err(error),
                    }
                }
                HarnessAction::SearchHistory { max_results } => {
                    match handle.search_history(max_results).await {
                        Ok(entries) => {
                            app_event_tx.send(AppEvent::HistorySearchLoaded(entries));
                            Ok(())
                        }
                        Err(error) => Err(error),
                    }
                }
                HarnessAction::LoadCustomPrompts => match handle.custom_prompts().await {
                    Ok(prompts) => {
                        app_event_tx.send(AppEvent::CustomPromptsLoaded(prompts));
                        Ok(())
                    }
                    Err(error) => Err(error),
                },
                HarnessAction::LoadGoal => match handle.goal().await {
                    Ok(goal) => {
                        app_event_tx.send(AppEvent::GoalLoaded(goal));
                        Ok(())
                    }
                    Err(error) => Err(error),
                },
                HarnessAction::SetGoal { objective, status } => {
                    handle.set_goal(objective, status).await.map(drop)
                }
                HarnessAction::SetGoalStatus(status) => {
                    handle.set_goal_status(status).await.map(drop)
                }
                HarnessAction::ClearGoal => handle.clear_goal().await,
            };
            if let Err(error) = result
                && !handle.is_expected_shutdown_error(&error)
            {
                app_event_tx.send(AppEvent::HarnessActionFailed(error.to_string()));
            }
        });
    }

    pub(crate) fn submit_prompt(&mut self, content: Vec<nori_protocol::acp::v1::ContentBlock>) {
        let Some(handle) = self.harness_handle.clone() else {
            self.app_event_tx.send(AppEvent::HarnessActionFailed(
                "No active harness session".to_string(),
            ));
            return;
        };
        let app_event_tx = self.app_event_tx.clone();
        let interrupt = self
            .managed_conversation_id
            .filter(|_| !self.cloud_mode && !self.locally_owned_request_active())
            .map(|session| crate::host_client::PromptInterrupt::new(session.to_string()));
        if let Some(pending) = &interrupt {
            crate::host_client::PromptInterrupt::track_first(&mut self.submitted_prompt, pending);
        }
        tokio::spawn(async move {
            match handle.prompt(content).await {
                Ok(nori_protocol::acp::v1::RequestId::Str(id)) => {
                    if let Some(call) = interrupt.and_then(|pending| pending.admitted_id(Some(&id)))
                    {
                        app_event_tx.send(AppEvent::HostRequest {
                            call,
                            reply: crate::app_event_sender::HostReply::ReportError(
                                app_event_tx.clone(),
                            ),
                        });
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    if let Some(pending) = interrupt {
                        pending.retire();
                    }
                    if !handle.is_expected_shutdown_error(&error)
                        && error
                            .downcast_ref::<nori_harness::backend::PromptWithdrawn>()
                            .is_none()
                    {
                        app_event_tx.send(AppEvent::HarnessActionFailed(error.to_string()));
                    }
                }
            }
        });
    }

    pub(crate) fn token_usage(&self) -> crate::ui_types::TokenUsage {
        crate::ui_types::TokenUsage::default()
    }

    /// The session manager key of the session this widget drives.
    pub(crate) fn managed_conversation_id(&self) -> Option<ConversationId> {
        self.managed_conversation_id
    }

    pub(crate) fn conversation_id(&self) -> Option<ConversationId> {
        self.conversation_id
    }

    pub(crate) fn rollout_path(&self) -> Option<PathBuf> {
        self.current_rollout_path.clone()
    }

    /// Return a reference to the widget's current config (includes any
    /// runtime overrides applied via TUI, e.g., model or approval policy).
    pub(crate) fn config_ref(&self) -> &Config {
        &self.config
    }

    /// Replace the runtime config snapshot after an in-TUI edit.
    pub(crate) fn set_config(&mut self, config: Config) {
        self.set_thoughts_in_history(config.thoughts_in_history);
        self.config = config;
    }

    pub(crate) fn set_thoughts_in_history(&mut self, enabled: bool) {
        if self.config.thoughts_in_history == enabled {
            return;
        }
        self.config.thoughts_in_history = enabled;
        if enabled {
            self.set_status_header(crate::status_indicator_widget::pick_status_message(
                self.config.custom_working_messages,
                &self.config.custom_working_message_list,
            ));
        } else if let Some(header) = thought_status_header(&self.thought_status_text) {
            self.set_status_header(header);
        }
        self.request_redraw();
    }

    /// Forward MCP auth statuses to the active bottom pane view.
    pub(crate) fn update_mcp_auth_statuses(
        &mut self,
        statuses: &std::collections::HashMap<String, codex_rmcp_client::McpAuthStatus>,
    ) {
        self.bottom_pane.update_mcp_auth_statuses(statuses);
    }

    /// Forward MCP OAuth completion to the active bottom pane view.
    pub(crate) fn handle_mcp_oauth_complete(&mut self, server_name: &str, success: bool) {
        self.bottom_pane
            .handle_mcp_oauth_complete(server_name, success);
    }

    /// Get a reference to the session statistics tracker.
    pub(crate) fn session_stats(&self) -> &SessionStats {
        &self.session_stats
    }

    pub(crate) fn clear_token_usage(&mut self) {}

    pub(super) fn as_renderable(&self) -> RenderableItem<'_> {
        let active_cell_renderable = match &self.active_cell {
            Some(cell) => RenderableItem::Borrowed(cell).inset(Insets::tlbr(1, 0, 0, 0)),
            None => RenderableItem::Owned(Box::new(())),
        };
        let mut flex = FlexRenderable::new();
        if let Some(preview) = self
            .stream_controller
            .as_ref()
            .and_then(crate::streaming::controller::StreamController::preview)
        {
            flex.push(0, preview);
        }
        flex.push(1, active_cell_renderable);
        if self.config.thoughts_in_history && !self.pending_thought.is_empty() {
            flex.push(
                1,
                RenderableItem::Borrowed(&self.pending_thought).inset(Insets::tlbr(1, 0, 0, 0)),
            );
        }
        // Pinned plan drawer: renders the latest plan state between the active
        // cell and the bottom pane. When no plan has been received yet, the
        // guard on `pinned_plan` being `Some` means the drawer contributes
        // zero height.
        if let Some(plan) = &self.pinned_plan {
            match self.plan_drawer_mode {
                PlanDrawerMode::Collapsed => {
                    flex.push(
                        0,
                        RenderableItem::Owned(Box::new(
                            crate::pinned_plan_drawer::PinnedPlanDrawerCollapsed::new(plan),
                        ))
                        .inset(Insets::tlbr(1, 0, 0, 0)),
                    );
                }
                PlanDrawerMode::Expanded => {
                    flex.push(
                        0,
                        RenderableItem::Owned(Box::new(
                            crate::pinned_plan_drawer::PinnedPlanDrawer::new(plan),
                        ))
                        .inset(Insets::tlbr(1, 0, 0, 0)),
                    );
                }
                PlanDrawerMode::Off => {}
            }
        }
        if !self.session_lines.is_empty() {
            flex.push(
                0,
                RenderableItem::Owned(Box::new(
                    ratatui::widgets::Paragraph::new(self.session_lines.clone())
                        .wrap(ratatui::widgets::Wrap { trim: false }),
                ))
                .inset(Insets::tlbr(1, 2, 0, 0)),
            );
        }
        flex.push(
            0,
            RenderableItem::Borrowed(&self.bottom_pane).inset(Insets::tlbr(1, 0, 0, 0)),
        );
        RenderableItem::Owned(Box::new(flex))
    }

    // --- Terminal title management ---

    /// Returns the project name derived from the working directory.
    fn project_name(&self) -> String {
        self.config
            .cwd
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    /// Whether the terminal title spinner should animate right now.
    pub(crate) fn should_animate_terminal_title_spinner(&self) -> bool {
        self.config.animations && (self.bottom_pane.is_task_running() || self.proactive_turn_active)
    }

    /// Recompute and write the terminal title. Schedules the next animation
    /// frame if the spinner is active.
    pub(crate) fn refresh_terminal_title(&mut self) {
        fn first_line(text: &str) -> Option<&str> {
            text.lines().map(str::trim).find(|line| !line.is_empty())
        }

        if !self.foreground {
            return;
        }
        let now = Instant::now();
        let spinner_frame = if self.should_animate_terminal_title_spinner() {
            Some(crate::terminal_title::spinner_frame_at(
                self.terminal_title_animation_origin,
                now,
            ))
        } else {
            None
        };

        let project = self.project_name();
        let title = crate::terminal_title::compose_title(
            &crate::terminal_title::TitleParts {
                agent: self.bottom_pane.agent_display_name(),
                project: &project,
                session: self.session_info_state.title().and_then(first_line),
                first_prompt: self.first_prompt_text.as_deref().and_then(first_line),
            },
            spinner_frame,
        );
        if title.is_empty() {
            return;
        }

        // Skip redundant writes.
        if self.last_terminal_title.as_deref() == Some(&title) {
            // Still schedule the next frame so the animation continues.
            if spinner_frame.is_some() {
                self.frame_requester
                    .schedule_frame_in(crate::terminal_title::SPINNER_INTERVAL);
            }
            return;
        }

        if let Err(err) = crate::terminal_title::set_terminal_title(&title) {
            tracing::debug!(error = %err, "failed to set terminal title");
        }
        self.last_terminal_title = Some(title);

        if spinner_frame.is_some() {
            self.frame_requester
                .schedule_frame_in(crate::terminal_title::SPINNER_INTERVAL);
        }
    }

    pub(crate) fn show_session_list(&mut self, rows: Vec<crate::bottom_pane::SessionRow>) {
        self.bottom_pane.show_session_list(rows);
        self.request_redraw();
    }

    pub(crate) fn session_list_in_front(&self) -> bool {
        self.bottom_pane.session_list_in_front()
    }

    pub(crate) fn close_session_list(&mut self) {
        self.bottom_pane.close_session_list();
    }

    pub(crate) fn update_session_list(&mut self, rows: &[crate::bottom_pane::SessionRow]) {
        self.bottom_pane.update_session_list(rows);
    }

    /// Replace the lines about other sessions shown above the bottom pane.
    pub(crate) fn set_session_lines(&mut self, lines: Vec<Line<'static>>) {
        if self.session_lines != lines {
            self.session_lines = lines;
            self.frame_requester.schedule_frame();
        }
    }

    /// Bring the session on screen, or park it behind another session.
    pub(crate) fn set_foreground(&mut self, foreground: bool) {
        self.foreground = foreground;
        if foreground {
            self.bottom_pane.request_shown();
            self.last_terminal_title = None;
            self.refresh_terminal_title();
            self.frame_requester.schedule_frame();
        }
    }

    /// Clear the managed terminal title and reset the cache.
    pub(crate) fn clear_managed_terminal_title(&mut self) -> std::io::Result<()> {
        self.last_terminal_title = None;
        crate::terminal_title::clear_terminal_title()
    }

    /// Called before every frame draw to advance the terminal title spinner.
    pub(crate) fn pre_draw_tick(&mut self) {
        if self.should_animate_terminal_title_spinner() {
            self.refresh_terminal_title();
        }
        if let Some(controller) = self.stream_controller.as_mut()
            && let Some(wait) = controller.show_unfinished_when_quiet(std::time::Instant::now())
        {
            self.frame_requester.schedule_frame_in(wait);
        }
    }
}
