//! Active-session swapping shared by summarize-and-swap `/compact` and
//! branch-at-head `/fork`.
//!
//! Both operations replace the active ACP session with a fresh one obtained
//! from the agent (a brand-new session after compaction, or a fork of the
//! current head), re-registering the backend-owned MCP servers and
//! rebroadcasting capabilities for the new session.

use super::*;
use crate::transcript::ForkPoint;
use crate::transcript::TranscriptEntry;
use crate::transcript::load_transcript_from_path;

use crate::normalized::ClientEvent;

/// How [`AcpBackend::swap_active_session`] obtains the replacement session id.
pub(super) enum SessionSwapMode {
    /// Create a brand-new session (summarize-and-swap `/compact`).
    NewAfterCompact,
    Worktree {
        from: acp::SessionId,
        cwd: PathBuf,
    },
    /// Fork the current head into a new session (branch-at-head `/fork`).
    ForkFromHead {
        from: acp::SessionId,
    },
    Historical {
        point: Option<ForkPoint>,
        seed: Vec<TranscriptEntry>,
        summary: String,
    },
}

/// Agents can include closed sessions in session/list. Store only a digest
/// of each private id, scoped to the agent that issued it.
pub(super) fn checkpoint_marker(
    home: &std::path::Path,
    agent: &str,
    id: &acp::SessionId,
) -> PathBuf {
    use sha2::Digest;
    use sha2::Sha256;
    let digest = Sha256::digest(format!("{}\0{id}", crate::resolve_agent_slug(agent)));
    home.join("fork-checkpoints").join(format!("{digest:x}"))
}

