//! `!` commands. A session on the host runs them on that host, through
//! `_nori/session/shell`, in the session's folder, when this terminal runs on
//! the host's machine; a remote terminal gets a gray hint and nothing runs on
//! either machine. In `nori cloud` they run on the cloud machine, asked for
//! through the agent connection, and never on this computer. A widget with no
//! host session runs them in process. Either way the command, its output and
//! its exit code arrive as the session's `user_shell` events, which every
//! widget following the session shows as a command cell, live or replayed.

use nori_harness::agent_error::agent_error;
use nori_harness::runtime::AgentShellRequest;
use nori_harness::runtime::UserShellRequest;
use nori_protocol::UserShellEvent;
use nori_protocol::UserShellStream;

use super::*;
use crate::app_event::HarnessAction;
use crate::host_client::HostCall;
use crate::host_client::HostError;
use crate::presentation::ToolKind;
use crate::presentation::ToolPhase;
use crate::presentation::ToolSnapshot;

const METHOD_NOT_FOUND: i32 = -32601;
/// Handroll's answer when the connection broke before the reply came.
const OUTCOME_UNKNOWN: i32 = -32603;

/// `!` commands that have started and not yet finished, oldest first.
#[derive(Debug, Default)]
pub(super) struct UserShellRuns(Vec<Run>);

#[derive(Debug)]
struct Run {
    operation_id: String,
    title: String,
    output: Vec<u8>,
    /// Ctrl+C already asked for this one to stop.
    stopping: bool,
}

impl Run {
    fn snapshot(&self, phase: ToolPhase, exit_code: Option<i32>) -> ToolSnapshot {
        let output = String::from_utf8_lossy(&self.output).into_owned();
        let raw_output = match exit_code {
            Some(exit_code) => Some(serde_json::json!({"stdout": output, "exit_code": exit_code})),
            None if output.is_empty() => None,
            None => Some(serde_json::json!({"stdout": output})),
        };
        snapshot(&self.operation_id, &self.title, phase, raw_output)
    }
}

impl UserShellRuns {
    /// The command cell to show after `event`: running, with the output so
    /// far, until it finishes with its exit code.
    pub(super) fn apply(&mut self, event: UserShellEvent) -> Option<ToolSnapshot> {
        match event {
            UserShellEvent::Started {
                operation_id,
                command,
                cwd: _,
                private,
            } => {
                let title = if private {
                    format!("{command}  (not shared with the agent)")
                } else {
                    command
                };
                self.0.retain(|run| run.operation_id != operation_id);
                self.0.push(Run {
                    operation_id,
                    title,
                    output: Vec::new(),
                    stopping: false,
                });
                self.0
                    .last()
                    .map(|run| run.snapshot(ToolPhase::InProgress, None))
            }
            UserShellEvent::Output {
                operation_id,
                stream: UserShellStream::Stdout | UserShellStream::Stderr,
                chunk,
            } => {
                let run = self
                    .0
                    .iter_mut()
                    .find(|run| run.operation_id == operation_id)?;
                run.output.extend_from_slice(&chunk);
                Some(run.snapshot(ToolPhase::InProgress, None))
            }
            UserShellEvent::Finished {
                operation_id,
                exit_code,
            } => {
                let index = self
                    .0
                    .iter()
                    .position(|run| run.operation_id == operation_id)?;
                let phase = if exit_code == 0 {
                    ToolPhase::Completed
                } else {
                    ToolPhase::Failed
                };
                Some(self.0.remove(index).snapshot(phase, Some(exit_code)))
            }
        }
    }

    /// The newest running command that was not asked to stop yet.
    fn next_to_stop(&mut self) -> Option<String> {
        let run = self.0.iter_mut().rev().find(|run| !run.stopping)?;
        run.stopping = true;
        Some(run.operation_id.clone())
    }
}

