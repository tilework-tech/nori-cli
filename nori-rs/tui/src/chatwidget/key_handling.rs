use super::*;

impl ChatWidget {
    pub(crate) fn handle_key_event(&mut self, key_event: KeyEvent) {
        // Ctrl+D leaves a joined host whatever the composer holds; a popup
        // such as the session list keeps its own Ctrl+D.
        if self.host_connection.is_some()
            && key_event.code == KeyCode::Char('d')
            && key_event.modifiers == KeyModifiers::CONTROL
            && key_event.kind == KeyEventKind::Press
            && !self.bottom_pane.has_active_view()
        {
            self.begin_exit();
            return;
        }
        if key_event.code == KeyCode::Char('t')
            && key_event.modifiers == KeyModifiers::ALT
            && key_event.kind == KeyEventKind::Press
            && self.take_host_control()
        {
            return;
        }
        // Alt+Up is reserved for moving to a parent session, which the app
        // does before the widget sees the key. Whatever reaches the widget
        // has no parent to move to, so it changes nothing: not the queue, its
        // selection, the draft, or history recall.
        if key_event.code == KeyCode::Up
            && key_event.modifiers == KeyModifiers::ALT
            && matches!(key_event.kind, KeyEventKind::Press | KeyEventKind::Repeat)
            && !self.exiting
            && !self.bottom_pane.has_active_overlay_or_popup()
        {
            return;
        }
        if self.handle_queue_list_key(key_event) {
            return;
        }
        if self.handle_notice_key(key_event) {
            return;
        }
        if key_event.code == KeyCode::Esc
            && key_event.kind != KeyEventKind::Press
            && !self.cloud_mode
            && self.managed_conversation_id.is_some()
        {
            return;
        }
        if key_event.code == KeyCode::Esc
            && key_event.kind == KeyEventKind::Press
            && !self.exiting
            && self.bottom_pane.can_interrupt_with_escape(key_event)
        {
            // Only a joined host's controller interrupts; others are told why.
            if let Some(refusal) = self.host_input_refusal() {
                if self.external_turn.is_some() || self.bottom_pane.is_task_running() {
                    self.add_error_message(refusal);
                    return;
                }
            } else if self.can_control_external_turn() {
                self.request_external_cancel();
                return;
            } else if self.interrupt_host_prompt() {
                return;
            }
        }
        match key_event {
            KeyEvent {
                code: KeyCode::Char(c),
                modifiers,
                kind: KeyEventKind::Press,
                ..
            } if modifiers.contains(KeyModifiers::CONTROL) && c.eq_ignore_ascii_case(&'c') => {
                self.on_ctrl_c();
                return;
            }
            KeyEvent {
                code: KeyCode::Char(c),
                modifiers,
                kind: KeyEventKind::Press,
                ..
            } if modifiers.contains(KeyModifiers::CONTROL) && c.eq_ignore_ascii_case(&'v') => {
                match paste_image_to_temp_png() {
                    Ok((path, info)) => {
                        self.attach_image(
                            path,
                            info.width,
                            info.height,
                            info.encoded_format.label(),
                        );
                    }
                    Err(err) => {
                        tracing::warn!("failed to paste image: {err}");
                        self.add_to_history(history_cell::new_error_event(format!(
                            "Failed to paste image: {err}",
                        )));
                    }
                }
                return;
            }
            KeyEvent {
                code: KeyCode::BackTab,
                kind: KeyEventKind::Press,
                ..
            } if !self.exiting
                && !self.bottom_pane.has_active_overlay_or_popup()
                && self.cycle_acp_mode_config() =>
            {
                return;
            }
            KeyEvent {
                code: KeyCode::Up,
                modifiers: KeyModifiers::NONE,
                kind: KeyEventKind::Press,
                ..
            } if !self.exiting
                && !self.bottom_pane.has_active_overlay_or_popup()
                && self.bottom_pane.composer_is_empty()
                && !self.bottom_pane.is_in_paste_burst()
                && self.focus_queue_list() =>
            {
                return;
            }
            KeyEvent {
                code: KeyCode::Enter,
                modifiers: KeyModifiers::NONE,
                kind: KeyEventKind::Press,
                ..
            } if !self.exiting
                && !self.bottom_pane.has_active_overlay_or_popup()
                && self.bottom_pane.composer_is_empty()
                && !self.bottom_pane.is_in_paste_burst()
                && self.resume_paused_queue() =>
            {
                return;
            }
            KeyEvent {
                code: KeyCode::Tab,
                modifiers: KeyModifiers::NONE,
                kind: KeyEventKind::Press,
                ..
            } if !self.exiting
                && !self.cloud_mode
                && !self.bottom_pane.has_active_overlay_or_popup()
                && self.complete_new_session_folder() =>
            {
                return;
            }
            other if other.kind == KeyEventKind::Press => {
                self.bottom_pane.clear_ctrl_c_quit_hint();
            }
            _ => {}
        }

        use crate::follow_up::Delivery;
        use crate::presentation::session_runtime::SessionPhaseView;
        use nori_harness::FollowUpIntent;
        let active_turn = self.active_turn().cloned();
        let (text, intent) = match self
            .bottom_pane
            .handle_key_event_with_queue(key_event, active_turn.is_some())
        {
            InputResult::Submitted(text)
                if (self.cloud_mode && !self.session_configured_received)
                    || self.follow_only_attachment =>
            {
                self.bottom_pane.restore_composer_submission(text);
                return;
            }
            // Leaving a joined host is always allowed, even while watching
            // or reconnecting.
            InputResult::Submitted(text)
                if self.host_connection.is_some() && text.trim() == host_role::DETACH_COMMAND =>
            {
                self.begin_exit();
                return;
            }
            InputResult::Submitted(text)
                if self.host_connection.is_some() && text.trim() == host_role::CANCEL_COMMAND =>
            {
                self.cancel_host_turn();
                return;
            }
            InputResult::Submitted(text) | InputResult::Queued(text)
                if self.host_input_refusal().is_some()
                    && !host_role::refuses_with_its_own_reason(&text) =>
            {
                self.bottom_pane.restore_composer_submission(text);
                if let Some(refusal) = self.host_input_refusal() {
                    self.add_error_message(refusal);
                }
                return;
            }
            InputResult::Submitted(text) => (text, FollowUpIntent::Steer),
            InputResult::Queued(text) => (text, FollowUpIntent::Queue),
            InputResult::Command(cmd) => {
                self.dispatch_command(cmd);
                return;
            }
            InputResult::None => return,
        };
        self.settle_notices_for_prompt();
        let message = UserMessage {
            text,
            image_paths: self.bottom_pane.take_recent_submission_images(),
        };
        let delivery = match active_turn {
            Some(turn) => Delivery::FollowUp { turn, intent },
            None if !self.cloud_mode
                && matches!(self.acp_session_phase, None | Some(SessionPhaseView::Idle)) =>
            {
                Delivery::IfIdle
            }
            None => Delivery::Default,
        };
        self.submit_composed_message(message, delivery);
    }

