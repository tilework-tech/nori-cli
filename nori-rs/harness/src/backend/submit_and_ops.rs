use super::*;
use crate::runtime::AgentShellRequest;
use crate::runtime::UserShellRequest;
use crate::user_shell::ShellCommand;
use crate::user_shell::Started;

impl AcpBackend {
    /// Flush the active transcript recorder to disk (write barrier). A
    /// missing recorder (transcripts disabled) flushes trivially.
    pub(crate) async fn flush_transcript(&self) -> Result<()> {
        if let Some(recorder) = self.transcript_recorder.read().await.clone() {
            recorder.flush().await?;
        }
        Ok(())
    }

    pub(crate) async fn cancel(&self) -> Result<()> {
        self.session_event_tx
            .send(session_runtime_driver::SessionRuntimeInput::Reducer(
                session_reducer::InboundEvent::CancelSubmit,
            ))
            .await
            .map_err(|_| anyhow::anyhow!("session runtime closed"))
    }

    pub(crate) async fn shutdown(&self, child_grace: std::time::Duration) -> Result<()> {
        self.teardown(true, Some(child_grace)).await;
        let _ = self
            .backend_event_tx
            .send(BackendEvent::Public(SessionEvent::Nori(
                nori_protocol::NoriEvent::SessionEnded(nori_protocol::SessionEnded {
                    reason: nori_protocol::SessionEndReason::Shutdown,
                    message: None,
                }),
            )))
            .await;
        Ok(())
    }

    pub(super) async fn teardown(
        &self,
        cancel_session: bool,
        child_grace: Option<std::time::Duration>,
    ) {
        self.is_shutting_down
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.user_shells.cancel(None);
        if let Some(abort) = self.cancel_timeout_abort.lock().await.take() {
            abort.abort();
        }
        if let Some(abort) = self.prompt_task_abort.lock().await.take() {
            abort.abort();
        }
        // A successful ACP close is drained by the relay before it stops the runtime.
        if cancel_session && let Some(abort) = self.runtime_task_abort.lock().await.take() {
            abort.abort();
        }
        if cancel_session {
            let _ = self.connection.cancel(&*self.session_id.read().await).await;
        }

        self.run_hooks(HookRun {
            event: HookEvent::SessionEnd,
            env: Vec::new(),
        })
        .await;
        if let Some(child_grace) = child_grace {
            self.connection.shutdown_with_grace(child_grace).await;
        } else {
            self.connection.shutdown().await;
        }
        if cancel_session && let Some(abort) = self.relay_task_abort.lock().await.take() {
            abort.abort();
        }
    }

    pub(crate) async fn add_history(&self, text: String) -> Result<()> {
        let conversation_id = *self.conversation_id.read().await;
        crate::message_history::append_entry(
            &text,
            &conversation_id,
            &self.nori_home,
            self.history_persistence,
        )
        .await
        .map_err(Into::into)
    }

    pub(crate) async fn history_entry(
        &self,
        log_id: i64,
        offset: i64,
    ) -> Result<Option<crate::HistoryEntry>> {
        let log_id =
            u64::try_from(log_id).map_err(|_| anyhow::anyhow!("invalid history log id"))?;
        let offset =
            usize::try_from(offset).map_err(|_| anyhow::anyhow!("invalid history offset"))?;
        let nori_home = self.nori_home.clone();
        tokio::task::spawn_blocking(move || {
            crate::message_history::lookup(log_id, offset, &nori_home)
        })
        .await
        .map_err(Into::into)
    }

    pub(crate) async fn search_history(
        &self,
        max_results: i64,
    ) -> Result<Vec<crate::HistoryEntry>> {
        let max_results = usize::try_from(max_results)
            .map_err(|_| anyhow::anyhow!("invalid history result limit"))?;
        let nori_home = self.nori_home.clone();
        tokio::task::spawn_blocking(move || {
            crate::message_history::search_entries(&nori_home, max_results)
        })
        .await
        .map_err(Into::into)
    }

    pub(crate) async fn custom_prompts(&self) -> Vec<crate::CustomPrompt> {
        crate::custom_prompts::discover_prompts_in(&commands_dir(&self.nori_home)).await
    }

    pub(crate) async fn compact(&self) -> Result<()> {
        self.handle_compact(&generate_id()).await
    }

    /// Whether the connected agent advertises a slash command with the given
    /// name in the active session runtime.
    pub(super) async fn advertises_command(&self, name: &str) -> bool {
        self.session_driver.lock().await.advertises_command(name)
    }