fn snapshot(
    operation_id: &str,
    command: &str,
    phase: ToolPhase,
    raw_output: Option<serde_json::Value>,
) -> ToolSnapshot {
    ToolSnapshot {
        call_id: format!("user-shell-{operation_id}"),
        title: command.to_owned(),
        kind: ToolKind::Execute,
        phase,
        locations: Vec::new(),
        // The command rides in the title, not as a command invocation, so a
        // read-only `!ls` is never folded into the agent's exploring group:
        // the user asked to see its output.
        invocation: None,
        artifacts: Vec::new(),
        raw_input: None,
        raw_output,
        owner_request_id: None,
        details: Default::default(),
    }
}

/// The gray note for a cloud machine whose harness has no managed host, or an
/// older one.
const CLOUD_SHELL_UNSUPPORTED: &str = "This cloud machine cannot run ! commands yet.";

/// The gray note a terminal on another machine gets for `!cmd`.
fn remote_shell_hint() -> AppEvent {
    AppEvent::InsertHistoryCell(Box::new(history_cell::new_hint_event(
        nori_protocol::REMOTE_SHELL_UNSUPPORTED_MESSAGE.to_owned(),
    )))
}

impl ChatWidget {
    /// Sends a `!` command for a host session to the host; any other action,
    /// or any widget without a host session, is returned for the harness.
    pub(super) fn shell_action_on_host(&self, action: HarnessAction) -> Option<HarnessAction> {
        if self.cloud_mode {
            return self.shell_action_on_cloud_machine(action);
        }
        let Some(session_id) = self.managed_conversation_id.map(|id| id.to_string()) else {
            return Some(action);
        };
        match action {
            HarnessAction::RunUserShell { command, private } => {
                let line = typed(&command, private);
                let tx = self.app_event_tx.clone();
                let generation = self.session_generation;
                // A joined host that does not offer `_nori/session/shell` to
                // this terminal is either remote or too old to run it, and
                // the command must never reach the agent as a prompt.
                if let Some(connection) = self
                    .host_connection
                    .as_ref()
                    .filter(|connection| !connection.features.shell)
                {
                    if connection.features.remote {
                        tx.send(remote_shell_hint());
                    } else {
                        tx.send(AppEvent::HarnessActionFailed(format!(
                            "{line}: {}",
                            crate::command_availability::NOT_ON_THIS_HOST
                        )));
                    }
                    tx.send(AppEvent::UserShellRefused { generation, line });
                    return None;
                }
                let reply = tx.host_receipt(HostCall::Shell {
                    session_id,
                    command,
                    private,
                });
                tokio::spawn(async move {
                    match reply.await {
                        Ok(_) => {}
                        // The host may have started it; putting it back
                        // invites running it twice.
                        Err(error)
                            if error.downcast_ref::<crate::app::ConnectionLost>().is_some() =>
                        {
                            tx.send(AppEvent::HarnessActionFailed(format!(
                                "{line}: lost connection; the command may have run"
                            )));
                        }
                        Err(error) => {
                            let remote = error.downcast_ref::<HostError>().is_some_and(|error| {
                                error.code
                                    == Some(i64::from(nori_protocol::REMOTE_SHELL_UNSUPPORTED))
                            });
                            if remote {
                                tx.send(remote_shell_hint());
                            } else {
                                tx.send(AppEvent::HarnessActionFailed(format!(
                                    "Could not run {line}: {error}"
                                )));
                            }
                            tx.send(AppEvent::UserShellRefused { generation, line });
                        }
                    }
                });
                None
            }
            HarnessAction::CancelUserShell { operation_id } => {
                let reply = self.app_event_tx.host_receipt(HostCall::CancelShell {
                    session_id,
                    operation_id,
                });
                let tx = self.app_event_tx.clone();
                tokio::spawn(async move {
                    if let Err(error) = reply.await {
                        tx.send(AppEvent::HarnessActionFailed(format!(
                            "Could not stop the command: {error}"
                        )));
                    }
                });
                None
            }
            action @ (HarnessAction::Cancel
            | HarnessAction::ReclaimQueuedPrompt { .. }
            | HarnessAction::ResumeQueue
            | HarnessAction::Shutdown { .. }
            | HarnessAction::Compact
            | HarnessAction::Branch(_)
            | HarnessAction::UndoTo(_)
            | HarnessAction::LoadUndoSnapshots
            | HarnessAction::AddHistory(_)
            | HarnessAction::HistoryEntry { .. }
            | HarnessAction::SearchHistory { .. }
            | HarnessAction::LoadCustomPrompts
            | HarnessAction::LoadGoal
            | HarnessAction::SetGoal { .. }
            | HarnessAction::SetGoalStatus(_)
            | HarnessAction::ClearGoal) => Some(action),
        }
    }

