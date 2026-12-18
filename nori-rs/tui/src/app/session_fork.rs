//! Connect the fork picker to recorded turn boundaries and the live session deck.

use std::sync::Arc;

use color_eyre::eyre::Result;
use nori_harness::transcript::TranscriptLoader;
use nori_protocol::SessionForked;

use super::App;
use crate::app_event::SessionGeneration;
use crate::chatwidget::ChatWidget;
use crate::history_cell::AgentMarkdownCell;
use crate::history_cell::HistoryCell;
use crate::history_cell::PlainHistoryCell;
use crate::history_cell::ThoughtCell;
use crate::history_cell::UserHistoryCell;
use crate::nori::fork_picker;
use crate::tui;
use crate::viewonly_transcript::ViewonlyEntry;
use crate::viewonly_transcript::transcript_to_entries;

impl App {
    pub(super) async fn open_fork_picker(&mut self) {
        let native = self.chat_widget.agent_capabilities().session_fork;
        if let Some(id) = self
            .chat_widget
            .managed_conversation_id()
            .or_else(|| self.chat_widget.conversation_id())
        {
            let current = id.to_string();
            let loader = TranscriptLoader::new(self.config.nori_home.clone());
            let family = match loader.lineage(&current).await {
                Ok(family) => family,
                Err(error) => {
                    self.chat_widget.add_error_message(format!(
                        "Could not load the conversation tree: {error}"
                    ));
                    return;
                }
            };
            if let Some(entry) = family.iter().find(|row| row.session_id == current) {
                let turns = match loader.load_transcript(&entry.project_id, &current).await {
                    Ok(transcript) => transcript.settled_turns(),
                    Err(error) => {
                        self.chat_widget.add_error_message(format!(
                            "Could not read this conversation: {error}"
                        ));
                        return;
                    }
                };
                if !turns.is_empty() || family.len() > 1 {
                    self.chat_widget
                        .show_selection_view(fork_picker::branch_picker_params(
                            turns,
                            native,
                            &current,
                            family,
                            crate::app_backtrack::collect_all_user_messages(&self.transcript_cells),
                        ));
                    return;
                }
            }
        }

        // Unrecorded and legacy sessions have no reliable turn boundaries.
        let messages = crate::app_backtrack::collect_all_user_messages(&self.transcript_cells);
        if !native && messages.is_empty() {
            self.chat_widget
                .add_info_message("No messages to fork from.".to_string(), None);
            return;
        }
        self.chat_widget
            .show_selection_view(fork_picker::fork_picker_params(
                messages,
                native,
                self.app_event_tx.clone(),
            ));
    }

    /// A saved conversation may still be parked in the session deck.
    /// Reuse its process instead of registering its ID a second time.
    pub(super) fn show_open_conversation(&mut self, session_id: &str) -> bool {
        if let Some(row) = self.session_facts().into_iter().find(|row| {
            !row.status.is_closed()
                && row
                    .conversation_id
                    .is_some_and(|id| id.to_string() == session_id)
        }) {
            self.show_session(row.generation);
            return true;
        }
        false
    }

    pub(super) async fn resume_fork(
        &mut self,
        tui: &mut tui::Tui,
        project_id: &str,
        session_id: &str,
    ) -> Result<()> {
        if self.show_open_conversation(session_id) {
            return Ok(());
        }
        if self.refuse_at_session_cap() {
            return Ok(());
        }
        let Some(manager) = self.session_manager.as_ref() else {
            self.chat_widget
                .add_error_message(crate::chatwidget::NEEDS_OWN_HOST_MESSAGE.to_string());
            return Ok(());
        };
        let loader = TranscriptLoader::new(self.config.nori_home.clone());
        let transcript = match loader.load_transcript(project_id, session_id).await {
            Ok(transcript) => transcript,
            Err(error) => {
                self.chat_widget
                    .add_error_message(format!("Could not load that branch: {error}"));
                return Ok(());
            }
        };
        let agent = transcript
            .meta
            .agent
            .as_deref()
            .unwrap_or(&self.config.active_agent);
        let mut config = self.config_for_agent(agent);
        if !self.cloud_mode
            && nori_harness::auto_worktree::is_local_checkout(
                &self.config.cwd,
                &transcript.meta.cwd,
            )
        {
            config.cwd.clone_from(&transcript.meta.cwd);
        }
        let Ok(id) = nori_harness::ConversationId::from_string(session_id) else {
            self.chat_widget
                .add_error_message("Invalid conversation ID".into());
            return Ok(());
        };
        let spec = crate::chatwidget::agent::agent_prepare_spec(config.clone(), None);
        let session = match manager.resume_stored(id, transcript, spec) {
            Ok(session) => session,
            Err(error) => {
                self.chat_widget
                    .add_error_message(format!("Could not resume that branch: {error}"));
                return Ok(());
            }
        };
        let mut init = self.chat_widget_init(tui.frame_requester(), None, vec![], None, true, None);
        init.config = config;
        self.shutdown_current_conversation();
        self.begin_replacing_session_transcript(tui)?;
        self.config
            .active_agent
            .clone_from(&init.config.active_agent);
        self.config.agent.clone_from(&init.config.agent);
        self.update_search_directory(init.config.cwd.clone());
        self.install_active_widget(ChatWidget::from_managed_session(init, session));
        self.configure_new_chat_widget();
        Ok(())
    }

    /// Only change the visible history once the harness has switched successfully.
    /// A user can switch to another chat while the agent performs the fork.
    pub(super) async fn display_fork(
        &mut self,
        tui: &mut tui::Tui,
        generation: SessionGeneration,
        fork: &SessionForked,
    ) -> Result<()> {
        let live = self.chat_widget.session_generation() == generation;
        let previous = if live {
            self.transcript_cells.as_slice()
        } else if let Some(parked) = self.session_deck.parked(generation) {
            parked.transcript.as_slice()
        } else {
            return Ok(());
        };
        let loader = TranscriptLoader::new(self.config.nori_home.clone());
        let child = &fork.new_conversation_id;
        let Ok(Some(meta)) = loader.find_session_metadata_by_id(child).await else {
            return Ok(());
        };
        let Ok(transcript) = loader.load_transcript(&meta.project_id, child).await else {
            return Ok(());
        };
        let previous_turns = previous
            .iter()
            .filter(|cell| cell.as_any().is::<UserHistoryCell>())
            .count();
        if transcript
            .meta
            .fork_turn
            .is_none_or(|turn| turn == previous_turns)
        {
            return Ok(());
        }
        let cells = transcript_to_entries(&transcript)
            .into_iter()
            .filter_map(|entry| -> Option<Arc<dyn HistoryCell>> {
                Some(match entry {
                    ViewonlyEntry::User { content } => {
                        Arc::new(UserHistoryCell { message: content })
                    }
                    ViewonlyEntry::Assistant { content } => {
                        Arc::new(AgentMarkdownCell::new(content, &transcript.meta.cwd))
                    }
                    ViewonlyEntry::Thinking { content } => {
                        if !self.config.thoughts_in_history {
                            return None;
                        }
                        Arc::new(ThoughtCell::new(content)?)
                    }
                    ViewonlyEntry::Info { content } => {
                        Arc::new(PlainHistoryCell::new(vec![content.into()]))
                    }
                })
            })
            .collect();
        if live {
            self.begin_replacing_session_transcript(tui)?;
            self.transcript_cells.replace(cells);
            self.session_reprint_pending = true;
        } else if let Some(parked) = self.session_deck.parked_mut(generation) {
            parked.transcript = cells;
        }
        Ok(())
    }
}