    pub(crate) fn attach_image(
        &mut self,
        path: PathBuf,
        width: u32,
        height: u32,
        format_label: &str,
    ) {
        tracing::info!(
            "attach_image path={path:?} width={width} height={height} format={format_label}",
        );
        self.bottom_pane
            .attach_image(path, width, height, format_label);
        self.request_redraw();
    }

    pub(super) fn dispatch_command(&mut self, cmd: SlashCommand) {
        self.dispatch_command_in(cmd, None);
    }

    /// Run `cmd`; `folder` is where `/new` starts its session.
    pub(super) fn dispatch_command_in(
        &mut self,
        cmd: SlashCommand,
        folder: Option<std::path::PathBuf>,
    ) {
        // Once exit begins, the session is over: ignore repeated quit
        // commands and refuse everything else instead of racing teardown.
        if self.exiting {
            if !matches!(cmd, SlashCommand::Quit | SlashCommand::Exit) {
                let message = format!("'/{}' is unavailable while exiting.", cmd.command());
                self.add_to_history(history_cell::new_error_event(message));
                self.request_redraw();
            }
            return;
        }
        // With several sessions, starting another one leaves the busy one
        // running in the background.
        let starts_beside = matches!(
            cmd,
            SlashCommand::New | SlashCommand::Agent | SlashCommand::Resume
        );
        let closes_local_session = cmd == SlashCommand::Close && !self.cloud_mode;
        if !cmd.available_during_task()
            && !starts_beside
            && !closes_local_session
            && self.bottom_pane.is_task_running()
        {
            let message = format!(
                "'/{}' is disabled while a task is in progress.",
                cmd.command()
            );
            self.add_to_history(history_cell::new_error_event(message));
            self.request_redraw();
            return;
        }
        // While a /close awaits the agent, block session-switching commands:
        // the deferred NewSession would otherwise clobber whatever session the
        // user switched to in the meantime.
        if self.session_close_in_flight
            && matches!(
                cmd,
                SlashCommand::New
                    | SlashCommand::Resume
                    | SlashCommand::ResumeViewonly
                    | SlashCommand::Agent
                    | SlashCommand::Close
            )
        {
            let message = format!("'/{}' is disabled while the session closes.", cmd.command());
            self.add_to_history(history_cell::new_error_event(message));
            self.request_redraw();
            return;
        }
        // Unified availability gate: server-advertised verdicts and
        // client-side cloud/local scoping share one mechanism. /quit and
        // /exit are exempt — they must never be disabled.
        if !matches!(cmd, SlashCommand::Quit | SlashCommand::Exit)
            && !self.ensure_builtin_command_enabled(cmd)
        {
            return;
        }
        match cmd {
            SlashCommand::New if self.host_connection.is_some() => {
                self.start_host_session("");
            }
            SlashCommand::New => self.app_event_tx.send(match folder {
                Some(folder) => AppEvent::NewSessionIn(folder),
                None => AppEvent::NewSession,
            }),
            SlashCommand::Delegate => {
                self.handle_delegate_command("/delegate");
            }
            SlashCommand::Sessions => {
                self.app_event_tx.send(AppEvent::OpenSessionList);
            }
            SlashCommand::Resume => {
                self.app_event_tx.send(AppEvent::OpenAgentSessionPicker);
            }
            SlashCommand::ResumeViewonly => {
                self.open_viewonly_session_picker();
            }
            SlashCommand::Close => {
                if !self.cloud_mode {
                    self.start_host_close();
                } else {
                    self.start_cloud_close();
                }
            }
            SlashCommand::Init => {
                let init_target = self.config.cwd.join(DEFAULT_PROJECT_DOC_FILENAME);
                if init_target.exists() {
                    let message = format!(
                        "{DEFAULT_PROJECT_DOC_FILENAME} already exists here. Skipping /init to avoid overwriting it."
                    );
                    self.add_info_message(message, None);
                    return;
                }
                const INIT_PROMPT: &str = include_str!("../../prompt_for_init_command.md");
                self.submit_user_message(INIT_PROMPT.to_string().into());
            }
            SlashCommand::InstallNoriTv => {
                const PROMPT: &str = include_str!("../../prompt_for_install_nori_tv.md");
                self.submit_user_message(PROMPT.to_string().into());
            }
            SlashCommand::UpdateNoriTv => {
                const PROMPT: &str = include_str!("../../prompt_for_update_nori_tv.md");
                self.submit_user_message(PROMPT.to_string().into());
            }
            SlashCommand::Compact => {
                self.clear_token_usage();
                self.app_event_tx.send(AppEvent::HarnessAction(
                    crate::app_event::HarnessAction::Compact,
                ));
            }
            SlashCommand::Agent if self.host_connection.is_some() => {
                self.open_host_agent_popup();
            }
            SlashCommand::Agent => {
                self.open_agent_popup();
            }
            SlashCommand::Model => {
                self.open_model_popup();
            }
            SlashCommand::Config => {
                self.open_session_config_popup();
            }
            SlashCommand::Approvals => {
                self.open_approvals_popup();
            }
            SlashCommand::Settings => {
                self.open_settings_popup(None);
            }
            SlashCommand::Vim => self.open_vim_mode_picker(self.config.vim_mode, false),
            SlashCommand::Screen => self.app_event_tx.send(AppEvent::ToggleScreenMode),
            SlashCommand::Goal => {
                self.request_thread_goal_status();
            }
            SlashCommand::Quit | SlashCommand::Exit => {
                self.begin_exit();
            }
            SlashCommand::Login => {
                self.handle_login_command();
            }
            SlashCommand::ApiKey => self.open_api_key_preference(),
            SlashCommand::Logout => {
                self.add_info_message(
                    "To logout, run the agent's logout command directly (e.g., `claude /logout`)"
                        .to_string(),
                    None,
                );
            }
            SlashCommand::Undo => {
                self.app_event_tx.send(AppEvent::HarnessAction(
                    crate::app_event::HarnessAction::LoadUndoSnapshots,
                ));
            }
            SlashCommand::Browse => match self.config.file_manager {
                Some(fm) => {
                    self.app_event_tx.send(AppEvent::BrowseFiles(fm));
                }
                None => {
                    self.add_error_message(
                        "No file manager configured. Use /settings to set one.".to_string(),
                    );
                }
            },
            SlashCommand::Diff => {
                self.add_diff_in_progress();
                let tx = self.app_event_tx.clone();
                let dir = self
                    .effective_cwd_tracker
                    .effective_cwd()
                    .cloned()
                    .unwrap_or_else(|| self.config.cwd.clone());
                tokio::spawn(async move {
                    let text = match get_git_diff(Some(&dir)).await {
                        Ok((is_git_repo, diff_text)) => {
                            if is_git_repo {
                                diff_text
                            } else {
                                "`/diff` - _not inside a git repository_".to_string()
                            }
                        }
                        Err(e) => format!("Failed to compute diff: {e}"),
                    };
                    tx.send(AppEvent::DiffResult(text));
                });
            }
            SlashCommand::Mention => {
                self.insert_str("@");
            }
            SlashCommand::Status => {
                self.add_status_output();
            }
            SlashCommand::Context => self.add_context_output(),
            SlashCommand::Memory => {
                self.add_memory_output();
            }
            SlashCommand::FirstPrompt => {
                if let Some(text) = &self.first_prompt_text {
                    self.add_info_message(text.clone(), None);
                } else {
                    self.add_info_message("No prompt has been submitted yet.".to_string(), None);
                }
            }
            SlashCommand::Mcp => {
                self.open_mcp_servers_popup();
            }
            SlashCommand::SwitchSkillset => {
                self.handle_switch_skillset_command();
            }
            SlashCommand::Worktree => self.move_to_worktree(),
            SlashCommand::Fork => {
                self.app_event_tx.send(AppEvent::OpenForkPicker);
            }
            #[cfg(unix)]
            SlashCommand::Browser => {
                if let Some((ws_url, cdp_port)) =
                    nori_harness::backend::browser_session::active_session_info()
                {
                    self.add_info_message(
                        format!("Browser already running on CDP port {cdp_port} ({ws_url})"),
                        None,
                    );
                    return;
                }
                // Open the profile picker, pre-selected on the saved default.
                let current = nori_config::NoriConfig::load()
                    .map(|config| config.browser_profile)
                    .unwrap_or_default();
                self.open_browser_profile_picker(current);
            }
            #[cfg(not(unix))]
            SlashCommand::Browser => {
                self.add_info_message(
                    "/browser is only available on Unix systems".to_string(),
                    None,
                );
            }
        }
    }