    pub(crate) async fn undo(&self) -> Result<()> {
        self.connection
            .cancel(&*self.session_id.read().await)
            .await
            .ok();
        crate::undo::handle_undo(
            &self.backend_event_tx,
            &generate_id(),
            self.cwd(),
            &self.ghost_snapshots,
        )
        .await;
        Ok(())
    }

    pub(crate) async fn undo_snapshots(&self) -> Vec<crate::UndoSnapshot> {
        self.ghost_snapshots.list().await
    }

    pub(crate) async fn undo_to(&self, index: i64) -> Result<()> {
        self.connection
            .cancel(&*self.session_id.read().await)
            .await
            .ok();
        crate::undo::handle_undo_to(
            &self.backend_event_tx,
            &generate_id(),
            self.cwd(),
            &self.ghost_snapshots,
            index,
        )
        .await;
        Ok(())
    }

    pub(crate) async fn cancel_user_shell(&self, operation_id: Option<String>) -> Result<()> {
        self.user_shells.cancel(operation_id.as_deref());
        Ok(())
    }

    /// Asks the agent's side to run or stop a `!` command there.
    pub(crate) async fn agent_shell(&self, request: AgentShellRequest) -> Result<()> {
        let session_id = self.session_id.read().await.to_string();
        let (method, params) = match request {
            AgentShellRequest::Run(UserShellRequest {
                command,
                operation_id,
                private,
            }) => (
                nori_protocol::SHELL_METHOD,
                serde_json::to_value(nori_protocol::ShellParams {
                    session_id,
                    command,
                    // Named here, so a request that a broken connection
                    // delivers twice still runs once.
                    operation_id: Some(operation_id.unwrap_or_else(generate_id)),
                    private,
                })?,
            ),
            AgentShellRequest::Cancel { operation_id } => (
                nori_protocol::SHELL_CANCEL_METHOD,
                serde_json::to_value(nori_protocol::ShellCancelParams {
                    session_id,
                    operation_id: Some(operation_id),
                })?,
            ),
        };
        self.connection
            .send_ext_request(method, params)
            .await
            .map(|_| ())
    }

    pub(crate) async fn run_user_shell(&self, request: UserShellRequest) -> Result<()> {
        let UserShellRequest {
            command,
            operation_id,
            private,
        } = request;
        let started = self.user_shells.start(ShellCommand {
            operation_id: operation_id.unwrap_or_else(generate_id),
            command,
            cwd: self.cwd().clone(),
            private,
            environment: None,
        })?;
        let Started::Running {
            started,
            mut events,
        } = started
        else {
            return Ok(());
        };
        // Holds no backend, so a session that ends takes its commands along.
        let context = Arc::clone(&self.shell_context);
        let backend_event_tx = self.backend_event_tx.clone();
        tokio::spawn(async move {
            let mut next = Some(started);
            while let Some(event) = next {
                context
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .observe(&event);
                let _ = backend_event_tx
                    .send(BackendEvent::Public(SessionEvent::Nori(
                        nori_protocol::NoriEvent::UserShell(event),
                    )))
                    .await;
                next = events.recv().await;
            }
        });
        Ok(())
    }

