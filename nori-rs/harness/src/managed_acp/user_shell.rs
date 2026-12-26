//! `_nori/session/shell` and `_nori/session/shell/cancel` on a managed
//! binding. The host runs the command itself, in the binding's folder. The
//! agent is neither asked nor told. Every client of the session sees the
//! command, its output and its exit code as `nori/userShell` `_meta` on
//! `session_info_update`, which opens no turn.

use super::*;
use crate::user_shell::ShellCommand;
use crate::user_shell::Started;
use crate::user_shell::UserShells;
use nori_protocol::ShellCancelParams;
use nori_protocol::ShellParams;
use nori_protocol::USER_SHELL_META_KEY;
use nori_protocol::UserShellEvent;

pub(super) type SessionShellEvent = (String, UserShellEvent);

pub(super) struct SessionShells {
    /// The commands of every open session.
    sessions: HashMap<String, UserShells>,
    events: mpsc::Sender<SessionShellEvent>,
}

impl SessionShells {
    pub(super) fn channel() -> (Self, mpsc::Receiver<SessionShellEvent>) {
        let (events, receiver) = mpsc::channel(64);
        let sessions = HashMap::new();
        (Self { sessions, events }, receiver)
    }

    pub(super) fn opened(&mut self, sid: &str) {
        self.sessions.entry(sid.to_owned()).or_default();
    }

    /// Stops the session's running commands.
    pub(super) fn closed(&mut self, sid: &str) {
        self.sessions.remove(sid);
    }
}

/// Only the host reports the user's commands.
pub(super) fn drop_forged_events(message: &mut Value) {
    if let Some(meta) = message
        .pointer_mut("/params/update/_meta")
        .and_then(Value::as_object_mut)
    {
        meta.remove(USER_SHELL_META_KEY);
    }
}

fn refusal(id: &Value, code: i32, message: impl std::fmt::Display) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message.to_string()}})
}

impl Relay {
    pub(super) async fn user_shell(&mut self, id: &Value, params: Value) -> Result<()> {
        let reply = match self.start_shell(params) {
            Ok(None) => json!({"jsonrpc":"2.0","id":id,"result":{}}),
            Ok(Some((sid, started))) => {
                // Before the reply, so whoever keeps the machine running for
                // this request learns of the command before the request ends.
                self.shell_event((sid, started)).await?;
                json!({"jsonrpc":"2.0","id":id,"result":{}})
            }
            Err((code, message)) => refusal(id, code, message),
        };
        self.output.send(reply).await?;
        Ok(())
    }

    /// `None` when this operation already ran.
    fn start_shell(
        &self,
        params: Value,
    ) -> std::result::Result<Option<SessionShellEvent>, (i32, String)> {
        let params: ShellParams =
            serde_json::from_value(params).map_err(|error| (-32602, error.to_string()))?;
        let command = params.command.trim();
        if command.is_empty() {
            return Err((-32602, "the command is empty".to_owned()));
        }
        let sid = params.session_id;
        let shells = self
            .shells
            .sessions
            .get(&sid)
            .ok_or_else(|| (-32002, "unknown session".to_owned()))?;
        let started = shells
            .start(ShellCommand {
                operation_id: params
                    .operation_id
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                command: command.to_owned(),
                cwd: self.cwd.clone(),
                private: params.private,
                managed_host: true,
            })
            .map_err(|error| (-32000, error.to_string()))?;
        let Started::Running {
            started,
            mut events,
        } = started
        else {
            return Ok(None);
        };
        let relay = self.shells.events.clone();
        let session = sid.clone();
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                if relay.send((session.clone(), event)).await.is_err() {
                    return;
                }
            }
        });
        Ok(Some((sid, started)))
    }

    pub(super) async fn cancel_user_shell(&mut self, id: &Value, params: Value) -> Result<()> {
        let reply = match serde_json::from_value::<ShellCancelParams>(params) {
            Ok(params) => match self.shells.sessions.get(&params.session_id) {
                Some(shells) => {
                    shells.cancel(params.operation_id.as_deref());
                    json!({"jsonrpc":"2.0","id":id,"result":{}})
                }
                None => refusal(id, -32002, "unknown session"),
            },
            Err(error) => refusal(id, -32602, error),
        };
        self.output.send(reply).await?;
        Ok(())
    }

    pub(super) async fn shell_event(&self, (sid, event): SessionShellEvent) -> Result<()> {
        self.notify(
            &sid,
            json!({"sessionUpdate":"session_info_update","_meta":{(USER_SHELL_META_KEY):event}}),
        )
        .await
    }
}