impl AcpBackend {
    /// Replace the active ACP session with a new one, assembling MCP servers,
    /// re-registering the backend-owned `nori-client` server, committing it,
    /// swapping the active session id, and rebroadcasting capabilities.
    ///
    /// On failure the goal-MCP connected flag is rolled back and the error is
    /// returned to the caller.
    pub(super) async fn swap_active_session(
        &self,
        mode: SessionSwapMode,
    ) -> Result<acp::SessionId> {
        let cwd = self.cwd().clone();
        let mut mcp_servers = crate::connection::mcp::to_acp_mcp_servers(
            &self.mcp_servers,
            self.mcp_oauth_credentials_store_mode,
        );
        let previous_goal_mcp_connected = {
            let goal_mcp_http_server = self.goal_mcp_http_server.lock().await;
            if let Some(server) = goal_mcp_http_server.as_ref() {
                server.advertise(&mut mcp_servers);
                Some(self.goal_mcp_connected.swap(false, Ordering::Relaxed))
            } else {
                None
            }
        };
        let pending_nori_client_server = if previous_goal_mcp_connected.is_some() {
            None
        } else {
            match nori_client_mcp::register_for_session(
                &self.connection,
                &mut mcp_servers,
                Arc::clone(&self.thread_goal_state),
                self.backend_event_tx.clone(),
                Arc::clone(&self.goal_mcp_connected),
                self.delegation_context.clone(),
                &self.nori_home,
            )
            .await
            {
                Ok(server) => server,
                Err(err) => {
                    warn!("Failed to register goal MCP server during session swap: {err}");
                    None
                }
            }
        };
        let nori_client_advertised = mcp_servers.iter().any(|server| {
            matches!(
                server,
                acp::McpServer::Http(http) if http.name == "nori-client"
            )
        });

        let mut fallback = false;
        let swap_result = match &mode {
            SessionSwapMode::Historical { point, .. } => {
                let native = if let Some(point) = point {
                    match self
                        .connection
                        .fork_session_at(
                            &point.session,
                            &cwd,
                            mcp_servers.clone(),
                            point.cursor.as_deref(),
                        )
                        .await
                    {
                        Ok(id) => Some(id),
                        Err(error) => {
                            warn!(%error,"Saved fork point unavailable");
                            None
                        }
                    }
                } else {
                    None
                };
                if let Some(id) = native {
                    Ok(id)
                } else {
                    fallback = true;
                    self.connection.create_session(&cwd, mcp_servers).await
                }
            }
            SessionSwapMode::Worktree { from, cwd } => {
                let replacement = if self
                    .connection
                    .capabilities()
                    .session_capabilities
                    .fork
                    .is_some()
                {
                    let cursor = self.connection.turn_cursor(&from.to_string());
                    self.connection
                        .fork_session_at(&from.to_string(), cwd, mcp_servers, cursor.as_deref())
                        .await
                } else {
                    self.connection.create_session(cwd, mcp_servers).await
                };
                match replacement {
                    Ok(id) if id == *from => {
                        Err(anyhow::anyhow!("Agent returned the original session"))
                    }
                    Ok(id) => self.activate_worktree(cwd.clone(), &id).await.map(|()| id),
                    Err(error) => Err(error),
                }
            }
            SessionSwapMode::NewAfterCompact => {
                self.connection.create_session(&cwd, mcp_servers).await
            }
            SessionSwapMode::ForkFromHead { from } => {
                self.connection
                    .fork_session(&from.to_string(), &cwd, mcp_servers)
                    .await
            }
        };

        match swap_result {
            Ok(new_session_id) => {
                let child = match mode {
                    SessionSwapMode::NewAfterCompact | SessionSwapMode::Worktree { .. } => None,
                    SessionSwapMode::ForkFromHead { .. } => {
                        Some(self.prepare_child(&new_session_id, None).await?)
                    }
                    SessionSwapMode::Historical { seed, summary, .. } => {
                        let child = self.prepare_child(&new_session_id, Some(seed)).await?;
                        *self.pending_compact_summary.lock().await = fallback.then_some(summary);
                        Some(child)
                    }
                };
                if let Some(server) = pending_nori_client_server {
                    server.commit(&self.goal_mcp_http_server).await;
                }
                debug!("Swapped active ACP session: {:?}", new_session_id);
                // An extension-driven goal belongs to the previous ACP
                // session; its native loop cannot follow the swap. Stop
                // mirroring (and best-effort clear the old loop, while
                // `session_id` still names the old session) so the
                // nori-client loop can take the local goal back over.
                self.stop_stale_ext_goal().await;
                let previous_turn = {
                    let mut session = self.session_id.write().await;
                    let mut driver = self.session_driver.lock().await;
                    *session = new_session_id.clone();
                    driver
                        .external
                        .finish(nori_protocol::ExternalTurnState::Superseded)
                };
                if let Some(change) = previous_turn {
                    self.publish_external_turn(change).await;
                }
                if let Some((parent, recorder)) = child {
                    self.publish_child(&new_session_id, parent, recorder).await;
                    if fallback {
                        let _ = self.backend_event_tx.send(BackendEvent::Public(SessionEvent::Nori(
                            nori_protocol::NoriEvent::Notice(nori_protocol::Notice {
                                message: "Native fork unavailable at this turn. Continuing from a transcript summary. Agent state and tool details may be missing.".into(),
                            })
                        ))).await;
                    }
                }
                self.forward_client_event(ClientEvent::SessionCapabilitiesChanged(
                    nori_client_mcp::capabilities_update_for_nori_client(
                        &self.connection,
                        nori_client_advertised,
                        self.goal_mcp_connected.load(Ordering::Relaxed),
                    ),
                ))
                .await;
                Ok(new_session_id)
            }
            Err(err) => {
                if let Some(previous) = previous_goal_mcp_connected {
                    self.goal_mcp_connected.store(previous, Ordering::Relaxed);
                }
                Err(err)
            }
        }
    }

    async fn prepare_child(
        &self,
        new_id: &acp::SessionId,
        seed: Option<Vec<TranscriptEntry>>,
    ) -> Result<(String, TranscriptRecorder)> {
        let parent = self
            .transcript_recorder
            .read()
            .await
            .clone()
            .ok_or_else(|| anyhow::anyhow!("No transcript available"))?;
        let id = parent.session_id().to_owned();
        let entries = if let Some(seed) = seed {
            seed
        } else {
            parent.flush().await?;
            crate::transcript::read_seed_entries(parent.transcript_path()).await?
        };
        let recorder = TranscriptRecorder::new_forked(
            &self.nori_home,
            self.cwd(),
            Some(self.agent_name.clone()),
            &self.cli_version,
            new_id.to_string(),
            id.clone(),
            entries,
        )
        .await?;
        Ok((id, recorder))
    }

