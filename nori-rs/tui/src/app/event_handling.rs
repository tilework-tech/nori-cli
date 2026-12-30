use super::*;

#[derive(Debug, PartialEq, Eq)]
enum CandidateActivationEvent {
    Forward,
    CapturedError,
    Ended(String),
}

fn classify_candidate_activation_event(
    event: &nori_protocol::SessionEvent,
    activation_error: &mut Option<String>,
) -> CandidateActivationEvent {
    match event {
        nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
            response: Err(error),
            ..
        }) => {
            tracing::warn!(
                code = i32::from(error.code),
                reason = %nori_harness::agent_error::agent_error_reason(error),
                "ACP candidate activation request failed"
            );
            // The end of the session explains it, once the agent is done.
            CandidateActivationEvent::CapturedError
        }
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::RequestFailed(failure)) => {
            tracing::warn!(
                message = %failure.message,
                kind = ?failure.kind,
                "candidate activation request failed"
            );
            if activation_error.is_none() {
                *activation_error = Some(failure.message.clone());
            }
            CandidateActivationEvent::CapturedError
        }
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionEnded(ended)) => {
            CandidateActivationEvent::Ended(activation_error.take().unwrap_or_else(|| {
                ended
                    .message
                    .clone()
                    .unwrap_or_else(|| "Candidate session ended during activation".to_string())
            }))
        }
        _ => CandidateActivationEvent::Forward,
    }
}

impl App {
    /// Clear and report a due deferred agent spawn.
    ///
    /// Per-session startup defers the agent spawn until the chosen skillset's
    /// files are on disk. Returns `true` (clearing the pending flag) when a
    /// spawn is now due; `false` while agent preparation is still in
    /// flight or no spawn was deferred. Shared by the skillset-applied and
    /// picker-dismissed paths so their guard cannot drift.
    /// Start the session a per-session skillset choice deferred: through
    /// the owned host locally, in-process in cloud mode.
    fn start_deferred_session(&mut self) {
        if self.cloud_mode {
            self.pending_session_activation = Some(PendingSessionActivation::New);
            self.begin_agent_preparation(crate::app_event::AgentPrepareIntent::Idle);
        } else {
            self.begin_host_startup();
        }
    }

    pub(super) fn take_deferred_spawn(&mut self) -> bool {
        if self.deferred_spawn_pending && self.primary_agent_preparation.is_none() {
            self.deferred_spawn_pending = false;
            true
        } else {
            false
        }
    }

    /// Resolve a deferred agent spawn and refresh system info after a skillset
    /// install or switch completes. Both `SkillsetInstallResult` and
    /// `SkillsetSwitchResult` route here: a per-session startup that lands on a
    /// non-worktree cwd installs (rather than switches), so the deferred spawn
    /// must resolve on either result or the agent never starts.
    fn on_skillset_applied(&mut self, success: bool) {
        if !success {
            return;
        }
        if self.take_deferred_spawn() {
            // The chosen skillset has written its workspace state, so activate
            // the session now instead of waiting for the first prompt.
            self.start_deferred_session();
        }
        self.request_system_info_refresh(
            self.config.cwd.clone(),
            self.config.active_agent.clone().into(),
            self.chat_widget.first_prompt_text(),
        );
    }

    pub(crate) async fn handle_tui_event(
        &mut self,
        tui: &mut tui::Tui,
        event: TuiEvent,
    ) -> Result<bool> {
        if matches!(event, TuiEvent::Draw) {
            self.handle_resize_reflow_draw(tui)?;
            self.run_pending_session_reprint(tui)?;
        }
        if self.overlay.is_some() {
            let _ = self.handle_backtrack_overlay_event(tui, event).await?;
        } else {
            match event {
                TuiEvent::Key(key_event) => {
                    if !self.page_up_into_joined_transcript(tui, key_event).await? {
                        self.handle_key_event(tui, key_event).await;
                    }
                }
                TuiEvent::Paste(pasted) => {
                    self.chat_widget.handle_paste(pasted);
                }
                TuiEvent::Draw => {
                    self.adopt_delegated_sessions(tui);
                    self.refresh_session_overview(tui.terminal.size()?.width);
                    if self.chat_widget.session_list_in_front() {
                        // The list's "Ns ago" ages advance with the clock alone.
                        tui.frame_requester()
                            .schedule_frame_in(std::time::Duration::from_secs(1));
                    }
                    self.refresh_joined_session_status();
                    self.chat_widget.pre_draw_tick();
                    self.chat_widget.maybe_post_pending_notification(tui);
                    self.post_parked_session_notifications(tui);
                    if self
                        .chat_widget
                        .handle_paste_burst_tick(tui.frame_requester())
                    {
                        return Ok(true);
                    }
                    if self.screen.is_full_screen() {
                        self.commit_startup_header(tui);
                        self.draw_full_screen(tui)?;
                        return Ok(true);
                    }
                    let header = self.advance_startup_header(tui)?;
                    tui.draw(
                        self.chat_widget
                            .desired_height(tui.terminal.size()?.width)
                            .saturating_add(header),
                        |frame| {
                            let (top, chat) =
                                super::startup_header::split_viewport(frame.area(), header);
                            self.render_startup_header(top, frame.buffer);
                            self.chat_widget.render(chat, frame.buffer);
                            if let Some((x, y)) = self.chat_widget.cursor_pos(chat) {
                                frame.set_cursor_position((x, y));
                            }
                        },
                    )?;
                }
            }
        }
        Ok(true)
    }

    pub(super) fn apply_approval_preset(
        &mut self,
        approval: AskForApproval,
        sandbox: SandboxPolicy,
    ) {
        self.config.approval_policy = approval;
        self.config.sandbox_policy = sandbox.clone();
        #[cfg(target_os = "windows")]
        if !matches!(sandbox, nori_config::SandboxPolicy::ReadOnly)
            || codex_sandbox::get_platform_sandbox().is_some()
        {
            self.config.forced_auto_mode_downgraded_on_windows = false;
        }
        self.chat_widget.set_approval_policy(approval);
        self.chat_widget.set_sandbox_policy(sandbox);
    }

