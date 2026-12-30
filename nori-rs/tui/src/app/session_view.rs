//! What the terminal shows for the active session.
//!
//! The scrollback belongs to one session at a time. Showing a session clears
//! the screen and the terminal scrollback, then reprints that session's
//! finished cells. Resize reflow and session jumps share this path.

use std::sync::Arc;

use color_eyre::eyre::Result;

use super::App;
use super::session_deck::Direction;
use super::session_deck::ParkedSession;
use crate::app_event::AppEvent;
use crate::app_event::SessionGeneration;
use crate::chatwidget::ChatWidget;
use crate::history_cell::HistoryCell;
use crate::pager_overlay::Overlay;
use crate::transcript_reflow::render_transcript_tail;
use crate::tui;
use ratatui::text::Line;

impl App {
    /// Clear the terminal, including its scrollback, and reprint the active
    /// session's finished cells at the current width. The in-progress turn
    /// stays in the viewport, because it lives in the active widget and not
    /// in the transcript.
    pub(super) fn reprint_active_transcript(&mut self, tui: &mut tui::Tui) -> Result<()> {
        let width = tui.terminal.size()?.width;
        let lines = render_transcript_tail(&self.transcript_cells, width);
        tui.clear_pending_history_lines();
        tui.terminal
            .clear_scrollback_and_visible_screen_for_reflow()?;
        let mut area = tui.terminal.viewport_area;
        area.y = 0;
        area.width = width;
        tui.terminal.set_viewport_area(area);
        self.screen.discard_held();
        self.has_emitted_history_lines = !lines.is_empty();
        if !lines.is_empty() {
            tui.insert_history_lines(lines);
        }
        self.transcript_reflow.mark_reflowed(width);
        Ok(())
    }

    /// Start an empty transcript for a session that replaces the active one
    /// and will replay its own history, such as a resumed session. The
    /// previous session's cells leave the transcript and the terminal.
    pub(super) fn begin_replacing_session_transcript(&mut self, tui: &mut tui::Tui) -> Result<()> {
        self.transcript_cells.edit().clear();
        self.backtrack = crate::app_backtrack::BacktrackState::default();
        if self.overlay.is_some() || tui.is_alt_screen_active() {
            // The inline scrollback is not on screen; reprint it once the
            // terminal is back on the normal screen.
            self.screen.discard_held();
            self.session_reprint_pending = true;
            tui.frame_requester().schedule_frame();
            return Ok(());
        }
        self.reprint_active_transcript(tui)
    }

    /// Make `widget` the active session. A session let go of with
    /// `shutdown_current_conversation` while live is parked and the screen
    /// starts clean for the new one; otherwise the new widget takes the old
    /// one's place in the navigation order.
    pub(crate) fn install_active_widget(&mut self, widget: ChatWidget) {
        let previous = self.chat_widget.session_generation();
        let next = widget.session_generation();
        let mut old = std::mem::replace(&mut self.chat_widget, widget);
        // A retiring widget must not clear the incoming title when it drops.
        old.set_foreground(false);
        self.chat_widget.set_foreground(true);
        for notice in old.take_notices() {
            self.chat_widget.offer_notice(notice);
        }
        match self.retiring_transcript.take() {
            Some(transcript) => {
                self.session_deck.park(
                    previous,
                    ParkedSession {
                        widget: Box::new(old),
                        transcript,
                    },
                );
                self.session_deck.add(next);
                self.session_reprint_pending = true;
            }
            None => {
                self.session_deck.replace(previous, next);
            }
        }
    }

    pub(super) fn update_search_directory(&mut self, cwd: std::path::PathBuf) {
        if self.config.cwd != cwd {
            self.file_search =
                crate::file_search::FileSearchManager::new(cwd.clone(), self.app_event_tx.clone());
            self.config.cwd = cwd;
        }
    }

    /// Bring session `target` on screen. Its widget becomes active right away,
    /// so keys reach it; the terminal is reprinted on the next draw.
    pub(super) fn show_session(&mut self, target: SessionGeneration) {
        let current = self.chat_widget.session_generation();
        // A session being set up for the screen would lose its place.
        if target == current || self.session_setup_pending() {
            return;
        }
        let Some(parked) = self.session_deck.unpark(target) else {
            return;
        };
        let mut previous = std::mem::replace(&mut self.chat_widget, *parked.widget);
        for notice in previous.take_notices() {
            self.chat_widget.offer_notice(notice);
        }
        let previous_transcript = self.transcript_cells.replace(parked.transcript);
        previous.set_foreground(false);
        previous.close_session_list();
        if previous.has_harness_session() || previous.managed_conversation_id().is_some() {
            self.session_deck.park(
                current,
                ParkedSession {
                    widget: Box::new(previous),
                    transcript: previous_transcript,
                },
            );
        } else {
            // A blank session that never started has nothing to come back to.
            self.session_deck.remove(current);
            // On a joined host that is the placeholder shown before a pick;
            // keys typed while the pick lands belong to the picked session.
            if self.joined.is_some() && self.chat_widget.composer_text().is_empty() {
                self.chat_widget
                    .restore_composer_draft(previous.take_composer_draft());
            }
        }
        self.backtrack = crate::app_backtrack::BacktrackState::default();
        self.chat_widget.set_foreground(true);
        self.update_search_directory(self.chat_widget.config_ref().cwd.clone());
        let agent = self.chat_widget.config_ref().active_agent.clone();
        self.config.agent = agent.clone();
        self.config.active_agent = agent;
        self.session_reprint_pending = true;
    }

