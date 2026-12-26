//! How a managed host reports a `!` command over plain ACP: the value of
//! `_meta["nori/userShell"]` on a `session_info_update`. Unlike the local
//! host's events it carries text, because the broker stores and replays it.

use std::collections::HashMap;
use std::path::PathBuf;

use nori_protocol::USER_SHELL_META_KEY;
use nori_protocol::UserShellEvent;
use nori_protocol::UserShellStream;
use nori_protocol::acp::v1 as acp;
use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Report {
    Started {
        operation_id: String,
        command: String,
        cwd: PathBuf,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        private: bool,
    },
    Output {
        operation_id: String,
        stream: UserShellStream,
        text: String,
    },
    Finished {
        operation_id: String,
        exit_code: i32,
    },
}

/// Turns events into reports. Output is read in pieces that can end inside a
/// character; the start of one waits here for its end.
#[derive(Debug, Default)]
pub(crate) struct Reporter {
    unfinished: HashMap<(String, UserShellStream), Vec<u8>>,
}

impl Reporter {
    pub(crate) fn reports(&mut self, event: UserShellEvent) -> Vec<Report> {
        match event {
            UserShellEvent::Started {
                operation_id,
                command,
                cwd,
                private,
            } => vec![Report::Started {
                operation_id,
                command,
                cwd,
                private,
            }],
            UserShellEvent::Output {
                operation_id,
                stream,
                chunk,
            } => {
                let key = (operation_id, stream);
                let mut bytes = self.unfinished.remove(&key).unwrap_or_default();
                bytes.extend(chunk);
                let rest = bytes.split_off(complete_length(&bytes));
                if !rest.is_empty() {
                    self.unfinished.insert(key.clone(), rest);
                }
                output(key, &bytes).into_iter().collect()
            }
            UserShellEvent::Finished {
                operation_id,
                exit_code,
            } => {
                let mut reports: Vec<Report> = [UserShellStream::Stdout, UserShellStream::Stderr]
                    .into_iter()
                    .filter_map(|stream| {
                        let key = (operation_id.clone(), stream);
                        let bytes = self.unfinished.remove(&key)?;
                        output(key, &bytes)
                    })
                    .collect();
                reports.push(Report::Finished {
                    operation_id,
                    exit_code,
                });
                reports
            }
        }
    }
}

fn output((operation_id, stream): (String, UserShellStream), bytes: &[u8]) -> Option<Report> {
    (!bytes.is_empty()).then(|| Report::Output {
        operation_id,
        stream,
        text: String::from_utf8_lossy(bytes).into_owned(),
    })
}

/// How much of `bytes` comes before a character that is cut off at the end.
fn complete_length(bytes: &[u8]) -> usize {
    match bytes.utf8_chunks().last() {
        // Up to three bytes that could still become a character.
        Some(last) if !last.invalid().is_empty() && last.invalid().len() < 4 => {
            let start = bytes.len() - last.invalid().len();
            match std::str::from_utf8(&bytes[start..]) {
                Err(error) if error.error_len().is_none() => start,
                _ => bytes.len(),
            }
        }
        _ => bytes.len(),
    }
}

/// The event a managed host reports with an ACP update, if it carries one.
pub(crate) fn reported_event(event: &nori_protocol::AcpEvent) -> Option<UserShellEvent> {
    let nori_protocol::AcpEvent::Notification(acp::AgentNotification::SessionNotification(
        notification,
    )) = event
    else {
        return None;
    };
    let acp::SessionUpdate::SessionInfoUpdate(update) = &notification.update else {
        return None;
    };
    let report = update.meta.as_ref()?.get(USER_SHELL_META_KEY)?;
    Some(match serde_json::from_value(report.clone()).ok()? {
        Report::Started {
            operation_id,
            command,
            cwd,
            private,
        } => UserShellEvent::Started {
            operation_id,
            command,
            cwd,
            private,
        },
        Report::Output {
            operation_id,
            stream,
            text,
        } => UserShellEvent::Output {
            operation_id,
            stream,
            chunk: text.into_bytes(),
        },
        Report::Finished {
            operation_id,
            exit_code,
        } => UserShellEvent::Finished {
            operation_id,
            exit_code,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn characters_split_between_reads_arrive_whole() {
        let mut reporter = Reporter::default();
        let mut texts = Vec::new();
        for byte in "né 🍣\n".bytes().chain([0xff, b'x', 0xe2]) {
            for report in reporter.reports(UserShellEvent::Output {
                operation_id: "op".into(),
                stream: UserShellStream::Stdout,
                chunk: vec![byte],
            }) {
                if let Report::Output { text, .. } = report {
                    texts.push(text);
                }
            }
        }
        assert_eq!(texts.concat(), "né 🍣\n\u{fffd}x");
        assert_eq!(
            reporter.reports(UserShellEvent::Finished {
                operation_id: "op".into(),
                exit_code: 0,
            }),
            vec![
                Report::Output {
                    operation_id: "op".into(),
                    stream: UserShellStream::Stdout,
                    text: "\u{fffd}".into(),
                },
                Report::Finished {
                    operation_id: "op".into(),
                    exit_code: 0,
                },
            ]
        );
    }
}