    pub(super) async fn handle_event(
        &mut self,
        tui: &mut tui::Tui,
        event: AppEvent,
        host: &mut super::host_link::HostLink,
    ) -> Result<bool> {
        match event {
            AppEvent::HostRequest { call, reply } => host.request(call, reply),
            AppEvent::ContextTimelineReady {
                generation,
                conversation_id,
                result,
            } => {
                self.chat_widget
                    .handle_context_timeline(generation, conversation_id, result);
            }
            AppEvent::ToggleScreenMode => self.toggle_screen_mode(tui)?,
            AppEvent::TakeHostControl => host.take_control(),
            AppEvent::JoinedSubscribed { id, result } => self.on_joined_subscribed(id, result),
            AppEvent::JoinedSessionStarted { id, note } => self.open_when_listed(id, note),
            AppEvent::JoinedSessionRestarted { generation } => {
                self.on_joined_session_restarted(generation);
            }
            AppEvent::ChooseHostAgent { slug, name } => {
                self.chat_widget.choose_host_agent(slug, name);
            }
            AppEvent::HostSessionConfigSet {
                session_id,
                config_id,
                option_name,
                value_name,
                result,
            } => self.with_joined_widget(session_id, |widget| {
                widget.on_host_session_config_set(config_id, option_name, value_name, result);
            }),
            AppEvent::HostAgentNotReplaced {
                session_id,
                message,
            } => self.with_joined_widget(session_id, |widget| {
                widget.on_host_agent_not_replaced(message);
            }),
            AppEvent::HostAgentReplaced {
                session_id,
                slug,
                name,
            } => self.with_joined_widget(session_id, |widget| {
                widget.on_host_agent_replaced(slug, name);
            }),
            AppEvent::HostFoldersFound {
                generation,
                text,
                found,
            } => self.on_host_folders_found(generation, &text, found),
            AppEvent::WorktreeMoved { generation, cwd } => {
                if self.chat_widget.session_generation() == generation {
                    self.update_search_directory(cwd.clone());
                    self.chat_widget.on_worktree_moved(cwd);
                } else if let Some(parked) = self.session_deck.parked_mut(generation) {
                    parked.widget.on_worktree_moved(cwd);
                }
                tui.frame_requester().schedule_frame();
            }
            AppEvent::NewSessionIn(folder) => {
                self.new_session_in(folder, tui.frame_requester());
                tui.frame_requester().schedule_frame();
            }
            AppEvent::NewSession | AppEvent::StartForInput => {
                if matches!(event, AppEvent::NewSession) {
                    self.override_startup_replay(true);
                }
                if !matches!(self.candidate_agent, Some(CandidateAgent::Prepared { .. }))
                    && self.chat_widget.has_harness_session()
                    && self.refuse_at_session_cap()
                {
                    return Ok(true);
                }
                if matches!(self.candidate_agent, Some(CandidateAgent::Prepared { .. })) {
                    self.activate_host_candidate(None);
                    tui.frame_requester().schedule_frame();
                    return Ok(true);
                }

                if self.new_session_return.is_some() || self.host_start_holds_input() {
                    // The pending screen holds this prompt for the session
                    // the host is starting.
                    return Ok(true);
                }
                if !self.cloud_mode
                    && self.chat_widget.has_harness_session()
                    && self.primary_agent_preparation.is_none()
                    && self.prepared_agent.is_none()
                {
                    self.begin_host_new_session();
                    self.show_pending_new_session(tui.frame_requester());
                    tui.frame_requester().schedule_frame();
                    return Ok(true);
                }
                self.discard_candidate();
                if let Some(preparation) = &mut self.primary_agent_preparation {
                    preparation.intent = crate::app_event::AgentPrepareIntent::Idle;
                    self.pending_session_activation = Some(PendingSessionActivation::New);
                    return Ok(true);
                }
                if self.prepared_agent.is_some() {
                    self.pending_session_activation = Some(PendingSessionActivation::New);
                    let agent = match self.take_refreshed_prepared_agent() {
                        Ok(Some(agent)) => agent,
                        Ok(None) => return Ok(true),
                        Err(error) => {
                            self.chat_widget.add_error_message(format!(
                                "Couldn't activate prepared agent: {error}"
                            ));
                            return Ok(true);
                        }
                    };
                    self.pending_session_activation = None;
                    self.deferred_spawn_pending = false;
                    let (initial_prompt, initial_images) = self.chat_widget.take_initial_input();
                    let composer_draft = self.chat_widget.take_composer_draft();
                    let loop_state = self.chat_widget.loop_state();
                    self.shutdown_current_conversation();
                    let mut init = self.chat_widget_init(
                        tui.frame_requester(),
                        initial_prompt,
                        initial_images,
                        None,
                        false,
                        None,
                    );
                    init.prepared_agent = Some(agent);
                    self.install_active_widget(ChatWidget::new(init));
                    self.configure_new_chat_widget();
                    self.chat_widget.restore_composer_draft(composer_draft);
                    if let Some((remaining, total)) = loop_state {
                        self.chat_widget.set_loop_state(remaining, total);
                    }
                    tui.frame_requester().schedule_frame();
                    return Ok(true);
                }

                if !self.chat_widget.has_harness_session() {
                    if self.cloud_mode {
                        self.pending_session_activation = Some(PendingSessionActivation::New);
                        self.begin_agent_preparation(crate::app_event::AgentPrepareIntent::Idle);
                    } else {
                        self.deferred_spawn_pending = false;
                        let agent = self.config.active_agent.clone();
                        let name = nori_harness::get_agent_display_name(&agent);
                        self.begin_host_picker(
                            agent,
                            name,
                            host_candidate::PickerPurpose::FreshStartup,
                            None,
                        );
                    }
                    return Ok(true);
                }

                self.pending_session_activation = Some(PendingSessionActivation::New);
                self.deferred_spawn_pending = false;
                let (initial_prompt, initial_images) = self.chat_widget.take_initial_input();
                self.shutdown_current_conversation();
                let init = self.chat_widget_init(
                    tui.frame_requester(),
                    initial_prompt,
                    initial_images,
                    None,
                    true,
                    None,
                );
                self.install_active_widget(ChatWidget::new(init));
                self.configure_new_chat_widget();
                self.begin_agent_preparation(crate::app_event::AgentPrepareIntent::Idle);
                tui.frame_requester().schedule_frame();
            }
            AppEvent::SessionCloseFailed {
                generation,
                message,
            } => {
                if generation == self.chat_widget.session_generation() {
                    self.chat_widget.on_session_close_failed(message);
                } else if let Some(parked) = self.session_deck.parked_mut(generation) {
                    parked.widget.on_session_close_failed(message);
                }
            }
            AppEvent::SessionClosed { generation } => {
                return self.on_session_closed(tui, generation);
            }
            AppEvent::HostCandidatePrepared {
                generation,
                agent_name,
                display_name,
                result,
            } => {
                self.on_host_candidate_prepared(generation, agent_name, display_name, result);
                tui.frame_requester().schedule_frame();
            }
            AppEvent::HostCandidateActivated { generation, result } => {
                self.on_host_candidate_activated(tui.frame_requester(), generation, result);
                tui.frame_requester().schedule_frame();
            }
            AppEvent::AgentPrepared { generation, agent } => {
                let is_current = matches!(
                    &self.primary_agent_preparation,
                    Some(preparation) if preparation.generation == generation
                );
                if !is_current {
                    if let Ok(agent) = agent {
                        tokio::spawn(agent.shutdown());
                    }
                    return Ok(true);
                }
                let Some(primary_preparation) = self.primary_agent_preparation.as_ref() else {
                    return Ok(true);
                };
                let prepare_intent = primary_preparation.intent.clone();
                let prepared_initial_context = primary_preparation.initial_context.clone();
                self.primary_agent_preparation = None;

                match agent {
                    Ok(agent) => {
                        // Seed the deferred widget with the prepared agent
                        // capabilities so capability-gated behavior (e.g. the
                        // detach wording on quit) is right before any session
                        // exists.
                        self.chat_widget.handle_client_event(
                            crate::presentation::ClientEvent::SessionCapabilitiesChanged(
                                crate::presentation::SessionCapabilitiesView {
                                    agent: crate::presentation::AgentCapabilitiesView {
                                        http_mcp: agent.capabilities().mcp_capabilities.http,
                                        load_session: agent.capabilities().load_session,
                                        session_list: agent
                                            .capabilities()
                                            .session_capabilities
                                            .list
                                            .is_some(),
                                        session_resume: agent
                                            .capabilities()
                                            .session_capabilities
                                            .resume
                                            .is_some(),
                                        session_close: agent
                                            .capabilities()
                                            .session_capabilities
                                            .close
                                            .is_some(),
                                        session_fork: agent
                                            .capabilities()
                                            .session_capabilities
                                            .fork
                                            .is_some(),
                                    },
                                    ..Default::default()
                                },
                            ),
                        );
                        let can_resume_catalog = agent.capabilities().load_session
                            || agent.capabilities().session_capabilities.resume.is_some();
                        let sessions = match agent.catalog() {
                            nori_harness::runtime::SessionCatalog::Unsupported => None,
                            nori_harness::runtime::SessionCatalog::Listed(sessions) => {
                                Some(sessions.clone())
                            }
                        };
                        self.prepared_agent = Some(agent);
                        self.prepared_agent_initial_context = prepared_initial_context;
                        if let Some(activation) = self.pending_session_activation.take() {
                            match activation {
                                PendingSessionActivation::New => {
                                    self.app_event_tx.send(AppEvent::NewSession)
                                }
                                PendingSessionActivation::Resume {
                                    acp_session_id,
                                    title,
                                    transcript,
                                } => self.app_event_tx.send(AppEvent::ActivatePreparedResume {
                                    acp_session_id,
                                    title,
                                    transcript: transcript.map(|transcript| *transcript),
                                }),
                            }
                            tui.frame_requester().schedule_frame();
                            return Ok(true);
                        }
                        match prepare_intent {
                            crate::app_event::AgentPrepareIntent::Idle => {}
                            crate::app_event::AgentPrepareIntent::Onboarding => {
                                if let Some(event) =
                                    sessions.and_then(super::session_setup::onboarding_resume_event)
                                {
                                    self.app_event_tx.send(event);
                                } else {
                                    self.app_event_tx.send(AppEvent::NewSession);
                                }
                            }
                            crate::app_event::AgentPrepareIntent::Picker { fallback_to_spawn } => {
                                match sessions {
                                    Some(sessions) => self
                                        .chat_widget
                                        .show_acp_resume_session_picker(sessions, false),
                                    None if fallback_to_spawn => {
                                        self.app_event_tx.send(AppEvent::NewSession)
                                    }
                                    None => self
                                        .chat_widget
                                        .show_acp_resume_session_picker(Vec::new(), false),
                                }
                            }
                            crate::app_event::AgentPrepareIntent::ResumePicker => {
                                if can_resume_catalog && let Some(sessions) = sessions {
                                    self.chat_widget
                                        .show_acp_resume_session_picker(sessions, false);
                                } else {
                                    self.chat_widget.open_local_resume_session_picker();
                                }
                            }
                        }
                    }
                    Err(error) => {
                        self.prepared_agent_initial_context = None;
                        self.deferred_spawn_pending = false;
                        self.chat_widget
                            .add_error_message(format!("Couldn't prepare agent: {error}"));
                        self.chat_widget
                            .add_info_message(host_candidate::NO_SESSION_HINT.to_string(), None);
                        if !self.cloud_mode && self.candidate_agent.is_none() {
                            self.chat_widget.open_agent_recovery_popup(&error);
                        }
                    }
                }
                tui.frame_requester().schedule_frame();
            }
            AppEvent::ActivatePreparedResume {
                acp_session_id,
                title,
                transcript,
            } => {
                if self.prepared_agent.is_none() {
                    self.pending_session_activation = Some(PendingSessionActivation::Resume {
                        acp_session_id,
                        title,
                        transcript: transcript.map(Box::new),
                    });
                    self.begin_agent_preparation(crate::app_event::AgentPrepareIntent::Idle);
                    return Ok(true);
                }
                self.pending_session_activation = Some(PendingSessionActivation::Resume {
                    acp_session_id: acp_session_id.clone(),
                    title: title.clone(),
                    transcript: transcript.clone().map(Box::new),
                });
                let agent = match self.take_refreshed_prepared_agent() {
                    Ok(Some(agent)) => agent,
                    Ok(None) => return Ok(true),
                    Err(error) => {
                        self.chat_widget
                            .add_error_message(format!("Couldn't resume prepared agent: {error}"));
                        return Ok(true);
                    }
                };
                self.pending_session_activation = None;
                let (initial_prompt, initial_images) = self.chat_widget.take_initial_input();
                // A deferred resume already started its clean screen on a
                // sessionless placeholder; only a live session's history is
                // replaced here.
                let replaces_live_session = self.chat_widget.has_harness_session();
                self.shutdown_current_conversation();
                let mut init = self.chat_widget_init(
                    tui.frame_requester(),
                    initial_prompt,
                    initial_images,
                    None,
                    false,
                    None,
                );
                init.prepared_agent = Some(agent);
                if replaces_live_session {
                    self.begin_replacing_session_transcript(tui)?;
                }
                self.install_active_widget(ChatWidget::new_resumed_acp(
                    init,
                    acp_session_id,
                    title,
                    transcript,
                ));
                self.configure_new_chat_widget();
                tui.frame_requester().schedule_frame();
            }
            AppEvent::OpenAgentSessionPicker => {
                if self.refuse_at_session_cap() {
                    return Ok(true);
                }
                // The host prepares a server for the listing, except before
                // the first session starts: the startup preparation's live
                // catalog is reused below.
                if self.offer_startup_catalog() {
                    return Ok(true);
                }
                if !self.cloud_mode
                    && self.primary_agent_preparation.is_none()
                    && self.prepared_agent.is_none()
                {
                    self.begin_restore_picker();
                    return Ok(true);
                }
                if self.chat_widget.has_harness_session() {
                    self.chat_widget.open_resume_session_picker();
                    return Ok(true);
                }
                self.discard_candidate();
                self.pending_session_activation = None;
                if let Some(agent) = &self.prepared_agent {
                    let can_resume_catalog = agent.capabilities().load_session
                        || agent.capabilities().session_capabilities.resume.is_some();
                    match agent.catalog() {
                        nori_harness::runtime::SessionCatalog::Listed(sessions)
                            if can_resume_catalog =>
                        {
                            self.chat_widget
                                .show_acp_resume_session_picker(sessions.clone(), false);
                        }
                        _ => self.chat_widget.open_local_resume_session_picker(),
                    }
                } else {
                    self.begin_agent_preparation(
                        crate::app_event::AgentPrepareIntent::ResumePicker,
                    );
                }
            }
            AppEvent::BeginExit => {
                self.cancel_primary_agent_preparation();
                if let Some(agent) = self.prepared_agent.take() {
                    tokio::spawn(agent.shutdown());
                }
                self.prepared_agent_initial_context = None;
                self.discard_candidate();
                self.chat_widget.begin_exit();
            }
            AppEvent::InsertHistoryCell(cell) => {
                self.insert_active_history_cell(tui, cell);
            }
            AppEvent::OfferNotice(notice) => self.chat_widget.offer_notice(notice),
            AppEvent::NoticeDismissed(crate::nori::launch_notices::star::STAR_NOTICE_ID) => {
                if let Err(error) =
                    crate::nori::launch_notices::record_dismissal(&self.config.nori_home)
                {
                    tracing::warn!("could not update notices.json: {error:#}");
                }
            }
            AppEvent::NoticeDismissed(_) => {}
            AppEvent::OpenUrlInBrowser(url) => {
                if let Err(error) = webbrowser::open(&url) {
                    self.chat_widget.add_error_message(format!(
                        "Couldn't open a browser ({error}). Visit {url}"
                    ));
                }
            }
            AppEvent::ConsolidateAgentMessage { source, cwd } => {
                self.consolidate_active_agent_message(tui, source, cwd);
            }
            AppEvent::ResolveDelegation {
                parent,
                request_id,
                approved,
            } => {
                if self.joined.is_some() {
                    self.resolve_delegation_on_host(host, parent, request_id, approved);
                    return Ok(true);
                }
                let Some(manager) = self.session_manager.clone() else {
                    self.chat_widget
                        .add_error_message(crate::chatwidget::NEEDS_OWN_HOST_MESSAGE.to_string());
                    return Ok(true);
                };
                let tx = self.app_event_tx.clone();
                let generation = self
                    .session_facts()
                    .into_iter()
                    .find(|fact| fact.conversation_id == Some(parent))
                    .map(|fact| fact.generation);
                tokio::spawn(async move {
                    if let Err(error) = manager
                        .resolve_delegation(&parent, &request_id, approved)
                        .await
                    {
                        let tx = generation
                            .map_or_else(|| tx.clone(), |generation| tx.for_session(generation));
                        tx.send(AppEvent::InsertHistoryCell(Box::new(
                            crate::history_cell::new_error_event(format!(
                                "Delegation failed: {error}"
                            )),
                        )));
                    }
                });
            }
            AppEvent::OpenSessionList => {
                self.open_session_list();
                tui.frame_requester().schedule_frame();
            }
            AppEvent::ResumeFailedSession { generation } => {
                self.resume_failed_session(tui, generation).await?;
            }
            AppEvent::CloseSession { generation } => {
                self.close_session(generation);
                tui.frame_requester().schedule_frame();
            }
            AppEvent::RemoveSession { generation } => {
                self.remove_session(generation);
                tui.frame_requester().schedule_frame();
            }
            AppEvent::ShowSession { generation } => {
                self.show_session(generation);
                tui.frame_requester().schedule_frame();
            }
            AppEvent::SessionHistory { generation, event } => {
                match self.route_session_history(generation, *event) {
                    Some(AppEvent::InsertHistoryCell(cell)) => {
                        self.insert_active_history_cell(tui, cell);
                    }
                    Some(AppEvent::ConsolidateAgentMessage { source, cwd }) => {
                        self.consolidate_active_agent_message(tui, source, cwd);
                    }
                    Some(AppEvent::AgentConnecting { display_name }) => {
                        self.chat_widget.show_connecting_status(&display_name);
                    }
                    Some(AppEvent::AgentSpawnFailed { agent_name, error }) => {
                        self.chat_widget.on_agent_spawn_failed(&agent_name, &error);
                    }
                    Some(AppEvent::ScriptExecutionComplete { name, result }) => {
                        self.chat_widget.on_script_finished(name, result);
                    }
                    Some(_) | None => {}
                }
            }
            AppEvent::StartCommitAnimation => {
                if self
                    .commit_anim_running
                    .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                    .is_ok()
                {
                    let tx = self.app_event_tx.clone();
                    let running = self.commit_anim_running.clone();
                    thread::spawn(move || {
                        while running.load(Ordering::Relaxed) {
                            thread::sleep(Duration::from_millis(50));
                            tx.send(AppEvent::CommitTick);
                        }
                    });
                }
            }
            AppEvent::StopCommitAnimation => {
                // A parked session's stream can go idle while the session on
                // screen still streams; the shared ticker keeps running then.
                if !self.any_session_streaming() {
                    self.commit_anim_running.store(false, Ordering::Release);
                }
            }
            AppEvent::CommitTick => {
                self.tick_all_sessions();
            }
            AppEvent::SessionEvent { generation, event } => {
                self.session_previews.observe(generation, &event);
                let candidate_matches = matches!(
                    &self.candidate_agent,
                    Some(CandidateAgent::Activating { widget, .. })
                        if widget.session_generation() == generation
                );
                if candidate_matches {
                    let started = matches!(
                        &event,
                        nori_protocol::SessionEvent::Nori(
                            nori_protocol::NoriEvent::SessionStarted(_)
                        )
                    );
                    let ended_message = if let Some(CandidateAgent::Activating {
                        widget,
                        activation_error,
                        ..
                    }) = self.candidate_agent.as_mut()
                    {
                        if let nori_protocol::SessionEvent::Acp(
                            nori_protocol::AcpEvent::Response {
                                response: Err(error),
                                ..
                            },
                        ) = &event
                        {
                            self.chat_widget.hold_error_payload(error);
                        }
                        match classify_candidate_activation_event(&event, activation_error) {
                            CandidateActivationEvent::Forward => {
                                widget.handle_session_event(generation, event);
                                None
                            }
                            CandidateActivationEvent::CapturedError => None,
                            CandidateActivationEvent::Ended(message) => {
                                widget.handle_session_event(generation, event);
                                Some(message)
                            }
                        }
                    } else {
                        None
                    };

                    if started {
                        let Some(CandidateAgent::Activating {
                            agent_name,
                            display_name,
                            widget,
                            resumes,
                            purpose,
                            ..
                        }) = self.candidate_agent.take()
                        else {
                            unreachable!("candidate generation checked above")
                        };
                        if purpose.is_startup() {
                            self.startup_header_ready(tui);
                        }
                        let (initial_prompt, initial_images) =
                            self.chat_widget.take_initial_input();
                        let carried = purpose.starts_immediately().then(|| {
                            (
                                self.chat_widget.take_composer_draft(),
                                self.chat_widget.loop_state(),
                            )
                        });
                        // The startup placeholder never ran a session, so
                        // anything open on it (a picker opened while the agent
                        // started) belongs to the user, not to a session.
                        let carried_views = purpose
                            .is_startup()
                            .then(|| self.chat_widget.take_bottom_pane_views());
                        self.shutdown_current_conversation();
                        if resumes {
                            self.begin_replacing_session_transcript(tui)?;
                        }
                        self.install_active_widget(*widget);
                        self.deferred_spawn_pending = false;
                        self.new_session_return = None;
                        if let Some(views) = carried_views {
                            self.chat_widget.restore_bottom_pane_views(views);
                        }
                        if let Some((composer_draft, loop_state)) = carried {
                            self.chat_widget.restore_composer_draft(composer_draft);
                            if let Some((remaining, total)) = loop_state {
                                self.chat_widget.set_loop_state(remaining, total);
                            }
                        }
                        self.config.active_agent = agent_name.clone();
                        self.config.agent = agent_name;
                        self.configure_new_chat_widget();
                        self.chat_widget
                            .submit_launch_input(initial_prompt, initial_images);
                        self.cancel_primary_agent_preparation();
                        if let Some(agent) = self.prepared_agent.take() {
                            tokio::spawn(agent.shutdown());
                        }
                        self.prepared_agent_initial_context = None;
                        // An `--agent-command` agent exists only in this run.
                        if nori_harness::agent_command_line(&self.config.active_agent).is_none()
                            && let Err(error) = ConfigEditsBuilder::new(&self.config.nori_home)
                                .set_agent(&self.config.active_agent)
                                .apply()
                                .await
                        {
                            tracing::error!(%error, "failed to persist activated agent selection");
                        }
                        if purpose == host_candidate::PickerPurpose::Switch {
                            self.chat_widget.add_info_message(
                                format!("Started new conversation with agent: {display_name}"),
                                None,
                            );
                        } else if resumes {
                            self.chat_widget.add_info_message(
                                format!("Resuming session with {display_name}..."),
                                None,
                            );
                        }
                    } else if let Some(message) = ended_message {
                        let candidate = self.candidate_agent.take();
                        if let Some(CandidateAgent::Activating {
                            agent_name, widget, ..
                        }) = candidate
                        {
                            widget.shutdown_harness_session();
                            self.chat_widget.set_login_agent_override(Some(agent_name));
                        }
                        self.release_held_input();
                        self.chat_widget.add_error_message(message);
                    }
                } else {
                    if let nori_protocol::SessionEvent::Nori(
                        nori_protocol::NoriEvent::SessionForked(fork),
                    ) = &event
                    {
                        self.display_fork(tui, generation, fork).await?;
                    }
                    self.deliver_session_event(generation, event);
                    tui.frame_requester().schedule_frame();
                }
            }
            AppEvent::ConversationHistory(ev) => {
                self.on_conversation_history_for_backtrack(tui, ev)?;
            }
            AppEvent::ExitRequest => {
                // The exit message and held history belong in the inline scrollback.
                self.return_inline_for_exit(tui)?;
                self.cancel_primary_agent_preparation();
                if let Some(agent) = self.prepared_agent.take() {
                    agent.shutdown().await;
                }
                self.close_parked_sessions().await;
                self.prepared_agent_initial_context = None;
                self.discard_candidate();
                // Leaving a joined host ends no session, so there is no
                // session summary to print.
                if self.joined.is_some() {
                    tui.terminal.clear()?;
                    return Ok(false);
                }
                self.commit_startup_header(tui);
                // Create and insert exit message cell before exiting
                let exit_cell = self.chat_widget.create_exit_message_cell();

                // Insert the cell directly (inline the InsertHistoryCell logic to avoid recursion)
                let cell: Arc<dyn HistoryCell> = exit_cell.into();
                if let Some(Overlay::Transcript(t)) = &mut self.overlay {
                    t.insert_cell(cell.clone());
                }
                self.transcript_cells.push(cell.clone());
                let mut display = cell.display_lines(tui.terminal.last_known_screen_size.width);
                if !display.is_empty() {
                    if !cell.is_stream_continuation() {
                        if self.has_emitted_history_lines {
                            display.insert(0, Line::from(""));
                        } else {
                            self.has_emitted_history_lines = true;
                        }
                    }
                    let display = self.screen.print_or_hold(display, self.overlay.is_some());
                    if !display.is_empty() {
                        tui.insert_history_lines(display);
                    }
                }

                // Force immediate synchronous draw to flush all history lines to scrollback
                // This will temporarily show the bottom pane in the viewport
                tui.draw(
                    self.chat_widget.desired_height(tui.terminal.size()?.width),
                    |frame| {
                        self.chat_widget.render(frame.area(), frame.buffer);
                        if let Some((x, y)) = self.chat_widget.cursor_pos(frame.area()) {
                            frame.set_cursor_position((x, y));
                        }
                    },
                )?;

                // Clear the viewport to remove the bottom pane, but keep scrollback intact
                tui.terminal.clear()?;

                // Exit the application
                return Ok(false);
            }
            AppEvent::HarnessAction(action) => {
                self.chat_widget.submit_harness_action(action);
            }
            AppEvent::HistoryEntryLoaded {
                log_id,
                offset,
                entry,
            } => self
                .chat_widget
                .on_history_entry_loaded(log_id, offset, entry),
            AppEvent::UserShellRefused { generation, line } => {
                if self.chat_widget.session_generation() == generation {
                    self.chat_widget.on_user_shell_refused(line);
                } else if let Some(parked) = self.session_deck.parked_mut(generation) {
                    parked.widget.on_user_shell_refused(line);
                }
            }
            AppEvent::QueuedPromptReclaimed {
                generation,
                event_id,
                action,
                outcome,
            } => {
                if self.chat_widget.session_generation() == generation {
                    self.chat_widget
                        .on_queued_prompt_reclaimed(event_id, action, outcome);
                } else if let Some(parked) = self.session_deck.parked_mut(generation) {
                    parked
                        .widget
                        .on_queued_prompt_reclaimed(event_id, action, outcome);
                }
            }
            AppEvent::HostHistoryLanded { generation, event } => {
                if self.chat_widget.session_generation() == generation {
                    self.app_event_tx.send(*event);
                }
            }
            AppEvent::HistorySearchLoaded(entries) => {
                self.chat_widget.on_history_search_loaded(entries);
            }
            AppEvent::HistoryMetadataLoaded {
                log_id,
                entry_count,
            } => self
                .chat_widget
                .on_history_metadata_loaded(log_id, entry_count),
            AppEvent::CustomPromptsLoaded(prompts) => {
                self.chat_widget.on_custom_prompts_loaded(prompts);
            }
            AppEvent::UndoSnapshotsLoaded(snapshots) => {
                self.chat_widget.on_undo_snapshots_loaded(snapshots);
            }
            AppEvent::GoalLoaded(Some(goal)) => self.chat_widget.handle_thread_goal_updated(goal),
            AppEvent::GoalLoaded(None) => self.chat_widget.handle_thread_goal_cleared(),
            AppEvent::HostGoalLoaded {
                session_id,
                goal,
                asked,
            } => self
                .chat_widget
                .on_host_goal_loaded(&session_id, goal, asked),
            AppEvent::HostContextLoaded {
                session_id,
                result,
                asked,
            } => self
                .chat_widget
                .on_host_context_loaded(&session_id, result, asked),
            AppEvent::HarnessActionFailed(message) => self.chat_widget.add_error_message(message),
            AppEvent::DiffResult(text) => {
                // Clear the in-progress state in the bottom pane
                self.chat_widget.on_diff_complete();
                // Enter alternate screen using TUI helper and build pager lines
                let _ = tui.enter_alt_screen();
                let pager_lines: Vec<ratatui::text::Line<'static>> = if text.trim().is_empty() {
                    vec!["No changes detected.".italic().into()]
                } else {
                    text.lines().map(ansi_escape_line).collect()
                };
                self.overlay = Some(Overlay::new_static_with_lines(
                    pager_lines,
                    "D I F F".to_string(),
                ));
                tui.frame_requester().schedule_frame();
            }
            AppEvent::StartFileSearch(query) => self.start_file_search(query),
            AppEvent::HostFileSearchLanded { search, result } => {
                self.on_host_file_search_landed(search, result);
            }
            AppEvent::FileSearchResult { query, matches } => {
                self.chat_widget.apply_file_search_result(query, matches);
            }
            AppEvent::SystemInfoRefreshed(info) => {
                if !self.worktree_warning_shown
                    && let Some(warning) = &info.worktree_cleanup_warning
                {
                    let free = warning.free_percent;
                    let count = warning.worktree_count;
                    let message = format!(
                        "Low disk space: {free}% free. You have {count} git worktree(s) that may be consuming disk space. \
                         Consider running `git worktree remove <path>` to clean up unused worktrees.",
                    );
                    self.chat_widget.add_warning_message(message);
                    self.worktree_warning_shown = true;
                }
                self.chat_widget.apply_system_info_refresh(info);
            }
            AppEvent::RefreshSystemInfoForDirectory { dir, agent } => {
                self.request_system_info_refresh(dir, agent, self.chat_widget.first_prompt_text());
            }
            AppEvent::OpenApproveAllConfirmation { session_id } => {
                self.chat_widget.open_approve_all_confirmation(session_id);
            }
            AppEvent::ApplyApprovalMode(mode) => {
                self.chat_widget.apply_local_approval_mode(mode);
            }
            AppEvent::OpenWorldWritableWarningConfirmation {
                preset,
                sample_paths,
                extra_count,
                failed_scan,
            } => {
                self.chat_widget.open_world_writable_warning_confirmation(
                    preset,
                    sample_paths,
                    extra_count,
                    failed_scan,
                );
            }
            AppEvent::OpenWindowsSandboxEnablePrompt { preset } => {
                self.chat_widget.open_windows_sandbox_enable_prompt(preset);
            }
            AppEvent::EnableWindowsSandboxForAgentMode { preset } => {
                #[cfg(target_os = "windows")]
                {
                    match ConfigEditsBuilder::new(&self.config.nori_home)
                        .set_path(&["features", "enable_experimental_windows_sandbox"], true)
                        .apply()
                        .await
                    {
                        Ok(()) => {
                            codex_sandbox::set_windows_sandbox_enabled(true);
                            self.config.windows_sandbox_enabled = true;
                            self.config.forced_auto_mode_downgraded_on_windows = false;
                            self.chat_widget.clear_forced_auto_mode_downgrade();
                            if let Some((sample_paths, extra_count, failed_scan)) =
                                self.chat_widget.world_writable_warning_details()
                            {
                                self.app_event_tx.send(
                                    AppEvent::OpenWorldWritableWarningConfirmation {
                                        preset: Some(preset.clone()),
                                        sample_paths,
                                        extra_count,
                                        failed_scan,
                                    },
                                );
                            } else {
                                self.app_event_tx.send(AppEvent::ApplyApprovalPreset {
                                    approval: preset.approval,
                                    sandbox: preset.sandbox.clone(),
                                });
                                self.chat_widget.add_info_message(
                                    "Enabled experimental Windows sandbox.".to_string(),
                                    None,
                                );
                            }
                        }
                        Err(err) => {
                            tracing::error!(
                                error = %err,
                                "failed to enable Windows sandbox feature"
                            );
                            self.chat_widget.add_error_message(format!(
                                "Failed to enable the Windows sandbox feature: {err}"
                            ));
                        }
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = preset;
                }
            }
            AppEvent::ApplyApprovalPreset { approval, sandbox } => {
                #[cfg(target_os = "windows")]
                let sandbox_is_workspace_write_or_ro = matches!(
                    sandbox,
                    nori_config::SandboxPolicy::WorkspaceWrite { .. }
                        | nori_config::SandboxPolicy::ReadOnly
                );

                self.apply_approval_preset(approval, sandbox);

                // If sandbox policy becomes workspace-write or read-only, run the Windows world-writable scan.
                #[cfg(target_os = "windows")]
                {
                    // One-shot suppression if the user just confirmed continue.
                    if self.skip_world_writable_scan_once {
                        self.skip_world_writable_scan_once = false;
                        return Ok(true);
                    }

                    let should_check = codex_sandbox::get_platform_sandbox().is_some()
                        && sandbox_is_workspace_write_or_ro
                        && !self.chat_widget.world_writable_warning_hidden();
                    if should_check {
                        let cwd = self.config.cwd.clone();
                        let env_map: std::collections::HashMap<String, String> =
                            std::env::vars().collect();
                        let tx = self.app_event_tx.clone();
                        let logs_base_dir = self.config.nori_home.clone();
                        let sandbox_policy = self.config.sandbox_policy.clone();
                        Self::spawn_world_writable_scan(
                            cwd,
                            env_map,
                            logs_base_dir,
                            sandbox_policy,
                            tx,
                        );
                    }
                }
            }
            AppEvent::SkipNextWorldWritableScan => {
                self.skip_world_writable_scan_once = true;
            }
            AppEvent::OpenApiKeyPreference(preference) => {
                self.chat_widget.open_api_key_picker(preference);
            }
            AppEvent::OpenApiKeyBillingConfirmation(preference) => {
                self.chat_widget
                    .open_api_key_billing_confirmation(preference);
            }
            AppEvent::PersistApiKeyPreference {
                agent,
                prefer_api_key,
                api_billing_confirmed,
            } => {
                self.persist_api_key_preference(agent, prefer_api_key, api_billing_confirmed)
                    .await;
            }
            AppEvent::UpdateFullAccessWarningAcknowledged(ack) => {
                self.chat_widget.set_full_access_warning_acknowledged(ack);
            }
            AppEvent::UpdateWorldWritableWarningAcknowledged(ack) => {
                self.chat_widget
                    .set_world_writable_warning_acknowledged(ack);
            }
            AppEvent::PersistFullAccessWarningAcknowledged => {
                if let Err(err) = ConfigEditsBuilder::new(&self.config.nori_home)
                    .set_path(&["notice", "hide_full_access_warning"], true)
                    .apply()
                    .await
                {
                    tracing::error!(
                        error = %err,
                        "failed to persist full access warning acknowledgement"
                    );
                    self.chat_widget.add_error_message(format!(
                        "Failed to save full access confirmation preference: {err}"
                    ));
                }
            }
            AppEvent::PersistWorldWritableWarningAcknowledged => {
                if let Err(err) = ConfigEditsBuilder::new(&self.config.nori_home)
                    .set_path(&["notice", "hide_world_writable_warning"], true)
                    .apply()
                    .await
                {
                    tracing::error!(
                        error = %err,
                        "failed to persist world-writable warning acknowledgement"
                    );
                    self.chat_widget.add_error_message(format!(
                        "Failed to save Agent mode warning preference: {err}"
                    ));
                }
            }
            AppEvent::OpenApprovalsPopup => {
                self.chat_widget.open_approvals_popup();
            }
            AppEvent::FullScreenApprovalRequest(request) => {
                let ApprovalRequest {
                    title,
                    kind,
                    cwd,
                    snapshot,
                    ..
                } = request;
                let _ = tui.enter_alt_screen();

                let edit_changes = if matches!(
                    kind,
                    crate::presentation::ToolKind::Create
                        | crate::presentation::ToolKind::Edit
                        | crate::presentation::ToolKind::Delete
                        | crate::presentation::ToolKind::Move
                ) {
                    let mut changes =
                        client_tool_cell::diff_changes_from_artifacts(&snapshot.artifacts, &cwd);
                    if changes.is_empty() {
                        changes =
                            client_tool_cell::changes_from_invocation(&snapshot.invocation, &cwd);
                    }
                    if changes.is_empty() {
                        None
                    } else {
                        Some(changes)
                    }
                } else {
                    None
                };

                if let Some(changes) = edit_changes {
                    let diff_summary = DiffSummary::new(changes, cwd);
                    self.overlay = Some(Overlay::new_static_with_renderables(
                        vec![diff_summary.into()],
                        "P A T C H".to_string(),
                    ));
                } else {
                    let rel_title = client_event_format::relativize_paths_in_text(&title, &cwd);
                    let mut lines = vec![Line::from(rel_title.clone())];
                    if let Some(inv_text) =
                        client_event_format::format_invocation(&snapshot.invocation)
                    {
                        let rel_inv =
                            client_event_format::relativize_paths_in_text(&inv_text, &cwd);
                        if !client_event_format::is_invocation_redundant(&rel_inv, &rel_title) {
                            lines.push(Line::from(rel_inv));
                        }
                    }
                    for text in client_event_format::format_artifacts(&snapshot.artifacts) {
                        lines.push(Line::from(text));
                    }
                    self.overlay =
                        Some(Overlay::new_static_with_lines(lines, "T O O L".to_string()));
                }
            }
            AppEvent::PrepareAgentCandidate {
                agent_name,
                display_name,
            } => {
                self.begin_agent_candidate(agent_name, display_name);
            }
            AppEvent::CancelAgentCandidate => {
                let switching = matches!(
                    &self.candidate_agent,
                    Some(CandidateAgent::Prepared {
                        purpose: host_candidate::PickerPurpose::Switch,
                        ..
                    })
                );
                self.discard_candidate();
                self.release_held_input();
                if switching {
                    self.chat_widget
                        .add_info_message("Agent switch cancelled.".to_string(), None);
                } else {
                    self.hint_when_sessionless();
                }
            }
            AppEvent::OpenAgentRegistry { opened_from } => self.open_agent_registry(opened_from),
            AppEvent::AgentRegistryChecked { freshness } => {
                self.chat_widget
                    .update_agent_registry(&self.agent_listings(), freshness);
            }
            AppEvent::SaveAgentPicker {
                listings,
                checked,
                opened_from,
            } => {
                self.save_agent_picker(listings, checked, opened_from).await;
            }
            AppEvent::ReturnToAgentPicker => self.chat_widget.open_agent_popup(),
            AppEvent::AgentSpawnFailed { agent_name, error } => {
                tracing::warn!(
                    agent = %agent_name,
                    error = %error,
                    "Agent failed to spawn, opening agent picker"
                );

                self.chat_widget.on_agent_spawn_failed(&agent_name, &error);
            }
            AppEvent::AgentConnecting { display_name } => {
                tracing::info!(
                    display_name = %display_name,
                    "Agent connecting, showing status indicator"
                );
                self.chat_widget.show_connecting_status(&display_name);
            }
            AppEvent::OpenAcpModelPickerUnsupported => {
                self.chat_widget.open_model_unsupported_popup();
            }
            AppEvent::OpenAcpSessionConfigPicker {
                config_options,
                focus_config_id,
            } => {
                self.chat_widget
                    .open_acp_session_config_picker(config_options, focus_config_id);
            }
            AppEvent::OpenAcpSessionConfigValuePicker { option } => {
                self.chat_widget
                    .open_acp_session_config_value_picker(option);
            }
            AppEvent::OpenCustomModelInput {
                config_id,
                option_name,
            } => {
                self.chat_widget
                    .open_custom_model_input(config_id, option_name);
            }
            AppEvent::SetAcpSessionConfigOption {
                config_id,
                value,
                option_name,
                value_name,
                is_custom_model,
            } => {
                self.chat_widget.set_acp_session_config_option(
                    config_id,
                    value,
                    option_name,
                    value_name,
                    is_custom_model,
                );
            }
            AppEvent::AcpSessionConfigSetResult {
                success,
                agent,
                config_id,
                value,
                option_name,
                value_name,
                is_custom_model,
                config_options,
                error,
            } => {
                if success {
                    let saved_as_default = match self
                        .persist_default_model_selection(
                            &agent,
                            &config_id,
                            &value,
                            config_options.as_deref().unwrap_or_default(),
                        )
                        .await
                    {
                        Ok(persisted) => persisted,
                        Err(err) => {
                            tracing::error!(
                                error = %err,
                                "failed to persist default model selection"
                            );
                            false
                        }
                    };
                    self.chat_widget.add_acp_session_config_set_message(
                        &option_name,
                        &value_name,
                        saved_as_default,
                    );
                    if let Some(config_options) = config_options {
                        self.chat_widget
                            .sync_acp_session_config_snapshot(&config_options);
                    }
                } else if is_custom_model
                    && nori_harness::get_agent_config(&agent)
                        .map(|config| config.supports_model_injection())
                        .unwrap_or(false)
                {
                    // The agent rejected this model from its live picker, but we
                    // can still run it: persist it as the default and restart so
                    // it is forced through the agent's spawn-time channel.
                    if self.persist_custom_default_model(&agent, &value).await {
                        self.chat_widget.add_info_message(
                            format!(
                                "Saved '{value}' as the default model for {agent} - restarting the session to apply it."
                            ),
                            None,
                        );
                        self.app_event_tx.send(AppEvent::NewSession);
                    }
                } else {
                    if let Some(error) = error
                        .as_ref()
                        .and_then(nori_harness::agent_error::agent_error)
                    {
                        self.chat_widget.hold_error_payload(error);
                    }
                    let reason = error.map_or_else(
                        || "the agent gave no reason".to_string(),
                        |error| error.to_string(),
                    );
                    self.chat_widget.add_error_message(format!(
                        "Couldn't switch {option_name} to {value_name}: {reason}"
                    ));
                }
            }
            AppEvent::AcpSessionConfigSnapshot {
                generation,
                config_options,
            } => {
                self.chat_widget
                    .handle_acp_session_config_snapshot(generation, &config_options);
            }
            AppEvent::AcpModeConfigSnapshot { generation, mode } => {
                self.chat_widget
                    .apply_acp_mode_config_snapshot(generation, mode);
            }
            AppEvent::LoginComplete { success } => {
                self.chat_widget.handle_login_complete(success);
            }
            AppEvent::AgentSignInEnded { agent, outcome } => {
                let finished = matches!(
                    outcome,
                    crate::nori::agent_sign_in::SignInOutcome::Finished(_)
                );
                super::session_view::deliver_sign_in_outcome(
                    &mut self.chat_widget,
                    &mut self.session_deck,
                    &agent,
                    outcome,
                );
                if finished {
                    self.hint_when_sessionless();
                }
            }
            AppEvent::SetConfigVerticalFooter(enabled) => {
                self.persist_config_setting("vertical_footer", enabled)
                    .await;
            }
            AppEvent::SetConfigTerminalNotifications(enabled) => {
                self.persist_notification_setting("terminal_notifications", enabled)
                    .await;
            }
            AppEvent::SetConfigOsNotifications(enabled) => {
                self.persist_notification_setting("os_notifications", enabled)
                    .await;
            }
            AppEvent::SetConfigHotkey { action, binding } => {
                self.persist_hotkey_setting(action, binding).await;
            }
            AppEvent::OpenHotkeyPicker => {
                self.chat_widget
                    .open_hotkey_picker(self.hotkey_config.clone());
            }
            AppEvent::OpenNotifyAfterIdlePicker => {
                self.chat_widget
                    .open_notify_after_idle_picker(self.config.notify_after_idle);
            }
            AppEvent::SetConfigNotifyAfterIdle(value) => {
                self.persist_notify_after_idle_setting(value).await;
            }
            AppEvent::OpenScriptTimeoutPicker => {
                self.chat_widget
                    .open_script_timeout_picker(self.config.script_timeout.clone());
            }
            AppEvent::SetConfigScriptTimeout(value) => {
                self.persist_script_timeout_setting(value).await;
            }
            AppEvent::OpenLoopCountPicker => {
                let current = match self.loop_count_override {
                    Some(overridden) => overridden,
                    None => self.config.loop_count,
                };
                self.chat_widget.open_loop_count_picker(current);
            }
            AppEvent::SetConfigLoopCount(value) => {
                self.set_session_loop_count(value);
            }
            AppEvent::OpenVimModePicker => {
                self.chat_widget
                    .open_vim_mode_picker(self.config.vim_mode, true);
            }
            AppEvent::OpenAutoWorktreePicker => {
                self.chat_widget
                    .open_auto_worktree_picker(self.config.auto_worktree);
            }
            AppEvent::SetConfigAutoWorktree(value) => {
                self.persist_auto_worktree_setting(value).await;
            }
            AppEvent::SetConfigSkillsetPerSession(enabled) => {
                self.persist_skillset_per_session_setting(enabled).await;
            }
            AppEvent::SetConfigPinnedPlanDrawer(enabled) => {
                self.persist_pinned_plan_drawer_setting(enabled).await;
            }
            AppEvent::SetConfigThoughtsInHistory(enabled) => {
                self.persist_thoughts_in_history_setting(enabled).await;
            }
            AppEvent::SetConfigResizeReflow(enabled) => {
                self.persist_resize_reflow_setting(enabled, tui).await;
            }
            AppEvent::SetConfigAcpWireRecording(enabled) => {
                self.persist_acp_wire_recording_setting(enabled).await;
            }
            AppEvent::SetConfigCustomWorkingMessages(enabled) => {
                self.persist_custom_working_messages_setting(enabled).await;
            }
            AppEvent::OpenSkillsetPerSessionWorktreeChoice => {
                self.chat_widget.open_skillset_worktree_choice_picker();
            }
            AppEvent::OpenFooterSegmentsPicker => {
                self.chat_widget
                    .open_footer_segments_picker(&self.footer_segment_config);
            }
            AppEvent::SetConfigFooterSegment(segment, enabled) => {
                self.persist_footer_segment_setting(segment, enabled).await;
            }
            AppEvent::BrowseFiles(fm) => {
                self.browse_files(fm, tui);
            }
            AppEvent::SetConfigFileManager(value) => {
                self.persist_file_manager_setting(value).await;
            }
            AppEvent::OpenFileManagerPicker => {
                self.chat_widget
                    .open_file_manager_picker(self.config.file_manager);
            }
            AppEvent::LoopIteration {
                generation,
                prompt,
                remaining,
                total,
            } => {
                self.run_loop_iteration(tui, generation, prompt, remaining, total);
            }
            AppEvent::SetConfigVimMode {
                value,
                from_settings,
            } => {
                self.persist_vim_mode_setting(value, from_settings).await;
            }
            AppEvent::SkillsetListResult {
                names,
                error,
                install_dir,
            } => {
                self.chat_widget
                    .on_skillset_list_result(names, error, install_dir);
            }
            AppEvent::InstallSkillset { name } => {
                self.chat_widget.on_install_skillset_request(&name);
            }
            AppEvent::SwitchSkillset { name, install_dir } => {
                self.chat_widget
                    .on_switch_skillset_request(&name, &install_dir);
            }
            AppEvent::SkillsetInstallResult {
                name,
                success,
                message,
            } => {
                self.chat_widget
                    .on_skillset_install_result(&name, success, &message);
                self.on_skillset_applied(success);
            }
            AppEvent::SkillsetV2ListResult { project, result } => {
                self.chat_widget.on_skillset_v2_list_result(project, result);
            }
            AppEvent::ChangeSkillset {
                name,
                project,
                layer,
            } => {
                self.chat_widget
                    .on_change_skillset_request(name, project, layer);
            }
            AppEvent::SkillsetChangeResult {
                name,
                layer,
                result,
            } => {
                self.chat_widget
                    .on_skillset_change_result(&name, layer, result);
                // A deferred per-session spawn starts even when the change
                // failed, so a broken skillset never leaves the session
                // without an agent.
                self.on_skillset_applied(true);
            }
            AppEvent::SkillsetSwitchResult {
                name,
                success,
                message,
            } => {
                self.chat_widget
                    .on_skillset_switch_result(&name, success, &message);
                self.on_skillset_applied(success);
            }
            AppEvent::SkillsetPickerDismissed => {
                // The skillset picker was dismissed without selection. If the
                // agent spawn was deferred, spawn it now without a skillset
                // (behaves as if skillset_per_session is disabled) and activate
                // the session, matching plain local startup.
                if self.take_deferred_spawn() {
                    self.start_deferred_session();
                }
            }
            AppEvent::ExecuteScript { prompt, args } => {
                // The result belongs to the session that ran the script, even
                // if another one is on screen by the time it finishes.
                let tx = self
                    .app_event_tx
                    .for_session(self.chat_widget.session_generation());
                let timeout = self.config.script_timeout.as_duration();
                let name = prompt.name.clone();
                self.chat_widget
                    .add_info_message(format!("Running script '{name}'..."), None);
                let Some((prompt, args)) = self.chat_widget.run_script_on_host(prompt, args) else {
                    return Ok(true);
                };
                tokio::spawn(async move {
                    let result =
                        nori_harness::custom_prompts::execute_script(&prompt, &args, timeout, None)
                            .await;
                    tx.send(AppEvent::ScriptExecutionComplete {
                        name: prompt.name.clone(),
                        result,
                    });
                });
            }
            AppEvent::ScriptExecutionComplete { name, result } => {
                self.chat_widget.on_script_finished(name, result);
            }
            AppEvent::ShowViewonlySessionPicker {
                sessions,
                nori_home,
            } => {
                let params = crate::nori::viewonly_session_picker::viewonly_session_picker_params(
                    sessions,
                    nori_home,
                    self.app_event_tx.clone(),
                );
                self.chat_widget.show_selection_view(params);
            }
            AppEvent::LoadViewonlyTranscript {
                nori_home,
                project_id,
                session_id,
            } => {
                let tx = self.app_event_tx.clone();
                tokio::spawn(async move {
                    let loader = nori_harness::transcript::TranscriptLoader::new(nori_home);
                    match loader.load_transcript(&project_id, &session_id).await {
                        Ok(transcript) => {
                            let entries =
                                crate::viewonly_transcript::transcript_to_entries(&transcript);
                            tx.send(AppEvent::DisplayViewonlyTranscript { entries });
                        }
                        Err(e) => {
                            tx.send(AppEvent::InsertHistoryCell(Box::new(
                                crate::history_cell::new_error_event(format!(
                                    "Failed to load transcript: {e}"
                                )),
                            )));
                        }
                    }
                });
            }
            AppEvent::DisplayViewonlyTranscript { entries } => {
                self.display_viewonly_transcript(entries);
            }
            AppEvent::ShowResumeSessionPicker {
                sessions,
                nori_home,
                generation,
            } => {
                let params =
                    crate::nori::resume_session_picker::resume_session_component_picker_params(
                        sessions, nori_home,
                    );
                self.chat_widget
                    .show_resume_session_picker(params, generation);
            }
            AppEvent::ShowAcpResumeSessionPicker { sessions } => {
                self.chat_widget
                    .show_acp_resume_session_picker(sessions, false);
            }
            AppEvent::ResumeSessionSummaryReady {
                generation,
                session_id,
                started_at,
                first_message_preview,
                user_turn_count,
            } => {
                self.chat_widget.update_resume_session_picker_item(
                    generation,
                    &session_id,
                    &started_at,
                    first_message_preview.as_deref(),
                    user_turn_count,
                );
            }
            AppEvent::ResumeSession {
                nori_home,
                project_id,
                session_id,
            } => {
                if nori_home == self.config.nori_home && self.show_open_conversation(&session_id) {
                    return Ok(true);
                }
                if self.refuse_at_session_cap() {
                    return Ok(true);
                }
                let loader = nori_harness::transcript::TranscriptLoader::new(nori_home);
                match loader.load_transcript(&project_id, &session_id).await {
                    Ok(transcript) => {
                        let acp_session_id = transcript.meta.acp_session_id.clone();
                        if !self.cloud_mode
                            && nori_harness::auto_worktree::is_local_checkout(
                                &self.config.cwd,
                                &transcript.meta.cwd,
                            )
                        {
                            self.cancel_primary_agent_preparation();
                            if let Some(agent) = self.prepared_agent.take() {
                                tokio::spawn(agent.shutdown());
                            }
                            self.update_search_directory(transcript.meta.cwd.clone());
                        }
                        let display_name =
                            crate::nori::agent_picker::get_agent_info(&self.config.active_agent)
                                .map(|info| info.display_name)
                                .unwrap_or_else(|| self.config.active_agent.clone());

                        if self.prepared_agent.is_none() {
                            self.defer_resume_activation(
                                tui,
                                acp_session_id,
                                None,
                                Some(transcript),
                            );
                            self.chat_widget.add_info_message(
                                format!("Resuming session with {display_name}..."),
                                None,
                            );
                            tui.frame_requester().schedule_frame();
                            return Ok(true);
                        }

                        self.pending_session_activation = Some(PendingSessionActivation::Resume {
                            acp_session_id: acp_session_id.clone(),
                            title: None,
                            transcript: Some(Box::new(transcript.clone())),
                        });
                        let agent = match self.take_refreshed_prepared_agent() {
                            Ok(Some(agent)) => agent,
                            Ok(None) => return Ok(true),
                            Err(error) => {
                                self.chat_widget.add_error_message(format!(
                                    "Couldn't resume prepared agent: {error}"
                                ));
                                return Ok(true);
                            }
                        };
                        self.pending_session_activation = None;

                        let (initial_prompt, initial_images) =
                            self.chat_widget.take_initial_input();
                        self.shutdown_current_conversation();

                        let mut init = self.chat_widget_init(
                            tui.frame_requester(),
                            initial_prompt,
                            initial_images,
                            None,
                            false,
                            None,
                        );
                        init.prepared_agent = Some(agent);
                        self.begin_replacing_session_transcript(tui)?;
                        self.install_active_widget(ChatWidget::new_resumed_acp(
                            init,
                            acp_session_id,
                            None,
                            Some(transcript),
                        ));
                        self.configure_new_chat_widget();

                        self.chat_widget.add_info_message(
                            format!("Resuming session with {display_name}..."),
                            None,
                        );
                        tui.frame_requester().schedule_frame();
                    }
                    Err(e) => {
                        self.chat_widget
                            .add_error_message(format!("Failed to load session transcript: {e}"));
                    }
                }
            }
            AppEvent::ResumeAcpSession {
                acp_session_id,
                title,
            } => {
                if self.refuse_at_session_cap() {
                    return Ok(true);
                }
                if matches!(self.candidate_agent, Some(CandidateAgent::Prepared { .. })) {
                    self.activate_host_candidate(Some(host_candidate::SavedSession {
                        id: acp_session_id,
                        title,
                    }));
                    tui.frame_requester().schedule_frame();
                    return Ok(true);
                }

                self.discard_candidate();
                self.cancel_primary_agent_preparation();
                let display_name =
                    crate::nori::agent_picker::get_agent_info(&self.config.active_agent)
                        .map(|info| info.display_name)
                        .unwrap_or_else(|| self.config.active_agent.clone());
                if self.prepared_agent.is_none() {
                    self.defer_resume_activation(
                        tui,
                        Some(acp_session_id.clone()),
                        title.clone(),
                        None,
                    );
                    self.chat_widget.add_info_message(
                        reattach_info_message(
                            &acp_session_id,
                            title.as_deref(),
                            self.cloud_mode,
                            &display_name,
                        ),
                        None,
                    );
                    tui.frame_requester().schedule_frame();
                    return Ok(true);
                }
                self.pending_session_activation = Some(PendingSessionActivation::Resume {
                    acp_session_id: Some(acp_session_id.clone()),
                    title: title.clone(),
                    transcript: None,
                });
                let agent = match self.take_refreshed_prepared_agent() {
                    Ok(Some(agent)) => agent,
                    Ok(None) => return Ok(true),
                    Err(error) => {
                        self.chat_widget
                            .add_error_message(format!("Couldn't resume prepared agent: {error}"));
                        return Ok(true);
                    }
                };
                self.pending_session_activation = None;
                let (initial_prompt, initial_images) = self.chat_widget.take_initial_input();
                self.deferred_spawn_pending = false;
                self.shutdown_current_conversation();

                let mut init = self.chat_widget_init(
                    tui.frame_requester(),
                    initial_prompt,
                    initial_images,
                    None,
                    false,
                    None,
                );
                init.prepared_agent = Some(agent);
                self.begin_replacing_session_transcript(tui)?;
                self.install_active_widget(ChatWidget::new_resumed_acp(
                    init,
                    Some(acp_session_id.clone()),
                    title.clone(),
                    None,
                ));
                self.configure_new_chat_widget();

                self.chat_widget.add_info_message(
                    reattach_info_message(
                        &acp_session_id,
                        title.as_deref(),
                        self.cloud_mode,
                        &display_name,
                    ),
                    None,
                );
                tui.frame_requester().schedule_frame();
            }
            #[cfg(unix)]
            AppEvent::BrowserLaunched { ws_url, cdp_port } => {
                let prompt =
                    nori_harness::backend::browser_session::compose_agent_prompt(&ws_url, cdp_port);
                self.chat_widget.add_info_message(
                    format!("Browser launched (CDP port {cdp_port}). Notifying agent..."),
                    None,
                );
                self.chat_widget.submit_user_message_text(prompt);
            }
            AppEvent::BrowserLaunchFailed(err) => {
                self.chat_widget
                    .add_error_message(format!("Failed to launch browser: {err}"));
            }
            #[cfg(unix)]
            AppEvent::SetBrowserProfile(mode) => {
                // Persist the choice as the new default, then launch with it.
                self.persist_browser_profile_setting(mode).await;
                self.chat_widget.launch_browser_session(mode);
            }
            #[cfg(not(unix))]
            AppEvent::SetBrowserProfile(_mode) => {}
            AppEvent::OpenForkPicker => {
                self.open_fork_picker().await;
                tui.frame_requester().schedule_frame();
            }
            AppEvent::ResumeFork {
                project_id,
                session_id,
            } => {
                self.resume_fork(tui, &project_id, &session_id).await?;
                tui.frame_requester().schedule_frame();
            }
            AppEvent::BranchFromCurrent => {
                self.chat_widget
                    .submit_harness_action(crate::app_event::HarnessAction::Branch(None));
            }
            AppEvent::ForkToMessage {
                cell_index,
                prefill,
            } => {
                if self.refuse_at_session_cap() {
                    return Ok(true);
                }
                let summary =
                    crate::app_backtrack::build_fork_summary(&self.transcript_cells, cell_index);
                let fork_context = if summary.is_empty() {
                    None
                } else {
                    Some(summary)
                };

                let fork_parent = self.chat_widget.managed_conversation_id();
                self.shutdown_current_conversation();
                let init = self.chat_widget_init(
                    tui.frame_requester(),
                    None,
                    Vec::new(),
                    None,
                    true,
                    None,
                );
                self.install_active_widget(ChatWidget::new(init));
                self.configure_new_chat_widget();
                self.pending_session_activation = Some(PendingSessionActivation::New);
                self.begin_agent_preparation_with_context(
                    crate::app_event::AgentPrepareIntent::Idle,
                    super::ForkOrigin {
                        context: fork_context,
                        parent: fork_parent,
                    },
                );

                // Trim transcript to preserve history before the fork point
                let kept = cell_index.min(self.transcript_cells.len());
                self.transcript_cells.edit().truncate(kept);
                self.render_transcript_once(tui);

                if !prefill.is_empty() {
                    self.chat_widget.set_composer_text(prefill);
                }
                tui.frame_requester().schedule_frame();
            }
            AppEvent::SaveMcpServers(servers) => {
                self.persist_mcp_servers(servers).await;
            }
            AppEvent::McpOAuthLogin {
                server_name,
                server_url,
                http_headers,
                env_http_headers,
                client_id,
                client_secret_env_var,
            } => {
                self.perform_mcp_oauth_login(
                    tui,
                    server_name,
                    server_url,
                    http_headers,
                    env_http_headers,
                    client_id,
                    client_secret_env_var,
                )
                .await;
            }
            AppEvent::McpOAuthLoginCancel { server_name } => {
                tracing::info!("MCP OAuth login cancelled for {server_name}");
                self.cancel_mcp_oauth_login();
                self.chat_widget.add_info_message(
                    format!("OAuth cancelled for `{server_name}`. Press `l` in /mcp to try again."),
                    None,
                );
            }
            AppEvent::McpOAuthLoginComplete {
                server_name,
                success,
                error,
            } => {
                if success {
                    self.chat_widget.add_info_message(
                        format!(
                            "Successfully authenticated with `{server_name}`. Restart to apply."
                        ),
                        None,
                    );
                } else {
                    let msg = match error {
                        Some(err) => {
                            format!("OAuth login for `{server_name}` failed: {err}")
                        }
                        None => format!("OAuth login for `{server_name}` failed."),
                    };
                    self.chat_widget.add_error_message(msg);
                }
                self.chat_widget
                    .handle_mcp_oauth_complete(&server_name, success);
            }
            AppEvent::ComputeMcpAuthStatuses => {
                let servers = self.chat_widget.config_ref().mcp_servers.clone();
                let tx = self.app_event_tx.clone();
                tokio::spawn(async move {
                    let mut statuses = std::collections::HashMap::new();
                    for (name, config) in servers {
                        let status = match config.transport {
                            nori_config::McpServerTransportConfig::Stdio {
                                ..
                            } => codex_rmcp_client::McpAuthStatus::Unsupported,
                            nori_config::McpServerTransportConfig::StreamableHttp {
                                url,
                                bearer_token_env_var,
                                http_headers,
                                env_http_headers,
                                ..
                            } => codex_rmcp_client::determine_streamable_http_auth_status(
                                &name,
                                &url,
                                bearer_token_env_var.as_deref(),
                                http_headers,
                                env_http_headers,
                                codex_rmcp_client::OAuthCredentialsStoreMode::Auto,
                            )
                            .await
                            .unwrap_or_else(|err| {
                                tracing::warn!(
                                    "failed to determine auth status for MCP server `{name}`: {err:?}"
                                );
                                codex_rmcp_client::McpAuthStatus::Unsupported
                            }),
                        };
                        statuses.insert(name, status);
                    }
                    tx.send(AppEvent::McpAuthStatusesReady(statuses));
                });
            }
            AppEvent::McpAuthStatusesReady(statuses) => {
                self.chat_widget.update_mcp_auth_statuses(&statuses);
                tui.frame_requester().schedule_frame();
            }
        }
        Ok(true)
    }

