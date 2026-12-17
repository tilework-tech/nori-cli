//! `nori resume <ID> --fork-to <AGENT>`: continue a saved conversation as a
//! new, independent session on a chosen agent.
//!
//! ACP session IDs belong to the agent that issued them. When the target is
//! the agent that recorded the parent and it supports `session/fork` and
//! `session/load`, the agent forks natively. Otherwise the target starts a
//! new session and receives a reconstructed record of the parent's visible
//! history with the first message. The parent transcript is never changed.

use nori_harness::fork_transfer::TransferLimits;
use nori_harness::fork_transfer::build_fork_transfer;
use nori_harness::runtime::CarriedFork;
use nori_harness::runtime::SessionFork;
use nori_harness::runtime::SessionStart;
use nori_harness::transcript::Transcript;

use super::*;

impl App {
    pub(super) fn activate_prepared_fork(
        &mut self,
        tui: &mut tui::Tui,
        parent: Transcript,
    ) -> Result<()> {
        // Keep the activation pending so a configuration refresh that
        // restarts preparation still forks afterwards.
        self.pending_session_activation = Some(PendingSessionActivation::Fork {
            parent: Box::new(parent.clone()),
        });
        if self.prepared_agent.is_none() {
            self.begin_agent_preparation(crate::app_event::AgentPrepareIntent::Idle);
            return Ok(());
        }
        let agent = match self.take_refreshed_prepared_agent() {
            Ok(Some(agent)) => agent,
            Ok(None) => return Ok(()),
            Err(error) => {
                self.chat_widget
                    .add_error_message(format!("Couldn't fork into the prepared agent: {error}"));
                return Ok(());
            }
        };
        self.pending_session_activation = None;

        let parent_id = parent.meta.session_id.clone();
        let source = parent.meta.agent.clone().unwrap_or_default();
        let target = self.config.active_agent.clone();
        let source_name = if source.is_empty() {
            "an unrecorded agent".to_string()
        } else {
            nori_harness::get_agent_display_name(&source)
        };
        let target_name = nori_harness::get_agent_display_name(&target);
        let capabilities = agent.capabilities();
        let native = nori_harness::resolve_agent_slug(&source)
            == nori_harness::resolve_agent_slug(&target)
            && capabilities.session_capabilities.fork.is_some()
            && capabilities.load_session;

        let (agent, start, notice) = match (native, parent.meta.acp_session_id.clone()) {
            (true, Some(acp_session_id)) => (
                agent,
                SessionStart::Fork(SessionFork {
                    acp_session_id,
                    parent_conversation_id: parent_id.clone(),
                }),
                format!(
                    "Forked session {parent_id} on {target_name} with ACP session/fork. The original is unchanged: nori resume {parent_id}"
                ),
            ),
            (true, None) | (false, _) => {
                match build_fork_transfer(&parent, &source, TransferLimits::default()) {
                    Ok(transfer) => {
                        let notice =
                            carried_notice(&parent_id, &source_name, &target_name, &transfer);
                        let agent = agent.with_carried_fork(CarriedFork {
                            parent_conversation_id: parent_id,
                            source_agent: (!source.is_empty()).then_some(source),
                            transfer,
                        });
                        (agent, SessionStart::New, notice)
                    }
                    Err(error) => {
                        tokio::spawn(agent.shutdown());
                        self.chat_widget.add_error_message(format!(
                            "Couldn't fork session {parent_id}: {error}."
                        ));
                        self.chat_widget
                            .add_info_message(host_candidate::NO_SESSION_HINT.to_string(), None);
                        tui.frame_requester().schedule_frame();
                        return Ok(());
                    }
                }
            }
        };

        let (initial_prompt, initial_images) = self.chat_widget.take_initial_input();
        self.shutdown_current_conversation();
        let init = self.chat_widget_init(
            tui.frame_requester(),
            initial_prompt,
            initial_images,
            None,
            false,
            None,
        );
        self.install_active_widget(ChatWidget::new_with_prepared_start(init, agent, start));
        self.configure_new_chat_widget();
        self.chat_widget.add_info_message(notice, None);
        tui.frame_requester().schedule_frame();
        Ok(())
    }
}

fn carried_notice(
    parent_id: &str,
    source_name: &str,
    target_name: &str,
    transfer: &nori_harness::fork_transfer::ForkTransfer,
) -> String {
    let carried = transfer.turns_carried;
    let turns = if carried == 1 { "turn" } else { "turns" };
    let mut left_out = Vec::new();
    if transfer.turns_omitted > 0 {
        left_out.push(format!("{} older turns", transfer.turns_omitted));
    }
    if transfer.unfinished_turn_omitted {
        left_out.push("the unfinished last turn".to_string());
    }
    let left_out = if left_out.is_empty() {
        String::new()
    } else {
        format!(" ({} left out)", left_out.join(" and "))
    };
    format!(
        "Continuing session {parent_id} from {source_name} on {target_name}. With your first message, {target_name} gets a reconstructed record of {carried} finished {turns}{left_out}. Tool calls are not re-run and approvals start fresh. The original is unchanged: nori resume {parent_id}"
    )
}