    async fn publish_child(
        &self,
        new_acp_session_id: &acp::SessionId,
        previous_conversation_id: String,
        forked: TranscriptRecorder,
    ) {
        let new_conversation_id = forked.session_id().to_string();

        // Swap the active recorder + conversation id BEFORE emitting the event
        // so the event and every later entry record into the child.
        *self.transcript_recorder.write().await = Some(Arc::new(forked));
        if let Ok(conversation_id) = ConversationId::from_string(&new_conversation_id) {
            *self.conversation_id.write().await = conversation_id;
        }

        self.backend_event_tx
            .send(BackendEvent::Public(SessionEvent::Nori(
                nori_protocol::NoriEvent::SessionForked(nori_protocol::SessionForked {
                    previous_conversation_id,
                    new_conversation_id,
                    new_acp_session_id: new_acp_session_id.clone(),
                }),
            )))
            .await
            .ok();
    }

    pub(super) async fn hide_private_session(&self, id: &acp::SessionId) -> std::io::Result<()> {
        let path = checkpoint_marker(&self.nori_home, &self.agent_name, id);
        tokio::fs::create_dir_all(self.nori_home.join("fork-checkpoints")).await?;
        tokio::fs::write(path, []).await
    }

    pub(super) async fn save_fork_point(&self, session: &acp::SessionId, request: acp::RequestId) {
        let caps = &self.connection.capabilities().session_capabilities;
        if caps.fork.is_none() {
            return;
        }
        let session = session.to_string();
        let point = if let Some(cursor) = self.connection.turn_cursor(&session) {
            ForkPoint {
                session,
                cursor: Some(cursor),
            }
        } else if caps.close.is_some() {
            let servers = crate::connection::mcp::to_acp_mcp_servers(
                &self.mcp_servers,
                self.mcp_oauth_credentials_store_mode,
            );
            let checkpoint = self
                .connection
                .checkpoint_session(&session, self.cwd(), servers);
            match tokio::time::timeout(std::time::Duration::from_secs(10), checkpoint).await {
                Ok(Ok(id)) => {
                    if self.hide_private_session(&id).await.is_err() {
                        warn!("Cannot hide private fork checkpoint from resume");
                        return;
                    }
                    ForkPoint {
                        session: id.to_string(),
                        cursor: None,
                    }
                }
                _ => {
                    warn!("Unable to save private fork checkpoint");
                    return;
                }
            }
        } else {
            return;
        };
        self.fork_points.lock().await.insert(request, point);
    }

    pub(crate) async fn branch(&self, turn: Option<usize>) -> Result<()> {
        let is_idle = matches!(
            self.session_driver.lock().await.public_phase(),
            nori_protocol::SessionPhase::Idle
        );
        if !is_idle {
            anyhow::bail!("Cannot branch during an active turn");
        }

        if let Some(turn) = turn {
            let parent = self
                .transcript_recorder
                .read()
                .await
                .clone()
                .ok_or_else(|| anyhow::anyhow!("No transcript available"))?;
            parent.flush().await?;
            let mut transcript = load_transcript_from_path(parent.transcript_path()).await?;
            let point = crate::transcript::turns::truncate_at(&mut transcript.entries, turn)?;
            let summary = transcript_to_summary(&transcript);
            let seed = crate::transcript::seed_entries(transcript);
            self.swap_active_session(SessionSwapMode::Historical {
                point,
                seed,
                summary,
            })
            .await?;
            return Ok(());
        }
        anyhow::ensure!(
            self.connection
                .capabilities()
                .session_capabilities
                .fork
                .is_some(),
            "This agent does not support branching"
        );
        let from = self.session_id.read().await.clone();
        self.swap_active_session(SessionSwapMode::ForkFromHead { from })
            .await?;
        Ok(())
    }
}
