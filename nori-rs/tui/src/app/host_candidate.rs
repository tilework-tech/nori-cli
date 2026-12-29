//! `/agent` on the host this terminal owns. The host prepares the chosen ACP
//! agent server for this connection, lists that server's saved sessions, and
//! starts the picked row as a host conversation. The current session stays in
//! front until the host answers with the new conversation's live ID; the
//! widget then follows that conversation through the host's journal, which
//! still holds any history the server replayed before the answer.

use std::path::PathBuf;

use super::*;
use crate::host_client::HostCall;

pub(super) const NO_SESSION_HINT: &str =
    "No session is active - /resume retries the picker, /new starts a fresh session.";

/// Live events the widget may fall behind by before its subscription lags.
const ACTIVATION_REPLAY_CAPACITY: i32 = 4096;

/// A prepared agent server on the host, owned by this terminal's connection
/// until activated or discarded.
#[derive(Debug)]
pub(crate) struct HostSelection {
    id: String,
    cwd: PathBuf,
}

/// Why the host is preparing a server for this terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerPurpose {
    /// `/agent`: move to another ACP agent server.
    Switch,
    /// `/resume` or the picker after the last `/close`: restore one of the
    /// current agent's saved sessions or start a new one.
    Restore,
    /// `/new`: start a session on the current agent without a picker.
    New,
    /// Local launch may honor a saved session explicitly marked by the agent.
    Startup,
    /// Explicit fresh start with no active session, including /new during launch.
    FreshStartup,
}

impl PickerPurpose {
    pub(super) fn is_startup(self) -> bool {
        matches!(self, Self::Startup | Self::FreshStartup)
    }

    /// Starts a session at once instead of offering saved ones; its
    /// composer draft and loop state move to that session.
    pub(super) fn starts_immediately(self) -> bool {
        self == Self::New || self.is_startup()
    }
}

/// The saved session a switch restores, with the title its row showed.
#[derive(Debug)]
pub(crate) struct SavedSession {
    pub(crate) id: String,
    pub(crate) title: Option<String>,
}

/// A prepared server with its saved sessions, as the host listed them.
#[derive(Debug)]
pub(crate) struct PreparedCatalog {
    selection: HostSelection,
    sessions: Vec<nori_protocol::acp::v1::SessionInfo>,
    /// The server can list saved sessions and load or resume one.
    can_restore: bool,
    /// Live-only resume cannot replay the transcript.
    can_load: bool,
}

impl PreparedCatalog {
    fn startup_session(&self) -> Option<SavedSession> {
        if !self.can_load {
            return None;
        }
        let mut marked = self.sessions.iter().filter(|session| {
            session.cwd == self.selection.cwd
                && session
                    .meta
                    .as_ref()
                    .and_then(|meta| meta.get("nori/resumeOnStart"))
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
        });
        let session = marked.next()?;
        let id = session.session_id.to_string();
        if marked.next().is_some() || id.trim().is_empty() {
            return None;
        }
        Some(SavedSession {
            id,
            title: session.title.clone().filter(|title| !title.is_empty()),
        })
    }
}

fn host_message(error: anyhow::Error) -> String {
    format!("{error:#}")
}

impl App {
    /// Start preparing a switch candidate on the host. Replacing the candidate
    /// releases any older one without touching the active session.
    pub(crate) fn begin_agent_candidate(&mut self, agent_name: String, display_name: String) {
        if self.chat_widget.has_harness_session() && self.refuse_at_session_cap() {
            return;
        }
        self.chat_widget
            .set_login_agent_override(Some(agent_name.clone()));
        self.begin_host_picker(agent_name, display_name, PickerPurpose::Switch, None);
    }