    /// Move one session along the navigation order, past closed sessions.
    pub(super) fn step_session(&mut self, direction: Direction) {
        let current = self.chat_widget.session_generation();
        let closed: Vec<SessionGeneration> = self
            .session_facts()
            .into_iter()
            .filter(|fact| fact.status.is_closed())
            .map(|fact| fact.generation)
            .collect();
        if let Some(target) = self
            .session_deck
            .next_where(current, direction, |generation| {
                !closed.contains(&generation)
            })
        {
            self.show_session(target);
        }
    }

    /// Reprint the terminal for a session that just came on screen. Runs on
    /// draw, so a burst of jumps reprints only the last target.
    pub(super) fn run_pending_session_reprint(&mut self, tui: &mut tui::Tui) -> Result<()> {
        if !self.session_reprint_pending || self.overlay.is_some() || tui.is_alt_screen_active() {
            return Ok(());
        }
        self.session_reprint_pending = false;
        if self.chat_widget.has_active_agent_stream() {
            self.transcript_reflow.mark_resize_requested_during_stream();
        }
        self.reprint_active_transcript(tui)
    }

    /// File history sent by a session's widget in that session's transcript.
    /// Returns the event when it belongs to the active session, for the
    /// caller to show.
    pub(super) fn route_session_history(
        &mut self,
        generation: SessionGeneration,
        event: AppEvent,
    ) -> Option<AppEvent> {
        let candidate = match self.candidate_agent.as_mut() {
            Some(super::CandidateAgent::Activating {
                widget,
                activation_error,
                ..
            }) => Some((widget.session_generation(), activation_error)),
            _ => None,
        };
        route_session_history_event(
            &mut self.chat_widget,
            &mut self.session_deck,
            candidate,
            generation,
            event,
        )
    }

    /// Show a session event in the widget of session `generation`, on screen
    /// or parked. Events for a session this terminal no longer holds are
    /// dropped.
    pub(super) fn deliver_session_event(
        &mut self,
        generation: SessionGeneration,
        event: nori_protocol::SessionEvent,
    ) {
        if let Some(event) = self.route_parked_session_event(generation, event) {
            self.chat_widget.handle_session_event(generation, event);
        }
    }

    /// Hand a session event to the parked widget it belongs to. Returns the
    /// event when no parked session owns it.
    pub(super) fn route_parked_session_event(
        &mut self,
        generation: SessionGeneration,
        event: nori_protocol::SessionEvent,
    ) -> Option<nori_protocol::SessionEvent> {
        match self.session_deck.parked_mut(generation) {
            Some(parked) => {
                parked.widget.handle_session_event(generation, event);
                None
            }
            None => Some(event),
        }
    }

    /// Advance streaming in every session, so parked sessions keep filing
    /// their streamed text while another session is on screen.
    pub(super) fn tick_all_sessions(&mut self) {
        self.chat_widget.on_commit_tick();
        for (_, parked) in self.session_deck.parked_sessions_mut() {
            parked.widget.on_commit_tick();
        }
    }

    /// Add a cell to the active session's transcript and print it.
    pub(super) fn insert_active_history_cell(
        &mut self,
        tui: &mut tui::Tui,
        cell: Box<dyn HistoryCell>,
    ) {
        if let Some(cell) = self.hold_under_startup_header(tui, cell.into()) {
            self.append_history_cell(tui, cell);
        }
    }