    /// Spawn a Chrome session for the chosen profile `mode` and notify the agent
    /// once CDP is ready. Invoked after the user picks a tier in `/browser`.
    #[cfg(unix)]
    pub(crate) fn launch_browser_session(&mut self, mode: nori_config::BrowserProfileMode) {
        self.add_info_message("Launching browser...".to_string(), None);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            match nori_harness::backend::browser_session::BrowserSession::launch_and_store(mode)
                .await
            {
                Ok((ws_url, cdp_port)) => {
                    tx.send(AppEvent::BrowserLaunched { ws_url, cdp_port });
                }
                Err(err) => {
                    tx.send(AppEvent::BrowserLaunchFailed(format!("{err:#}")));
                }
            }
        });
    }

    pub(crate) fn handle_paste(&mut self, text: String) {
        self.bottom_pane.blur_queue_list();
        self.bottom_pane.handle_paste(text);
    }

    // Returns true if caller should skip rendering this frame (a future frame is scheduled).
    pub(crate) fn handle_paste_burst_tick(&mut self, frame_requester: FrameRequester) -> bool {
        if self.bottom_pane.flush_paste_burst_if_due() {
            // A paste just flushed; request an immediate redraw and skip this frame.
            self.request_redraw();
            true
        } else if self.bottom_pane.is_in_paste_burst() {
            // While capturing a burst, schedule a follow-up tick and skip this frame
            // to avoid redundant renders between ticks.
            frame_requester.schedule_frame_in(
                crate::bottom_pane::ChatComposer::recommended_paste_flush_delay(),
            );
            true
        } else {
            false
        }
    }
}
