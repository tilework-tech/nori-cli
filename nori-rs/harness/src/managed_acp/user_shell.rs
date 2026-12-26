//! `_nori/session/shell` and `_nori/session/shell/cancel` on a managed
//! binding. The host runs the command itself, in the binding's folder. The
//! agent is not asked. Every client of the session sees the
//! command, its output and its exit code as `nori/userShell` `_meta` on
//! `session_info_update`, which opens no turn. The agent hears about it with
//! the user's next message.

use std::collections::BTreeMap;

use super::*;
use crate::user_shell::Reporter;
use crate::user_shell::ShellCommand;
use crate::user_shell::Started;
use crate::user_shell::UserShells;
use crate::user_shell::agent_context::AgentContext;
use crate::user_shell::agent_context::Delivery;
use crate::user_shell::agent_context::without_context;
use nori_protocol::ShellCancelParams;
use nori_protocol::ShellParams;
use nori_protocol::USER_SHELL_META_KEY;
use nori_protocol::UserShellEvent;
use sha2::Digest;
use sha2::Sha256;

pub(super) const STEERING_METHOD: &str = "_session/steering";

pub(super) type SessionShellEvent = (String, UserShellEvent);

#[derive(Default)]
struct SessionShell {
    commands: UserShells,
    /// What the agent still has to be told about them.
    context: AgentContext,
}

pub(super) struct SessionShells {
    /// The shells of every open session.
    sessions: HashMap<String, SessionShell>,
    /// Where output the agent has not been told about outlives this host.
    folder: PathBuf,
    /// What the commands run with. `None` when this host runs none.
    environment: Option<BTreeMap<String, String>>,
    reporter: Reporter,
    events: mpsc::Sender<SessionShellEvent>,
}

impl SessionShells {
    pub(super) fn channel(
        additions: &ManagedSessionAdditions,
    ) -> (Self, mpsc::Receiver<SessionShellEvent>) {
        let (events, receiver) = mpsc::channel(64);
        let shells = Self {
            sessions: HashMap::new(),
            folder: additions.shell_folder(),
            environment: additions.user_shell(),
            reporter: Reporter::default(),
            events,
        };
        (shells, receiver)
    }

    pub(super) fn offered(&self) -> bool {
        self.environment.is_some()
    }

    pub(super) fn opened(&mut self, sid: &str) {
        if !self.sessions.contains_key(sid) {
            // Hashed, because an agent may put anything in a session ID.
            let name = format!("{:x}.json", Sha256::digest(sid));
            let shell = SessionShell {
                commands: UserShells::default(),
                context: AgentContext::stored(self.folder.join(name)),
            };
            self.sessions.insert(sid.to_owned(), shell);
        }
    }

    /// Add what the agent has not been told yet to a message for it.
    pub(super) fn share(&mut self, sid: &str, params: &mut Value) -> Option<Delivery> {
        let texts = params["prompt"]
            .as_array()?
            .iter()
            .filter_map(|block| block["text"].as_str());
        let delivery = self.sessions.get_mut(sid)?.context.take(texts)?;
        delivery.append_to(&mut params["prompt"]);
        Some(delivery)
    }

    /// The agent did not take the message that carried `delivery`.
    pub(super) fn keep(&mut self, sid: &str, delivery: Delivery) {
        if let Some(shell) = self.sessions.get_mut(sid) {
            shell.context.restore(delivery);
        }
    }

    /// Stops the session's running commands.
    pub(super) fn closed(&mut self, sid: &str) {
        self.sessions.remove(sid);
    }
}

/// Takes out of an agent's update what only the host may say, and the context
/// the host added to a user's message. False when nothing is left to pass on.
pub(super) fn clean_update(message: &mut Value) -> bool {
    let update = &mut message["params"]["update"];
    if update["sessionUpdate"] == "user_message_chunk"
        && let Some(text) = update["content"]["text"].as_str()
    {
        match without_context(text) {
            Some(text) => update["content"]["text"] = json!(text),
            None => return false,
        }
    }
    if let Some(meta) = message
        .pointer_mut("/params/update/_meta")
        .and_then(Value::as_object_mut)
    {
        meta.remove(USER_SHELL_META_KEY);
    }
    true
}

/// Whether the agent took the message it is answering.
pub(super) fn took_message(method: &str, reply: &Value) -> bool {
    match method {
        _ if reply.get("error").is_some() => false,
        STEERING_METHOD => reply["result"]["outcome"] == "injected",
        _ => true,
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
            .commands
            .start(ShellCommand {
                operation_id: params
                    .operation_id
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                command: command.to_owned(),
                cwd: self.cwd.clone(),
                private: params.private,
                environment: self.shells.environment.clone(),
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
                    shells.commands.cancel(params.operation_id.as_deref());
                    json!({"jsonrpc":"2.0","id":id,"result":{}})
                }
                None => refusal(id, -32002, "unknown session"),
            },
            Err(error) => refusal(id, -32602, error),
        };
        self.output.send(reply).await?;
        Ok(())
    }

    pub(super) async fn shell_event(&mut self, (sid, event): SessionShellEvent) -> Result<()> {
        if let Some(shell) = self.shells.sessions.get_mut(&sid) {
            shell.context.observe(&event);
        }
        for report in self.shells.reporter.reports(event) {
            self.notify(
                &sid,
                json!({"sessionUpdate":"session_info_update","_meta":{(USER_SHELL_META_KEY):report}}),
            )
            .await?;
        }
        Ok(())
    }
}
