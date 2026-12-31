use super::*;

async fn forward_public_acp_event(
    backend_event_tx: &mpsc::Sender<BackendEvent>,
    event: nori_protocol::AcpEvent,
) -> Result<()> {
    backend_event_tx
        .send(BackendEvent::Public(SessionEvent::Acp(event)))
        .await
        .map_err(|_| anyhow::anyhow!("session event receiver closed during bootstrap"))
}

async fn forward_public_session_events(
    backend_event_tx: &mpsc::Sender<BackendEvent>,
    events: impl IntoIterator<Item = SessionEvent>,
) -> Result<()> {
    for event in events {
        backend_event_tx
            .send(BackendEvent::Public(event))
            .await
            .map_err(|_| anyhow::anyhow!("session event receiver closed during bootstrap"))?;
    }
    Ok(())
}

fn user_message_chunk(event: &nori_protocol::AcpEvent) -> Option<&acp::ContentChunk> {
    match event {
        nori_protocol::AcpEvent::Notification(acp::AgentNotification::SessionNotification(
            notification,
        )) => match &notification.update {
            acp::SessionUpdate::UserMessageChunk(chunk) => Some(chunk),
            _ => None,
        },
        _ => None,
    }
}

/// Force the persisted default model into the agent's spawn configuration via
/// its out-of-band channel (see `ModelInjection`). Best-effort: a failure is
/// logged and never blocks startup. Preparation calls this before spawning the
/// subprocess so new, loaded, and resumed sessions all use the model injected
/// into the exact connection they later activate.
pub(super) fn inject_default_model(
    agent_config: &mut crate::registry::AcpAgentConfig,
    default_model: Option<&str>,
) {
    if let Some(default_model) = default_model
        && let Err(err) = agent_config.inject_model(default_model)
    {
        warn!(%err, "failed to inject default model into agent spawn config");
    }
}

async fn forward_setup_event(
    backend_event_tx: &mpsc::Sender<BackendEvent>,
    event: crate::connection::ConnectionEvent,
    driver: &mut session_runtime_driver::SessionDriver,
    session: Option<&acp::SessionId>,
) -> Result<bool> {
    match event {
        crate::connection::ConnectionEvent::Acp(event) => {
            if let Some(session) = session {
                let _ = driver.observe_live_acp(session, &event);
            }
            let is_response = matches!(&*event, nori_protocol::AcpEvent::Response { .. });
            forward_public_acp_event(backend_event_tx, *event).await?;
            Ok(is_response)
        }
        // The public ACP notification immediately precedes this private
        // reducer projection. Reducer processing starts after setup.
        crate::connection::ConnectionEvent::SessionUpdate(_) => Ok(false),
        crate::connection::ConnectionEvent::DelegatedRequest(request) => {
            let _ = request
                .response_tx
                .send(Ok(acp::ClientResponse::RequestPermissionResponse(
                    acp::RequestPermissionResponse::new(acp::RequestPermissionOutcome::Cancelled),
                )));
            Ok(false)
        }
        crate::connection::ConnectionEvent::SessionClosed => {
            anyhow::bail!("ACP session closed during bootstrap")
        }
        crate::connection::ConnectionEvent::ChildExited {
            status,
            stderr_tail,
        } => {
            anyhow::bail!("ACP agent exited during bootstrap (status: {status:?}): {stderr_tail}")
        }
    }
}

async fn forward_setup_events_through_response(
    event_rx: &mut mpsc::Receiver<crate::connection::ConnectionEvent>,
    backend_event_tx: &mpsc::Sender<BackendEvent>,
    driver: &mut session_runtime_driver::SessionDriver,
    session: Option<&acp::SessionId>,
) -> Result<()> {
    loop {
        let event = event_rx
            .recv()
            .await
            .ok_or_else(|| anyhow::anyhow!("ACP bootstrap event stream closed"))?;
        if forward_setup_event(backend_event_tx, event, driver, session).await? {
            return Ok(());
        }
    }
}

async fn forward_available_setup_events(
    event_rx: &mut mpsc::Receiver<crate::connection::ConnectionEvent>,
    backend_event_tx: &mpsc::Sender<BackendEvent>,
    driver: &mut session_runtime_driver::SessionDriver,
    session: Option<&acp::SessionId>,
) -> Result<()> {
    while let Ok(event) = event_rx.try_recv() {
        forward_setup_event(backend_event_tx, event, driver, session).await?;
    }
    Ok(())
}