    /// Offer the current agent's saved sessions from a server the host
    /// prepares for this terminal.
    pub(crate) fn begin_restore_picker(&mut self) {
        let agent_name = self.config.active_agent.clone();
        let display_name = nori_harness::get_agent_display_name(&agent_name);
        self.chat_widget
            .add_info_message(format!("Listing {display_name} sessions…"), None);
        self.begin_host_picker(agent_name, display_name, PickerPurpose::Restore, None);
    }

    /// Start the terminal's session on a server the host prepares, with no
    /// session on screen. Input typed meanwhile waits for it.
    pub(crate) fn begin_host_startup(&mut self) {
        // This is the session a deferred spawn would have started.
        self.deferred_spawn_pending = false;
        let agent_name = self.config.active_agent.clone();
        let display_name = nori_harness::get_agent_display_name(&agent_name);
        self.begin_host_picker(agent_name, display_name, PickerPurpose::Startup, None);
    }

    /// An explicit /new wins even after the host started loading history.
    /// Reuse the preparation only while it still has no selected session.
    pub(super) fn override_startup_replay(&mut self, same_folder: bool) {
        match &mut self.candidate_agent {
            Some(CandidateAgent::Preparing { purpose, .. })
                if purpose.is_startup() && same_folder =>
            {
                *purpose = PickerPurpose::FreshStartup;
            }
            Some(
                CandidateAgent::Preparing {
                    purpose: PickerPurpose::Startup,
                    ..
                }
                | CandidateAgent::Requested {
                    purpose: PickerPurpose::Startup,
                    saved: Some(_),
                    ..
                }
                | CandidateAgent::Activating {
                    purpose: PickerPurpose::Startup,
                    resumes: true,
                    ..
                },
            ) => {
                self.discard_candidate();
            }
            _ => {}
        }
    }

    /// Whether a prompt or `/new` with no live session waits for the session
    /// the host is starting, instead of starting another: always for the
    /// terminal's own startup session, and for a typed prompt while any
    /// other candidate is on its way.
    pub(crate) fn host_start_holds_input(&self) -> bool {
        if self.chat_widget.has_harness_session() {
            return false;
        }
        let purpose = match &self.candidate_agent {
            Some(
                CandidateAgent::Preparing { purpose, .. }
                | CandidateAgent::Requested { purpose, .. }
                | CandidateAgent::Activating { purpose, .. },
            ) => *purpose,
            // A picker is open; a prompt typed past it starts afresh.
            Some(CandidateAgent::Prepared { .. }) | None => return false,
        };
        purpose.is_startup() || self.chat_widget.holds_initial_input()
    }

    /// A start that held input failed or was dismissed with no session
    /// open: return the held text to the composer, unsent.
    pub(super) fn release_held_input(&mut self) {
        if self.chat_widget.has_harness_session() {
            return;
        }
        self.chat_widget.reclaim_initial_input();
    }

    /// `/resume` while the host still prepares the terminal's first server:
    /// offer that server's saved sessions instead of starting one on it.
    pub(super) fn offer_startup_catalog(&mut self) -> bool {
        let Some(CandidateAgent::Preparing { purpose, .. }) = &mut self.candidate_agent else {
            return false;
        };
        if !purpose.is_startup() {
            return false;
        }
        *purpose = PickerPurpose::Restore;
        let display_name = nori_harness::get_agent_display_name(&self.config.active_agent);
        self.chat_widget
            .add_info_message(format!("Listing {display_name} sessions…"), None);
        true
    }

    /// Start a session beside the current one on a server the host prepares
    /// in the foreground session's folder.
    pub(crate) fn begin_host_new_session(&mut self) {
        let agent_name = self.config.active_agent.clone();
        let display_name = nori_harness::get_agent_display_name(&agent_name);
        self.begin_host_picker(agent_name, display_name, PickerPurpose::New, None);
    }