    pub(super) async fn handle_key_event(&mut self, tui: &mut tui::Tui, key_event: KeyEvent) {
        use crate::nori::hotkey_match::matches_binding;
        use nori_config::HotkeyAction;

        // Check configurable hotkeys first (before the structural match),
        // but only when no popup/view is active — otherwise the popup should
        // capture the key (e.g. the hotkey picker in rebinding mode).
        if key_event.kind == KeyEventKind::Press
            && !self.chat_widget.view_captures_all_keys()
            && self.handle_session_hotkey(tui, &key_event)
        {
            return;
        }
        if key_event.kind == KeyEventKind::Press && !self.chat_widget.has_active_popup() {
            let transcript_binding = self.hotkey_config.binding_for(HotkeyAction::OpenTranscript);
            if matches_binding(transcript_binding, &key_event)
                || crate::key_hint::ctrl(KeyCode::Char('o')).is_press(key_event)
            {
                self.open_transcript_overlay(tui);
                return;
            }

            let editor_binding = self.hotkey_config.binding_for(HotkeyAction::OpenEditor);
            if matches_binding(editor_binding, &key_event) {
                self.open_external_editor(tui);
                return;
            }

            let plan_binding = self
                .hotkey_config
                .binding_for(HotkeyAction::TogglePlanDrawer);
            if matches_binding(plan_binding, &key_event) {
                self.chat_widget.toggle_plan_drawer();
                self.plan_drawer_mode = self.chat_widget.plan_drawer_mode();
                tui.frame_requester().schedule_frame();
                return;
            }

            let screen_binding = self.hotkey_config.binding_for(HotkeyAction::ToggleScreen);
            if matches_binding(screen_binding, &key_event) {
                self.app_event_tx.send(AppEvent::ToggleScreenMode);
                return;
            }
        }

        match key_event {
            // Esc primes/advances backtracking only in normal (not working) mode
            // with the composer focused and empty. In any other state, forward
            // Esc so the active UI (e.g. status indicator, modals, popups)
            // handles it.
            KeyEvent {
                code: KeyCode::Esc,
                kind: KeyEventKind::Press | KeyEventKind::Repeat,
                ..
            } => {
                if self.should_handle_backtrack_esc(key_event) {
                    self.handle_backtrack_esc_key(tui);
                } else {
                    self.chat_widget.handle_key_event(key_event);
                }
            }
            // Enter confirms backtrack when primed + count > 0. Otherwise pass to widget.
            KeyEvent {
                code: KeyCode::Enter,
                kind: KeyEventKind::Press,
                ..
            } if self.backtrack.primed
                && self.backtrack.nth_user_message != usize::MAX
                && self.chat_widget.composer_is_empty() =>
            {
                // Delegate to helper for clarity; preserves behavior.
                self.confirm_backtrack_from_main();
            }
            KeyEvent {
                kind: KeyEventKind::Press | KeyEventKind::Repeat,
                ..
            } => {
                // Any non-Esc key press should cancel a primed backtrack.
                // This avoids stale "Esc-primed" state after the user starts typing
                // (even if they later backspace to empty).
                if key_event.code != KeyCode::Esc && self.backtrack.primed {
                    self.reset_backtrack_state();
                }
                self.chat_widget.handle_key_event(key_event);
            }
            _ => {
                // Ignore Release key events.
            }
        };
    }