enum RelayInput {
    /// An event from the agent, or `None` once the connection is gone.
    Event(Option<crate::connection::ConnectionEvent>),
    /// How a turn ended, or `None` once no more turns can end.
    PromptResult(Option<session_reducer::InboundEvent>),
}

impl AcpBackend {
    pub(super) async fn wait_for_prompt_phase(&self) {
        let mut gate = self.prompt_phase_gate.lock().await.clone();
        let Some(gate) = gate.as_mut() else {
            return;
        };
        if !*gate.borrow() {
            let _ = gate.changed().await;
        }
    }

    /// Activate a prepared ACP connection with a new session.
    ///
    /// This will:
    /// 1. Consume the already initialized connection
    /// 2. Create a session on that connection
    /// 3. Send a synthetic `SessionConfigured` event
    /// 4. Start background tasks for control-plane forwarding, approvals, and normalized session updates
    ///
    /// # Arguments
    /// * `prepared` - The uniquely owned initialized ACP connection
    /// * `backend_event_tx` - Channel to send ACP backend events to the TUI
    ///
    /// # Returns
    /// A connected `AcpBackend` ready to receive operations.
    pub async fn spawn(
        prepared: super::prepared::PreparedAgent,
        backend_event_tx: mpsc::Sender<BackendEvent>,
    ) -> Result<Self> {
        Self::spawn_with_cancel(prepared, backend_event_tx, CancelAdmission::default()).await
    }