    /// Prepare `agent_name` on the host in `folder`, or without one in the
    /// folder of the session on screen.
    pub(super) fn begin_host_picker(
        &mut self,
        agent_name: String,
        display_name: String,
        purpose: PickerPurpose,
        folder: Option<PathBuf>,
    ) {
        self.discard_candidate();
        let generation = crate::chatwidget::agent::next_session_generation();
        let cwd = folder.unwrap_or_else(|| self.chat_widget.config_ref().cwd.clone());
        let cwd = nori_harness::managed_launch::session_folder(&cwd).unwrap_or(cwd);
        // One slot per host: a newer picker replaces both this config and
        // the candidate that would have used it.
        let mut live = self.config_for_agent(&agent_name);
        live.cwd.clone_from(&cwd);
        if let Some(foreground_config) = &self.foreground_config {
            foreground_config.set(live);
        }
        let tx = self.app_event_tx.clone();
        let prepared_agent_name = agent_name.clone();
        let (wanted, mut abandoned) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            // The owned host runs in this process, so it finds the download. The
            // host has one prepared server per terminal, so a download that ends
            // after the person moved on must not ask for another.
            let downloaded = tokio::select! {
                biased;
                _ = &mut abandoned => return,
                downloaded = super::session_setup::download_agent(&tx, &agent_name) => downloaded,
            };
            let result = match downloaded {
                Ok(()) => prepare_and_list(&tx, agent_name.clone(), cwd).await,
                Err(error) => Err(error),
            };
            tx.send(AppEvent::HostCandidatePrepared {
                generation,
                agent_name,
                display_name,
                result,
            });
        });
        self.candidate_agent = Some(CandidateAgent::Preparing {
            generation,
            agent_name: prepared_agent_name,
            purpose,
            _wanted: wanted,
        });
    }

    pub(super) fn on_host_candidate_prepared(
        &mut self,
        generation: crate::app_event::SessionGeneration,
        agent_name: String,
        display_name: String,
        result: Result<PreparedCatalog, String>,
    ) {
        let purpose = match &self.candidate_agent {
            Some(CandidateAgent::Preparing {
                generation: current,
                agent_name: current_agent,
                purpose,
                ..
            }) if *current == generation && *current_agent == agent_name => *purpose,
            _ => {
                if let Ok(PreparedCatalog { selection, .. }) = result {
                    self.discard_selection(selection);
                }
                return;
            }
        };
        self.candidate_agent = None;
        match result {
            Ok(PreparedCatalog {
                selection,
                can_restore: false,
                ..
            }) if purpose == PickerPurpose::Restore => {
                self.discard_selection(selection);
                self.chat_widget.open_local_resume_session_picker();
            }
            Ok(catalog) => {
                let saved = if purpose == PickerPurpose::Startup {
                    catalog.startup_session()
                } else {
                    None
                };
                let PreparedCatalog {
                    selection,
                    sessions,
                    ..
                } = catalog;
                self.candidate_agent = Some(CandidateAgent::Prepared {
                    agent_name,
                    display_name,
                    selection,
                    purpose,
                });
                if purpose.starts_immediately() {
                    self.activate_host_candidate(saved);
                } else {
                    self.chat_widget
                        .show_acp_resume_session_picker(sessions, true);
                }
            }
            Err(error) => {
                if purpose == PickerPurpose::Switch {
                    self.chat_widget.set_login_agent_override(Some(agent_name));
                }
                self.return_from_refused_new();
                self.release_held_input();
                self.chat_widget
                    .add_error_message(format!("Couldn't prepare {display_name}: {error}"));
                self.hint_when_sessionless();
                if purpose.is_startup() {
                    self.chat_widget.open_agent_recovery_popup(&error);
                }
            }
        }
    }

    /// Ask the host to start the prepared server's new or saved session. The
    /// candidate waits for the live ID; a reply after the person moved on
    /// closes the conversation it started.
    pub(super) fn activate_host_candidate(&mut self, saved: Option<SavedSession>) {
        let Some(CandidateAgent::Prepared {
            agent_name,
            display_name,
            selection,
            purpose,
        }) = self.candidate_agent.take()
        else {
            return;
        };
        let generation = crate::chatwidget::agent::next_session_generation();
        let tx = self.app_event_tx.clone();
        let reply = tx.host_receipt(HostCall::ActivatePrepared {
            selection: selection.id.clone(),
            cwd: selection.cwd.clone(),
            saved_session_id: saved.as_ref().map(|saved| saved.id.clone()),
        });
        tokio::spawn(async move {
            let result = match reply.await {
                Ok(reply) => reply["sessionId"]
                    .as_str()
                    .and_then(|id| nori_harness::ConversationId::from_string(id).ok())
                    .ok_or_else(|| "the host did not name the new session".to_string()),
                Err(error) => {
                    // The host may have refused before consuming the
                    // selection; a consumed one answers not-found.
                    drop(tx.host_receipt(HostCall::DiscardPrepared {
                        selection: selection.id,
                    }));
                    Err(host_message(error))
                }
            };
            tx.send(AppEvent::HostCandidateActivated { generation, result });
        });
        self.candidate_agent = Some(CandidateAgent::Requested {
            generation,
            agent_name,
            display_name,
            saved,
            purpose,
        });
    }

    pub(super) fn on_host_candidate_activated(
        &mut self,
        frame_requester: crate::tui::FrameRequester,
        generation: crate::app_event::SessionGeneration,
        result: Result<nori_harness::ConversationId, String>,
    ) {
        let is_current = matches!(
            &self.candidate_agent,
            Some(CandidateAgent::Requested { generation: current, .. }) if *current == generation
        );
        if !is_current {
            if let Ok(id) = result {
                drop(self.app_event_tx.host_receipt(HostCall::Close {
                    session_id: id.to_string(),
                }));
            }
            return;
        }
        let Some(CandidateAgent::Requested {
            agent_name,
            display_name,
            saved,
            purpose,
            ..
        }) = self.candidate_agent.take()
        else {
            return;
        };
        let id = match result {
            Ok(id) => id,
            Err(error) => {
                if purpose == PickerPurpose::Switch {
                    self.chat_widget.set_login_agent_override(Some(agent_name));
                }
                self.return_from_refused_new();
                self.release_held_input();
                self.chat_widget
                    .add_error_message(format!("Couldn't activate {display_name}: {error}"));
                return;
            }
        };
        let subscription = match self.session_manager.as_ref().map_or_else(
            || Err(crate::chatwidget::NEEDS_OWN_HOST_MESSAGE.to_string()),
            |manager| {
                manager
                    .subscribe_following(id, ACTIVATION_REPLAY_CAPACITY)
                    .map_err(|error| format!("Couldn't show {display_name}: {error}"))
            },
        ) {
            Ok(subscription) => subscription,
            Err(message) => {
                drop(self.app_event_tx.host_receipt(HostCall::Close {
                    session_id: id.to_string(),
                }));
                self.return_from_refused_new();
                self.release_held_input();
                self.chat_widget.add_error_message(message);
                return;
            }
        };
        let mut config = self.config_for_agent(&agent_name);
        // The session works where the host started it, which `/new DIR`
        // or a restored session may put outside the launch folder.
        if let Some(record) = self
            .session_manager
            .as_ref()
            .and_then(|manager| manager.get(&id))
        {
            config.cwd = record.cwd;
        }
        let mut init = self.chat_widget_init(
            frame_requester,
            None,
            Vec::new(),
            Some(config.active_agent.clone()),
            true,
            None,
        );
        init.config = config;
        let resumes = saved.is_some();
        let mut widget = ChatWidget::from_host_activation(
            init,
            id,
            self.session_manager
                .as_ref()
                .and_then(|manager| manager.handle(&id)),
            subscription,
            saved.map(|saved| (saved.id, saved.title)),
        );
        if std::mem::take(&mut self.welcome_card_written) {
            // The terminal wrote its welcome card at launch; the session
            // announces the options its agent resolved on their own line.
            widget.suppress_welcome_card();
        }
        self.candidate_agent = Some(CandidateAgent::Activating {
            agent_name,
            display_name,
            widget: Box::new(widget),
            activation_error: None,
            resumes,
            purpose,
        });
    }

    /// After the last `/close`, say how to get a session back.
    pub(super) fn hint_when_sessionless(&mut self) {
        if !self.chat_widget.has_harness_session() {
            self.chat_widget
                .add_info_message(NO_SESSION_HINT.to_string(), None);
        }
    }

    /// `/new` moves the screen to a blank session at once, so anything typed
    /// waits for the requested session instead of reaching the current one,
    /// which keeps running parked.
    pub(super) fn show_pending_new_session(&mut self, frame_requester: crate::tui::FrameRequester) {
        let previous = self.chat_widget.session_generation();
        let draft = self.chat_widget.take_composer_draft();
        let loop_state = self.chat_widget.loop_state();
        self.shutdown_current_conversation();
        let init = self.chat_widget_init(frame_requester, None, Vec::new(), None, true, None);
        self.install_active_widget(ChatWidget::new(init));
        self.configure_new_chat_widget();
        self.chat_widget.restore_composer_draft(draft);
        if let Some((remaining, total)) = loop_state {
            self.chat_widget.set_loop_state(remaining, total);
        }
        self.new_session_return = Some(previous);
    }

    /// The host refused `/new`: bring the previous session back and leave
    /// what the person typed meanwhile in its composer, unsent.
    fn return_from_refused_new(&mut self) {
        let Some(previous) = self.new_session_return.take() else {
            return;
        };
        let (held, _images) = self.chat_widget.take_initial_input();
        let draft = self.chat_widget.take_composer_draft();
        self.show_session(previous);
        match held {
            Some(text) => self.chat_widget.set_composer_text(text),
            None => self.chat_widget.restore_composer_draft(draft),
        }
    }

    pub(super) fn discard_selection(&self, selection: HostSelection) {
        drop(self.app_event_tx.host_receipt(HostCall::DiscardPrepared {
            selection: selection.id,
        }));
    }
}