    pub(super) fn shell_context(
        &self,
    ) -> std::sync::MutexGuard<'_, crate::user_shell::agent_context::AgentContext> {
        self.shell_context
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) async fn publish_user_shell(&self, event: nori_protocol::UserShellEvent) {
        let _ = self
            .backend_event_tx
            .send(BackendEvent::Public(SessionEvent::Nori(
                nori_protocol::NoriEvent::UserShell(event),
            )))
            .await;
    }

    pub(crate) fn set_approval_policy(&self, policy: nori_config::AskForApproval) {
        let _ = self.approval_policy_tx.send(policy);
    }

    pub(crate) async fn respond_to_agent(
        &self,
        request_id: acp::RequestId,
        response: Result<acp::ClientResponse, acp::Error>,
    ) -> Result<()> {
        let mut pending = self.pending_approvals.lock().await;
        let Some(index) = pending
            .iter()
            .position(|pending| pending.request.request_id == request_id)
        else {
            anyhow::bail!("no delegated ACP request is pending for {request_id}");
        };
        let pending = pending.remove(index);
        pending
            .request
            .response_tx
            .send(response)
            .map_err(|_| anyhow::anyhow!("ACP request responder closed"))
    }

    pub(crate) async fn submit_prompt(
        &self,
        content: Vec<acp::ContentBlock>,
        mut prompt_meta: Option<acp::Meta>,
        admission: PromptAdmission,
        response_tx: oneshot::Sender<Result<acp::RequestId>>,
    ) {
        if let Some(meta) = &mut prompt_meta {
            meta.remove(crate::follow_up::SENDER_META);
        }
        let has_content = content.iter().any(|block| match block {
            acp::ContentBlock::Text(text) => !text.text.is_empty(),
            _ => true,
        });
        if !has_content {
            let _ = response_tx.send(Err(anyhow::anyhow!("prompt content is empty")));
            return;
        }

        if admission == PromptAdmission::RejectIfBusy {
            let (barrier_tx, barrier_rx) = oneshot::channel();
            if self
                .session_event_tx
                .send(session_runtime_driver::SessionRuntimeInput::Barrier {
                    response_tx: barrier_tx,
                })
                .await
                .is_err()
                || barrier_rx.await.is_err()
            {
                let _ = response_tx.send(Err(anyhow::anyhow!(
                    "ACP session runtime closed before prompt admission"
                )));
                return;
            }
            if self.session_driver.lock().await.prompt_is_busy() {
                let _ = response_tx.send(Err(PromptBusy.into()));
                return;
            }
        }

        let id = generate_id();
        self.pending_prompt_submissions
            .lock()
            .await
            .insert(id.clone(), response_tx);
        if let Err(error) = self
            .handle_prompt(content, &id, prompt_meta, admission)
            .await
            && let Some(response_tx) = self.pending_prompt_submissions.lock().await.remove(&id)
        {
            let _ = response_tx.send(Err(error));
        }
    }

    /// Handle the /compact operation.
    ///
    /// If the agent advertises a native `compact` slash command, forward
    /// `/compact` as an ordinary in-session turn: the agent compacts its own
    /// context with no session swap and no summary re-injection.
    ///
    /// Otherwise fall back to summarize-and-swap: send a summarization prompt,
    /// capture the agent's summary into `pending_compact_summary` (prepended to
    /// the next prompt), create a fresh session, and swap to it.
    pub(super) async fn handle_compact(&self, id: &str) -> Result<()> {
        use crate::compact::SUMMARIZATION_PROMPT;

        // If the agent advertises a native `compact` command, forward `/compact`
        // as an ordinary in-session turn instead of summarize-and-swap.
        if self.advertises_command("compact").await {
            let _ = self
                .session_event_tx
                .send(session_runtime_driver::SessionRuntimeInput::Reducer(
                    session_reducer::InboundEvent::PromptSubmit(
                        crate::normalized::session_runtime::QueuedPrompt {
                            target_session: None,
                            event_id: id.to_string(),
                            kind:
                                crate::normalized::session_runtime::QueuedPromptKind::NativeCompact,
                            text: "/compact".to_string(),
                            prompt_meta: None,
                            original_content: Vec::new(),
                            content: vec![acp::ContentBlock::Text(acp::TextContent::new(
                                "/compact",
                            ))],
                            display_text: None,
                            shell_output: None,
                            reclaim: None,
                        },
                    ),
                ))
                .await;
            return Ok(());
        }

        let _ = self
            .session_event_tx
            .send(session_runtime_driver::SessionRuntimeInput::Reducer(
                session_reducer::InboundEvent::PromptSubmit(
                    crate::normalized::session_runtime::QueuedPrompt {
                        target_session: None,
                        event_id: id.to_string(),
                        kind: crate::normalized::session_runtime::QueuedPromptKind::Compact,
                        text: SUMMARIZATION_PROMPT.to_string(),
                        prompt_meta: None,
                        original_content: Vec::new(),
                        content: vec![acp::ContentBlock::Text(acp::TextContent::new(
                            SUMMARIZATION_PROMPT,
                        ))],
                        display_text: None,
                        shell_output: None,
                        reclaim: None,
                    },
                ),
            ))
            .await;

        Ok(())
    }

    /// Get the current ACP session config snapshot from the connection.
    pub fn config_options(&self) -> Vec<acp::SessionConfigOption> {
        self.connection.config_options()
    }

    /// Get the current session ID.
    ///
    /// Note: This clones the session ID since it may be replaced during /compact.
    pub async fn session_id(&self) -> acp::SessionId {
        self.session_id.read().await.clone()
    }

    /// Get a reference to the underlying ACP connection.
    ///
    /// This provides access to low-level ACP operations like session controls.
    pub fn connection(&self) -> &Arc<AcpConnection> {
        &self.connection
    }

    /// Set an ACP session config option for the current session.
    pub async fn set_config_option(
        &self,
        config_id: impl Into<acp::SessionConfigId>,
        value: impl Into<acp::SessionConfigValueId>,
    ) -> Result<()> {
        let session_id = self.session_id.read().await;
        self.connection
            .set_config_option(&session_id, config_id, value)
            .await
    }
}