    pub(crate) async fn spawn_with_cancel(
        prepared: super::prepared::PreparedAgent,
        backend_event_tx: mpsc::Sender<BackendEvent>,
        cancel_admission: CancelAdmission,
    ) -> Result<Self> {
        let super::prepared::PreparedAgentParts {
            agent_config,
            connection,
            mut event_rx,
            config,
            setup_events,
        } = prepared.into_parts();
        let config = &config;
        let cwd = config.cwd.clone();

        debug!(
            "Activating prepared ACP backend for agent: {}",
            config.agent
        );
        forward_public_session_events(&backend_event_tx, setup_events).await?;

        let thread_goal_state = Arc::new(Mutex::new(thread_goal::ThreadGoalState::default()));
        let goal_mcp_connected = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let goal_mcp_http_server = Arc::new(Mutex::new(None));

        let mut mcp_servers = crate::connection::mcp::to_acp_mcp_servers(
            &config.mcp_servers,
            config.mcp_oauth_credentials_store_mode,
        );
        let nori_client_server = nori_client_mcp::register_for_session(
            &connection,
            &mut mcp_servers,
            Arc::clone(&thread_goal_state),
            backend_event_tx.clone(),
            Arc::clone(&goal_mcp_connected),
            config.delegation_context.clone(),
        )
        .await?;
        if let Some(server) = nori_client_server {
            server.commit(&goal_mcp_http_server).await;
        }
        let session_result = connection.create_session(&cwd, mcp_servers).await;
        let mut driver = session_runtime_driver::SessionDriver::new();
        let setup_forward_result = forward_setup_events_through_response(
            &mut event_rx,
            &backend_event_tx,
            &mut driver,
            session_result.as_ref().ok(),
        )
        .await;
        let session_id = match session_result {
            Ok(id) => {
                setup_forward_result?;
                id
            }
            Err(error) => {
                if let Err(forward_error) = setup_forward_result {
                    warn!(%forward_error, "failed to forward ACP new-session error response");
                }
                return Err(agent_error::explain(error, &agent_config));
            }
        };

        debug!("ACP session created: {:?}", session_id);

        // Apply default model from config if one is set for this agent
        if let Some(ref default_model) = config.default_model {
            session_defaults::apply_default_model(
                &connection,
                &session_id,
                default_model,
                agent_config.builtin_kind.is_some(),
            )
            .await;
        }
        forward_available_setup_events(
            &mut event_rx,
            &backend_event_tx,
            &mut driver,
            Some(&session_id),
        )
        .await?;

        let capabilities_update =
            nori_client_mcp::capabilities_update_for_session(&connection, &goal_mcp_connected);

        let connection = Arc::new(connection);
        let pending_approvals = Arc::new(Mutex::new(Vec::new()));
        let startup_turn = driver.external.current(&session_id).cloned();
        let session_driver = Arc::new(Mutex::new(driver));
        let (session_event_tx, mut session_event_rx) = mpsc::channel(128);
        cancel_admission.activate(&session_event_tx);
        let (prompt_result_tx, prompt_result_rx) = mpsc::channel(128);
        let use_native_notifications =
            config.os_notifications == crate::config::OsNotifications::Enabled;
        let user_notifier = Arc::new(crate::UserNotifier::new(
            config.notify.clone(),
            use_native_notifications,
        ));

        let idle_timer_abort = Arc::new(Mutex::new(None));

        // Create watch channel for dynamic approval policy updates
        let (approval_policy_tx, approval_policy_rx) = watch::channel(config.approval_policy);

        // Get history metadata
        let (history_log_id, history_entry_count) =
            crate::message_history::history_metadata(&config.nori_home).await;

        // Initialize transcript recorder (non-fatal if it fails).
        let transcript_recorder = match TranscriptRecorder::new_with_session_id(
            &config.nori_home,
            &cwd,
            Some(config.agent.clone()),
            &config.cli_version,
            Some(session_id.to_string()),
            config.conversation_id.map(|id| id.to_string()),
        )
        .await
        {
            Ok(recorder) => Some(Arc::new(recorder)),
            Err(e) => {
                warn!("Failed to initialize transcript recorder: {e}");
                None
            }
        };
        let transcript_id = transcript_recorder
            .as_ref()
            .map(|recorder| recorder.session_id().to_string());
        let transcript_path = transcript_recorder
            .as_ref()
            .map(|recorder| recorder.transcript_path().to_path_buf());
        let conversation_id = transcript_recorder
            .as_ref()
            .and_then(|recorder| ConversationId::from_string(recorder.session_id()).ok())
            .or(config.conversation_id)
            .unwrap_or_default();
        let pending_hook_context = session_context_for_connection(config, &connection);
        let goal_ext_capability =
            goal_ext::GoalExtCapability::from_initialize_meta(connection.initialize_meta());
        let backend = Self {
            connection,
            session_id: Arc::new(RwLock::new(session_id)),
            backend_event_tx: backend_event_tx.clone(),
            cwd: cwd.clone(),
            pending_approvals: Arc::clone(&pending_approvals),
            pending_prompt_submissions: Arc::new(Mutex::new(HashMap::new())),
            user_notifier: Arc::clone(&user_notifier),
            idle_timer_abort: Arc::clone(&idle_timer_abort),
            nori_home: config.nori_home.clone(),
            history_persistence: config.history_persistence,
            acp_proxy: config.acp_proxy.clone(),
            conversation_id: Arc::new(RwLock::new(conversation_id)),
            approval_policy_tx,
            pending_compact_summary: Arc::new(Mutex::new(config.initial_context.clone())),
            thread_goal_state,
            goal_mcp_connected,
            goal_mcp_http_server,
            delegation_context: config.delegation_context.clone(),
            goal_ext_capability,
            pending_hook_context: Arc::new(Mutex::new(pending_hook_context)),
            transcript_recorder: Arc::new(RwLock::new(transcript_recorder)),
            fork_points: Default::default(),
            session_event_tx: session_event_tx.clone(),
            prompt_result_tx: prompt_result_tx.clone(),
            prompt_phase_gate: Arc::new(Mutex::new(None)),
            notify_after_idle: config.notify_after_idle,
            ghost_snapshots: Arc::new(GhostSnapshotStack::new()),
            is_first_prompt: Arc::new(Mutex::new(true)),
            prompt_summary_enabled: config.prompt_summary_enabled,
            agent_config,
            agent_name: config.agent.clone(),
            cli_version: config.cli_version.clone(),
            auto_worktree: config.auto_worktree,
            auto_worktree_repo_root: config.auto_worktree_repo_root.clone(),
            hooks: Arc::new(lifecycle_hooks::LifecycleHooks::from_config(config)),
            session_driver: Arc::clone(&session_driver),
            follow_ups: Default::default(),
            user_shells: Default::default(),
            shell_context: Default::default(),
            mcp_servers: config.mcp_servers.clone(),
            mcp_oauth_credentials_store_mode: config.mcp_oauth_credentials_store_mode,
            is_shutting_down: Arc::new(AtomicBool::new(false)),
            prompt_task_abort: Arc::new(Mutex::new(None)),
            cancel_timeout_abort: Arc::new(Mutex::new(None)),
            runtime_task_abort: Arc::new(Mutex::new(None)),
            relay_task_abort: Arc::new(Mutex::new(None)),
        };

        backend
            .run_hooks(HookRun {
                event: HookEvent::SessionStart,
                env: Vec::new(),
            })
            .await;

        backend_event_tx
            .send(BackendEvent::Public(SessionEvent::Nori(
                nori_protocol::NoriEvent::CapabilitiesChanged(public_nori_capabilities(
                    capabilities_update,
                )),
            )))
            .await
            .ok();
        backend.publish_startup_auth_notice().await;
        backend_event_tx
            .send(BackendEvent::Public(nori_protocol::SessionEvent::Nori(
                nori_protocol::NoriEvent::SessionStarted(nori_protocol::SessionStarted {
                    transcript_id,
                    acp_session_id: backend.session_id().await,
                    cwd: cwd.clone(),
                    transcript_path,
                    history_log_id: i64::try_from(history_log_id).unwrap_or(i64::MAX),
                    history_entry_count: i64::try_from(history_entry_count).unwrap_or(i64::MAX),
                    config_options: backend.config_options(),
                }),
            )))
            .await
            .ok();

        if let Some(turn) = startup_turn {
            backend.publish_external_turn(turn).await;
        }

        let runtime_backend = backend.clone();
        let runtime_task = tokio::spawn(async move {
            while let Some(input) = session_event_rx.recv().await {
                runtime_backend.apply_runtime_input(input).await;
            }
        });
        *backend.runtime_task_abort.lock().await = Some(runtime_task.abort_handle());

        // Spawn reducer loop: processes all transport events and prompt
        // results through the serialized reducer/runtime pipeline.
        let relay_task = tokio::spawn(Self::run_connection_event_relay(
            backend.clone(),
            event_rx,
            prompt_result_rx,
            approval_policy_rx,
        ));
        *backend.relay_task_abort.lock().await = Some(relay_task.abort_handle());

        Ok(backend)
    }