async fn prepare_and_list(
    tx: &AppEventSender,
    agent: String,
    cwd: PathBuf,
) -> Result<PreparedCatalog, String> {
    let prepared = tx
        .host_receipt(HostCall::PrepareAgent { agent, cwd })
        .await
        .map_err(host_message)?;
    let nori_protocol::PrepareAgentResult { id, cwd, .. } =
        serde_json::from_value(prepared).map_err(|error| error.to_string())?;
    let listed = tx
        .host_receipt(HostCall::ListPrepared {
            selection: id.clone(),
            cwd: cwd.clone(),
        })
        .await;
    let catalog = listed.map_err(host_message).and_then(|catalog| {
        let sessions = serde_json::from_value(catalog["sessions"].clone())
            .map_err(|error| error.to_string())?;
        let capabilities: nori_protocol::acp::v1::AgentCapabilities = serde_json::from_value(
            catalog["_meta"][crate::host_client::PREPARED_AGENT]["agentCapabilities"].clone(),
        )
        .map_err(|error| error.to_string())?;
        Ok((
            sessions,
            capabilities.session_capabilities.list.is_some()
                && (capabilities.load_session
                    || capabilities.session_capabilities.resume.is_some()),
            capabilities.load_session && capabilities.session_capabilities.list.is_some(),
        ))
    });
    match catalog {
        Ok((sessions, can_restore, can_load)) => Ok(PreparedCatalog {
            selection: HostSelection { id, cwd },
            sessions,
            can_restore,
            can_load,
        }),
        Err(error) => {
            drop(tx.host_receipt(HostCall::DiscardPrepared { selection: id }));
            Err(error)
        }
    }
}