    pub(super) fn should_handle_backtrack_esc(&self, key_event: KeyEvent) -> bool {
        // Editing an earlier prompt forks the in-process session; a joined
        // host's sessions run elsewhere.
        self.joined.is_none()
            && self.chat_widget.is_normal_backtrack_mode()
            && self.chat_widget.composer_is_empty()
            && !self.chat_widget.should_handle_vim_insert_escape(key_event)
    }
}

/// Compose the info-cell message shown when resuming/reattaching to a session.
///
/// Cloud reattach wording names the selected broker session. It deliberately
/// makes no claim about replay: that depends on the facade's capabilities.
pub(super) fn reattach_info_message(
    acp_session_id: &str,
    title: Option<&str>,
    cloud_mode: bool,
    display_name: &str,
) -> String {
    if cloud_mode {
        let session_label = match title {
            Some(title) => format!("{acp_session_id} ({title})"),
            None => acp_session_id.to_string(),
        };
        format!("Reattaching to {session_label}...")
    } else {
        format!("Resuming session with {display_name}...")
    }
}

#[cfg(test)]
mod tests {
    use super::CandidateActivationEvent;
    use super::classify_candidate_activation_event;
    use super::reattach_info_message;

    #[test]
    fn cloud_reattach_info_message_snapshot() {
        insta::assert_snapshot!(
            "cloud_reattach_info_message",
            reattach_info_message("session-123", Some("Fix reconnect"), true, "Nori Cloud")
        );
    }