    /// In `nori cloud`, asks the cloud machine to run or stop a `!` command.
    /// Nothing ever runs on this computer. Other actions are returned.
    fn shell_action_on_cloud_machine(&self, action: HarnessAction) -> Option<HarnessAction> {
        let (request, line) = match action {
            HarnessAction::RunUserShell { command, private } => {
                let line = typed(&command, private);
                let request = UserShellRequest {
                    command,
                    operation_id: None,
                    private,
                };
                (AgentShellRequest::Run(request), Some(line))
            }
            HarnessAction::CancelUserShell { operation_id } => {
                (AgentShellRequest::Cancel { operation_id }, None)
            }
            action => return Some(action),
        };
        let tx = self.app_event_tx.clone();
        let generation = self.session_generation;
        let refuse = move |line: Option<String>| {
            if let Some(line) = line {
                tx.send(AppEvent::UserShellRefused { generation, line });
            }
        };
        let tx = self.app_event_tx.clone();
        let Some(handle) = self.harness_handle.clone() else {
            tx.send(AppEvent::HarnessActionFailed(
                "The cloud session is not connected yet".to_string(),
            ));
            refuse(line);
            return None;
        };
        tokio::spawn(async move {
            let Err(error) = handle.agent_shell(request).await else {
                return;
            };
            let Some(line) = line else {
                tx.send(AppEvent::HarnessActionFailed(format!(
                    "Could not stop the command: {error}"
                )));
                return;
            };
            match agent_error(&error).map(|error| i32::from(error.code)) {
                Some(METHOD_NOT_FOUND) => {
                    tx.send(AppEvent::InsertHistoryCell(Box::new(
                        history_cell::new_hint_event(CLOUD_SHELL_UNSUPPORTED.to_owned()),
                    )));
                    refuse(Some(line));
                }
                // Putting it back invites running it twice.
                Some(OUTCOME_UNKNOWN) | None => {
                    tx.send(AppEvent::HarnessActionFailed(format!(
                        "{line}: {error}; the command may have run"
                    )));
                }
                Some(_) => {
                    tx.send(AppEvent::HarnessActionFailed(format!(
                        "Could not run {line}: {error}"
                    )));
                    refuse(Some(line));
                }
            }
        });
        None
    }

    /// Asks the newest running `!` command to stop. False when there is none
    /// left to ask, so a command that does not stop cannot keep `nori` open.
    pub(super) fn stop_user_shell(&mut self) -> bool {
        let may_stop = self.host_connection.as_ref().is_none_or(|connection| {
            connection.features.shell && self.host_input_refusal().is_none()
        });
        if !may_stop {
            return false;
        }
        let Some(operation_id) = self.user_shell_runs.next_to_stop() else {
            return false;
        };
        self.submit_harness_action(HarnessAction::CancelUserShell { operation_id });
        true
    }

    /// `line` was refused: put it back in the prompt so it is not lost,
    /// unless something new has been typed there since.
    pub(crate) fn on_user_shell_refused(&mut self, line: String) {
        if self.composer_is_empty() {
            self.set_composer_text(line);
        }
    }
}

/// What the user typed to run `command`.
fn typed(command: &str, private: bool) -> String {
    let prefix = if private { "!!" } else { "!" };
    format!("{prefix}{command}")
}