    /// Add a cell to the transcript and print it, below everything before it.
    pub(super) fn append_history_cell(&mut self, tui: &mut tui::Tui, cell: Arc<dyn HistoryCell>) {
        if let Some(Overlay::Transcript(t)) = &mut self.overlay {
            t.insert_cell(cell.clone());
            tui.frame_requester().schedule_frame();
        }
        self.transcript_cells.push(cell.clone());
        if self.screen.is_full_screen() {
            // The full-screen view draws the transcript itself.
            tui.frame_requester().schedule_frame();
        }
        let mut display = cell.display_lines(tui.terminal.last_known_screen_size.width);
        if display.is_empty() {
            return;
        }
        // Only insert a separating blank line for new cells that are not part
        // of an ongoing stream. Streaming continuations should not accrue
        // extra blank lines between chunks.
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

    /// Replace the active session's just-finished stream cells with one
    /// Markdown cell.
    pub(super) fn consolidate_active_agent_message(
        &mut self,
        tui: &mut tui::Tui,
        source: String,
        cwd: std::path::PathBuf,
    ) {
        // The stream being consolidated may still be held under the header.
        self.commit_startup_header(tui);
        let consolidation = crate::transcript_reflow::agent_message_consolidation(
            &self.transcript_cells,
            source,
            &cwd,
        );
        if let Some((range, replacement)) = &consolidation {
            self.transcript_cells
                .replace_tail(range.clone(), replacement.clone());
        }
        if let Some((range, replacement)) = consolidation
            && let Some(Overlay::Transcript(transcript)) = &mut self.overlay
        {
            transcript.replace_cells(range, replacement);
            tui.frame_requester().schedule_frame();
        }
        if self.transcript_reflow.take_stream_finish_reflow_needed() {
            self.transcript_reflow.schedule_immediate();
            tui.frame_requester().schedule_frame();
        }
    }

    /// Whether any session, on screen or parked, has a stream in progress.
    pub(super) fn any_session_streaming(&mut self) -> bool {
        self.chat_widget.has_active_agent_stream()
            || self
                .session_deck
                .parked_sessions_mut()
                .any(|(_, parked)| parked.widget.has_active_agent_stream())
    }

    /// Shut down every parked session in parallel before the TUI exits. Each
    /// close is bounded by the session manager's shutdown limit.
    pub(super) async fn close_parked_sessions(&mut self) {
        let grace = if self.cloud_mode {
            std::time::Duration::from_secs(1)
        } else {
            std::time::Duration::ZERO
        };
        let Some(session_manager) = self.session_manager.clone() else {
            return;
        };
        let mut closing = tokio::task::JoinSet::new();
        for (_, parked) in self.session_deck.parked_sessions_mut() {
            if let Some(id) = parked.widget.managed_conversation_id() {
                let manager = session_manager.clone();
                closing.spawn(async move { manager.close(&id, grace).await });
            }
        }
        while let Some(result) = closing.join_next().await {
            if let Ok(Err(error)) = result {
                tracing::warn!(%error, "a parked session did not shut down cleanly");
            }
        }
    }

    /// Whether a session is being set up for the session on screen. Session
    /// moves wait until it is installed, so it cannot take another session's
    /// place.
    pub(super) fn session_setup_pending(&self) -> bool {
        self.pending_session_activation.is_some()
            || self.candidate_agent.is_some()
            || self.primary_agent_preparation.is_some()
    }
}

pub(crate) fn route_session_history_event(
    active: &mut ChatWidget,
    deck: &mut super::session_deck::SessionDeck<Box<ChatWidget>>,
    candidate: Option<(SessionGeneration, &mut Option<String>)>,
    generation: SessionGeneration,
    event: AppEvent,
) -> Option<AppEvent> {
    if let AppEvent::HarnessActionFailed(message) = event {
        // The widget flushes buffered user/tool cells before its error, retaining
        // chronological order and the separator before the next agent message.
        if active.session_generation() == generation {
            active.add_error_message(message);
        } else if let Some(parked) = deck.parked_mut(generation) {
            parked.widget.add_error_message(message);
        } else if let Some((candidate_generation, activation_error)) = candidate
            && candidate_generation == generation
        {
            *activation_error = Some(message);
        }
        // Removed or replaced generations no longer own a transcript here.
        return None;
    }
    let Some(parked) = deck.parked_mut(generation) else {
        let known_candidate =
            candidate.is_some_and(|(candidate_generation, _)| candidate_generation == generation);
        return (active.session_generation() == generation || known_candidate).then_some(event);
    };
    match event {
        AppEvent::InsertHistoryCell(cell) => {
            let cell: Arc<dyn HistoryCell> = cell.into();
            parked.transcript.push(cell);
        }
        AppEvent::ConsolidateAgentMessage { source, cwd } => {
            crate::transcript_reflow::consolidate_agent_message_cells(
                &mut parked.transcript,
                source,
                &cwd,
            );
        }
        AppEvent::AgentConnecting { display_name } => {
            parked.widget.show_connecting_status(&display_name);
        }
        AppEvent::AgentSpawnFailed { agent_name, error } => {
            parked.widget.on_agent_spawn_failed(&agent_name, &error);
        }
        AppEvent::ScriptExecutionComplete { name, result } => {
            parked.widget.on_script_finished(name, result);
        }
        other => return Some(other),
    }
    None
}

/// Report how a sign-in ended in the session that holds its panel, on screen
/// or parked. A panel the user closed is gone, and is reported on screen.
pub(crate) fn deliver_sign_in_outcome(
    active: &mut ChatWidget,
    deck: &mut super::session_deck::SessionDeck<Box<ChatWidget>>,
    agent: &str,
    outcome: crate::nori::agent_sign_in::SignInOutcome,
) {
    if !active.close_ended_sign_in()
        && let Some(parked) = deck
            .parked_sessions_mut()
            .find_map(|(_, parked)| parked.widget.close_ended_sign_in().then_some(parked))
    {
        parked.widget.report_agent_sign_in(agent, outcome);
    } else {
        active.report_agent_sign_in(agent, outcome);
    }
}

#[cfg(test)]
#[path = "session_view_tests.rs"]
mod action_failure_tests;
