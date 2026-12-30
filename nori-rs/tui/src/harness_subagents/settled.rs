//! Subagents that ended with the turn that launched them.
//!
//! Legacy `claude-agent-acp` sends no end event for a background subagent
//! that does not hand back its report; instead it holds the launching prompt
//! turn open until those subagents settle. A normal end of that turn is
//! therefore the end signal, without an outcome. A steered or queued prompt
//! can still end a held turn early, so a settled subagent may keep running:
//! its later activity stays out of the parent transcript, and a later
//! hand-back still prints its report with the true elapsed time.

use std::time::Duration;
use std::time::Instant;

use super::Child;
use super::CompletedSubagent;
use super::HarnessSubagentStrip;
use super::completion_cell;
use super::detect::ChildState;

pub(super) struct SettledChild {
    label: Option<String>,
    task: Option<String>,
    started_at: Instant,
}

impl HarnessSubagentStrip {
    /// Ends the subagents that the turn which just ended normally launched
    /// and held open for, without a reported outcome. Children carried over
    /// from an earlier, cancelled turn stay live.
    pub(crate) fn settle_turn(&mut self) -> Vec<CompletedSubagent> {
        let (ended, live): (Vec<Child>, Vec<Child>) = std::mem::take(&mut self.children)
            .into_iter()
            .partition(|child| child.settles_with_turn && child.launched_this_turn);
        self.children = live;
        ended
            .into_iter()
            .map(|child| {
                self.calls.remove(&child.key);
                self.settled.insert(
                    child.key,
                    SettledChild {
                        label: child.label.clone(),
                        task: child.task.clone(),
                        started_at: child.started_at,
                    },
                );
                CompletedSubagent {
                    label: child.label,
                    task: child.task,
                    state: ChildState::Unreported,
                    elapsed: Duration::ZERO,
                    reply: None,
                }
            })
            .collect()
    }

    /// The completion of a settled subagent that handed back its report late.
    pub(super) fn finish_settled(
        &mut self,
        key: &str,
        report: Option<String>,
    ) -> Option<CompletedSubagent> {
        let settled = self.settled.remove(key)?;
        self.call_parents.retain(|_, parent| parent != key);
        Some(CompletedSubagent {
            label: settled.label,
            task: settled.task,
            state: ChildState::Done,
            elapsed: completion_cell::elapsed_since(self.clock.now(), settled.started_at),
            reply: report,
        })
    }
}
