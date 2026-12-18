//! The session-start timeout: warn when connecting to the agent is slow, then
//! give up, saying which agent stalled and what it last printed.

use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;

use nori_protocol::NoriEvent;
use nori_protocol::Notice;
use nori_protocol::SessionEvent;

use crate::connection::StderrTail;
use crate::session_event_fanout::SessionEventFanout;

/// Duration before showing a warning that connection is taking too long.
const CONNECT_WARNING_SECS: u64 = 8;
/// Duration after the warning before forcibly aborting the connection attempt.
const CONNECT_ABORT_SECS: u64 = 30;

/// The starting agent's display name and stderr, recorded once the agent is
/// prepared so the timeout can still read them after activation takes it.
pub(crate) type StartupOutput = Arc<OnceLock<(String, StderrTail)>>;

/// Two-phase timeout: warn after `CONNECT_WARNING_SECS`, abort after an
/// additional `CONNECT_ABORT_SECS`.
pub(crate) async fn spawn_timeout_sequence(event_tx: &SessionEventFanout) {
    tokio::time::sleep(Duration::from_secs(CONNECT_WARNING_SECS)).await;
    let _ = event_tx.send(SessionEvent::Nori(NoriEvent::Notice(Notice {
        message: format!(
            "Connection is taking longer than expected. \
             Will abort in {CONNECT_ABORT_SECS}s if still unresponsive."
        ),
    })));
    tokio::time::sleep(Duration::from_secs(CONNECT_ABORT_SECS)).await;
}

/// The failure shown when the timeout fires.
pub(crate) fn timeout_message(startup_output: &StartupOutput) -> String {
    let Some((display_name, stderr_tail)) = startup_output.get() else {
        return "Connection timed out. The agent did not respond.".to_string();
    };
    let total = CONNECT_WARNING_SECS + CONNECT_ABORT_SECS;
    let tail = stderr_tail.snapshot();
    let output = if tail.is_empty() {
        String::new()
    } else {
        format!(" Last agent output:\n{tail}")
    };
    format!("{display_name} did not finish starting the session within {total}s.{output}")
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn timeout_message_names_the_agent_once_it_is_known() {
        let unknown = StartupOutput::default();
        let silent = StartupOutput::default();
        let _ = silent.set(("Claude Code".to_string(), StderrTail::default()));

        assert_eq!(
            [timeout_message(&unknown), timeout_message(&silent)],
            [
                "Connection timed out. The agent did not respond.".to_string(),
                "Claude Code did not finish starting the session within 38s.".to_string(),
            ]
        );
    }
}