    async fn flush_session_events(&self) {
        let (response_tx, response_rx) = oneshot::channel();
        if self
            .session_event_tx
            .send(session_runtime_driver::SessionRuntimeInput::Barrier { response_tx })
            .await
            .is_ok()
        {
            let _ = response_rx.await;
        }
    }

    /// Background task that processes transport events and prompt results
    /// through the serialized session reducer/runtime pipeline.
    pub(super) async fn run_connection_event_relay(
        backend: AcpBackend,
        mut event_rx: mpsc::Receiver<crate::connection::ConnectionEvent>,
        mut prompt_result_rx: mpsc::Receiver<session_reducer::InboundEvent>,
        approval_policy_rx: watch::Receiver<AskForApproval>,
    ) {
        let approval_policy_rx = approval_policy_rx;
        let mut relay_seq = 0_i64;
        let mut suppress_next_session_update = false;
        // The agent's events reach their channel before the result of the turn
        // they belong to reaches its own. A result is therefore held until the
        // events already waiting have been relayed.
        let mut held_result = None;
        loop {
            let input = match held_result.take() {
                Some(result) => match event_rx.try_recv() {
                    Ok(event) => {
                        held_result = Some(result);
                        RelayInput::Event(Some(event))
                    }
                    Err(_) => RelayInput::PromptResult(Some(result)),
                },
                None => tokio::select! {
                    biased;
                    event = event_rx.recv() => RelayInput::Event(event),
                    result = prompt_result_rx.recv() => match result {
                        Some(result) => {
                            held_result = Some(result);
                            continue;
                        }
                        None => RelayInput::PromptResult(None),
                    },
                },
            };
            match input {
                RelayInput::Event(maybe_event) => {
                    // Relaying stops at the end of the connection. A turn that
                    // ended just before it is still reported.
                    if matches!(
                        maybe_event,
                        Some(
                            crate::connection::ConnectionEvent::SessionClosed
                                | crate::connection::ConnectionEvent::ChildExited { .. }
                        )
                    ) && let Some(result) = held_result
                        .take()
                        .or_else(|| prompt_result_rx.try_recv().ok())
                    {
                        let _ = backend
                            .session_event_tx
                            .send(session_runtime_driver::SessionRuntimeInput::Reducer(result))
                            .await;
                    }
                    match maybe_event {
                        Some(crate::connection::ConnectionEvent::SessionUpdate(update)) => {
                            if suppress_next_session_update {
                                suppress_next_session_update = false;
                                debug!(
                                    target: "acp_event_flow",
                                    "Suppressed downstream echo of the active prompt"
                                );
                                continue;
                            }
                            backend.wait_for_prompt_phase().await;
                            backend.observe_session_update_for_goal_ext(&update).await;
                            relay_seq += 1;
                            debug!(
                                target: "acp_event_flow",
                                relay_seq,
                                relay_source = "transport_event_rx",
                                update_kind = crate::connection::session_update_kind(&update),
                                "Relaying session/update into serialized session runtime"
                            );
                            let _ = backend
                                .session_event_tx
                                .send(session_runtime_driver::SessionRuntimeInput::Reducer(
                                    session_reducer::InboundEvent::Notification(Box::new(update)),
                                ))
                                .await;
                        }
                        Some(crate::connection::ConnectionEvent::Acp(event)) => {
                            backend.wait_for_prompt_phase().await;
                            if let Some(event) = crate::user_shell::reported_event(&event) {
                                suppress_next_session_update = true;
                                backend.publish_user_shell(event).await;
                                continue;
                            }
                            suppress_next_session_update =
                                if let Some(chunk) = user_message_chunk(&event) {
                                    backend
                                        .session_driver
                                        .lock()
                                        .await
                                        .owns_active_prompt_echo(chunk)
                                } else {
                                    false
                                };
                            if !suppress_next_session_update {
                                let _ = backend
                                    .session_event_tx
                                    .send(session_runtime_driver::SessionRuntimeInput::PublicAcp(
                                        event,
                                    ))
                                    .await;
                            }
                        }
                        Some(crate::connection::ConnectionEvent::SessionClosed) => {
                            backend.flush_session_events().await;
                            let _ = backend
                                .backend_event_tx
                                .send(BackendEvent::Public(SessionEvent::Nori(
                                    nori_protocol::NoriEvent::SessionEnded(
                                        nori_protocol::SessionEnded {
                                            reason: nori_protocol::SessionEndReason::Closed,
                                            message: None,
                                        },
                                    ),
                                )))
                                .await;
                            break;
                        }
                        Some(crate::connection::ConnectionEvent::DelegatedRequest(request)) => {
                            backend.wait_for_prompt_phase().await;
                            relay_seq += 1;
                            let current_policy = *approval_policy_rx.borrow();
                            debug!(
                                target: "acp_event_flow",
                                relay_seq,
                                relay_source = "transport_event_rx",
                                request_id = %request.request_id,
                                "Relaying permission request into serialized session runtime"
                            );
                            let _ = backend
                                .session_event_tx
                                .send(
                                    session_runtime_driver::SessionRuntimeInput::PermissionRequest {
                                        pending_request: Box::new(PendingApprovalRequest {
                                            request,
                                        }),
                                        current_policy,
                                    },
                                )
                                .await;
                        }
                        Some(crate::connection::ConnectionEvent::ChildExited {
                            status,
                            stderr_tail,
                        }) => {
                            backend.wait_for_prompt_phase().await;
                            if !backend.is_shutting_down.load(Ordering::Relaxed) {
                                backend.flush_session_events().await;
                                let mut message = match status {
                                    Some(code) => format!(
                                        "Agent process exited unexpectedly (exit code {code})."
                                    ),
                                    None => "Agent process exited unexpectedly.".to_string(),
                                };
                                if !stderr_tail.is_empty() {
                                    message.push('\n');
                                    message.push_str(&stderr_tail);
                                }
                                let request_id =
                                    backend.session_driver.lock().await.active_wire_request_id();
                                let _ = backend
                                    .backend_event_tx
                                    .send(BackendEvent::Public(SessionEvent::Nori(
                                        nori_protocol::NoriEvent::RequestFailed(
                                            nori_protocol::RequestFailure {
                                                request_id,
                                                message: message.clone(),
                                                kind: nori_protocol::RequestFailureKind::Fatal,
                                                error: None,
                                            },
                                        ),
                                    )))
                                    .await;
                                let _ = backend
                                    .backend_event_tx
                                    .send(BackendEvent::Public(SessionEvent::Nori(
                                        nori_protocol::NoriEvent::SessionEnded(
                                            nori_protocol::SessionEnded {
                                                reason:
                                                    nori_protocol::SessionEndReason::ConnectionLost,
                                                message: Some(message),
                                            },
                                        ),
                                    )))
                                    .await;
                                // An in-flight prompt would wait on the dead
                                // transport forever.
                                if let Some(abort) = backend.prompt_task_abort.lock().await.take() {
                                    abort.abort();
                                }
                            }
                            break;
                        }
                        None => break,
                    }
                }
                RelayInput::PromptResult(maybe_result) => {
                    match maybe_result {
                        Some(result) => {
                            relay_seq += 1;
                            debug!(
                                target: "acp_event_flow",
                                relay_seq,
                                relay_source = "prompt_result_rx",
                                inbound_event = session_reducer::inbound_event_kind(&result),
                                "Relaying prompt result into serialized session runtime"
                            );
                            let _ = backend
                                .session_event_tx
                                .send(session_runtime_driver::SessionRuntimeInput::Reducer(result))
                                .await;
                        }
                        None => {
                            while let Some(event) = event_rx.recv().await {
                                match event {
                                    crate::connection::ConnectionEvent::Acp(event) => {
                                        if let Some(event) =
                                            crate::user_shell::reported_event(&event)
                                        {
                                            suppress_next_session_update = true;
                                            backend.publish_user_shell(event).await;
                                            continue;
                                        }
                                        suppress_next_session_update =
                                            if let Some(chunk) = user_message_chunk(&event) {
                                                backend
                                                    .session_driver
                                                    .lock()
                                                    .await
                                                    .owns_active_prompt_echo(chunk)
                                            } else {
                                                false
                                            };
                                        if !suppress_next_session_update {
                                            let _ = backend
                                                .session_event_tx
                                    .send(session_runtime_driver::SessionRuntimeInput::PublicAcp(event))
                                                .await;
                                        }
                                    }
                                    crate::connection::ConnectionEvent::SessionUpdate(update) => {
                                        if suppress_next_session_update {
                                            suppress_next_session_update = false;
                                            continue;
                                        }
                                        backend.observe_session_update_for_goal_ext(&update).await;
                                        relay_seq += 1;
                                        debug!(
                                            target: "acp_event_flow",
                                            relay_seq,
                                            relay_source = "transport_event_rx_drain",
                                            update_kind = crate::connection::session_update_kind(&update),
                                            "Draining session/update after prompt result channel closed"
                                        );
                                        let _ = backend
                                            .session_event_tx
                                            .send(session_runtime_driver::SessionRuntimeInput::Reducer(
                                                session_reducer::InboundEvent::Notification(Box::new(update)),
                                            ))
                                            .await;
                                    }
                                    crate::connection::ConnectionEvent::SessionClosed => {
                                        backend.flush_session_events().await;
                                        let _ = backend
                                            .backend_event_tx
                                            .send(BackendEvent::Public(SessionEvent::Nori(
                                                nori_protocol::NoriEvent::SessionEnded(
                                                    nori_protocol::SessionEnded {
                                                        reason:
                                                            nori_protocol::SessionEndReason::Closed,
                                                        message: None,
                                                    },
                                                ),
                                            )))
                                            .await;
                                        break;
                                    }
                                    // This drain only runs during teardown
                                    // (prompt channel closed); the exit was
                                    // either user-initiated or already
                                    // reported by the main relay arm.
                                    crate::connection::ConnectionEvent::ChildExited { .. } => {}
                                    crate::connection::ConnectionEvent::DelegatedRequest(
                                        request,
                                    ) => {
                                        relay_seq += 1;
                                        let current_policy = *approval_policy_rx.borrow();
                                        debug!(
                                            target: "acp_event_flow",
                                            relay_seq,
                                            relay_source = "transport_event_rx_drain",
                                            request_id = %request.request_id,
                                            "Draining permission request after prompt result channel closed"
                                        );
                                        let _ = backend
                                            .session_event_tx
                                            .send(
                                                session_runtime_driver::SessionRuntimeInput::PermissionRequest {
                                                    pending_request: Box::new(PendingApprovalRequest {
                                                        request,
                                                    }),
                                                    current_policy,
                                                },
                                            )
                                            .await;
                                    }
                                }
                            }
                            break;
                        }
                    }
                }
            }
        }
        backend.flush_session_events().await;
        if let Some(abort) = backend.runtime_task_abort.lock().await.take() {
            abort.abort();
        }
    }
}