    #[test]
    fn candidate_activation_reports_the_explained_error_once() {
        let mut activation_error = None;
        let response = nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
            request_id: nori_protocol::acp::v1::RequestId::Str("session-new".to_string()),
            response: Err(
                nori_protocol::acp::v1::Error::new(-32010, "broker unreachable")
                    .data(serde_json::json!({"trace_id": "internal-only"})),
            ),
        });
        let explained = "Example couldn't reach its backing service: broker unreachable.";
        let ended = nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionEnded(
            nori_protocol::SessionEnded {
                reason: nori_protocol::SessionEndReason::SpawnFailed,
                message: Some(explained.to_string()),
            },
        ));

        assert_eq!(
            [&response, &ended]
                .map(|event| classify_candidate_activation_event(event, &mut activation_error)),
            [
                CandidateActivationEvent::CapturedError,
                CandidateActivationEvent::Ended(explained.to_string())
            ]
        );
    }

    #[test]
    fn candidate_activation_defers_request_failure_until_session_end() {
        let mut activation_error = None;
        let failure_message = "Connection timed out. The agent did not respond.";
        let request_failed = nori_protocol::SessionEvent::Nori(
            nori_protocol::NoriEvent::RequestFailed(nori_protocol::RequestFailure {
                request_id: None,
                message: failure_message.to_string(),
                kind: nori_protocol::RequestFailureKind::Retryable,
                error: None,
            }),
        );

        assert_eq!(
            classify_candidate_activation_event(&request_failed, &mut activation_error),
            CandidateActivationEvent::CapturedError
        );
        assert_eq!(activation_error.as_deref(), Some(failure_message));

        let ended = nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionEnded(
            nori_protocol::SessionEnded {
                reason: nori_protocol::SessionEndReason::TimedOut,
                message: Some(failure_message.to_string()),
            },
        ));
        assert_eq!(
            classify_candidate_activation_event(&ended, &mut activation_error),
            CandidateActivationEvent::Ended(failure_message.to_string())
        );
        assert_eq!(activation_error, None);
    }
}
