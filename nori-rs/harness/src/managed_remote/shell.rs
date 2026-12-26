//! `_nori/session/shell` and its `cancel`: the controller asks the host to run a `!` command
//! in one session. It runs on the host, in that session's folder, as the
//! host's user, with no sandbox and no approval, as `!` always has. The
//! reply means the command started; every terminal following the session
//! sees it as that session's `user_shell` events: the command, its output,
//! and its exit code.

use nori_protocol::ShellCancelParams;
use nori_protocol::ShellParams;
use serde_json::Value;
use serde_json::json;

use super::ManagedRemoteHost;
use super::RemoteError;
use crate::runtime::UserShellRequest;

impl ManagedRemoteHost {
    pub(super) async fn shell(&self, params: Value) -> Result<Value, RemoteError> {
        let ShellParams {
            session_id,
            command,
            operation_id,
            private,
        } = serde_json::from_value(params).map_err(|error| RemoteError::new(-32602, error))?;
        let command = command.trim();
        if command.is_empty() {
            return Err(RemoteError::new(-32602, "the command is empty"));
        }
        self.running(&session_id)?
            .run_user_shell(UserShellRequest {
                command: command.to_owned(),
                operation_id,
                private,
            })
            .await
            .map_err(|error| RemoteError::new(-32000, format!("{error:#}")))?;
        Ok(json!({}))
    }

    pub(super) async fn cancel_shell(&self, params: Value) -> Result<Value, RemoteError> {
        let ShellCancelParams {
            session_id,
            operation_id,
        } = serde_json::from_value(params).map_err(|error| RemoteError::new(-32602, error))?;
        self.running(&session_id)?
            .cancel_user_shell(operation_id)
            .await
            .map_err(|error| RemoteError::new(-32000, format!("{error:#}")))?;
        Ok(json!({}))
    }
}
