//! The adapter options a session last had, read back from its transcript.
//!
//! A restarted adapter starts again in its own defaults, and not every
//! adapter restores its options on `session/load`. The transcript records
//! every option change, whoever made it: a host client, the TUI through the
//! session's handle, or the adapter itself (Claude Code entering plan mode).
//! A reopened session gets back the model, mode and other options its
//! transcript last recorded; the session runtime restores them whenever it
//! resumes from a transcript.

use nori_protocol::AcpEvent;
use nori_protocol::NoriEvent;
use nori_protocol::SessionEvent;
use nori_protocol::acp::v1 as acp;

use crate::permission_mode::PermissionMode;
use crate::transcript::Transcript;
use crate::transcript::TranscriptRecord;

/// The adapter options a transcript last recorded.
pub fn last_options(transcript: &Transcript) -> Vec<acp::SessionConfigOption> {
    let mut last = Vec::new();
    for record in transcript.records() {
        let TranscriptRecord::SessionEvent(event) = record else {
            continue;
        };
        if let Some(options) = reported_options(event) {
            last = options.to_vec();
        } else if let SessionEvent::Acp(AcpEvent::Notification(
            acp::AgentNotification::SessionNotification(notification),
        )) = event
            && let acp::SessionUpdate::CurrentModeUpdate(update) = &notification.update
            && let Some(acp::SessionConfigKind::Select(select)) = last
                .iter_mut()
                .find(|option| is_mode(option))
                .map(|option| &mut option.kind)
        {
            select.current_value = update.current_mode_id.to_string().into();
        }
    }
    last
}

/// The complete option list an event reports, when it reports one.
fn reported_options(event: &SessionEvent) -> Option<&[acp::SessionConfigOption]> {
    match event {
        SessionEvent::Acp(AcpEvent::Response {
            response: Ok(response),
            ..
        }) => match response {
            acp::AgentResponse::NewSessionResponse(response) => response.config_options.as_deref(),
            acp::AgentResponse::LoadSessionResponse(response) => response.config_options.as_deref(),
            acp::AgentResponse::ResumeSessionResponse(response) => {
                response.config_options.as_deref()
            }
            acp::AgentResponse::ForkSessionResponse(response) => response.config_options.as_deref(),
            acp::AgentResponse::SetSessionConfigOptionResponse(response) => {
                Some(&response.config_options)
            }
            _ => None,
        },
        SessionEvent::Acp(AcpEvent::ConfigSnapshot { config_options, .. }) => Some(config_options),
        SessionEvent::Acp(AcpEvent::Notification(acp::AgentNotification::SessionNotification(
            notification,
        ))) => match &notification.update {
            acp::SessionUpdate::ConfigOptionUpdate(update) => Some(&update.config_options),
            _ => None,
        },
        SessionEvent::Nori(NoriEvent::SessionStarted(started)) => Some(&started.config_options),
        SessionEvent::Acp(
            AcpEvent::Response { .. } | AcpEvent::Request { .. } | AcpEvent::Notification(_),
        )
        | SessionEvent::Nori(_) => None,
    }
}

fn is_mode(option: &acp::SessionConfigOption) -> bool {
    option.id.0.as_ref() == "mode"
        || option.category == Some(acp::SessionConfigOptionCategory::Mode)
}

/// The remembered `(option, value)` pairs to set for `agent` under `mode`,
/// model first, since a model change can move the mode, and mode last.
/// The host owns the adapter's mode under `ask`, so no mode comes back
/// then; under `agent` and `approve-all` the adapter's strict mode does not
/// come back either, because the transcript cannot tell the host's move into
/// it for `ask` from the user's own choice.
pub fn wanted(
    remembered: &[acp::SessionConfigOption],
    agent: &str,
    mode: PermissionMode,
) -> Vec<(String, String)> {
    let strict = crate::adapter_modes::adapter_modes(agent).map(|modes| modes.ask);
    let mut wanted = remembered
        .iter()
        .filter_map(|option| {
            let acp::SessionConfigKind::Select(select) = &option.kind else {
                return None;
            };
            let value = select.current_value.to_string();
            let order = if option.category == Some(acp::SessionConfigOptionCategory::Model) {
                0
            } else if !is_mode(option) {
                1
            } else if mode == PermissionMode::Ask || strict == Some(value.as_str()) {
                return None;
            } else {
                2
            };
            Some((order, option.id.to_string(), value))
        })
        .collect::<Vec<_>>();
    wanted.sort_by_key(|(order, _, _)| *order);
    wanted
        .into_iter()
        .map(|(_, option, value)| (option, value))
        .collect()
}

/// Whether the running adapter offers `value` for `option` and does not
/// have it already.
pub fn needs(live: &[acp::SessionConfigOption], option: &str, value: &str) -> bool {
    live.iter().any(|live| {
        let acp::SessionConfigKind::Select(select) = &live.kind else {
            return false;
        };
        let offered = match &select.options {
            acp::SessionConfigSelectOptions::Ungrouped(values) => values
                .iter()
                .any(|choice| choice.value.to_string() == value),
            acp::SessionConfigSelectOptions::Grouped(groups) => groups
                .iter()
                .flat_map(|group| &group.options)
                .any(|choice| choice.value.to_string() == value),
            _ => false,
        };
        live.id.to_string() == option && select.current_value.to_string() != value && offered
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn select(
        id: &str,
        current: &str,
        category: acp::SessionConfigOptionCategory,
    ) -> acp::SessionConfigOption {
        acp::SessionConfigOption::select(
            id.to_owned(),
            id.to_owned(),
            current.to_owned(),
            vec![acp::SessionConfigSelectOption::new(
                current.to_owned(),
                current.to_owned(),
            )],
        )
        .category(category)
    }

    fn remembered(mode: &str) -> Vec<acp::SessionConfigOption> {
        vec![
            select("mode", mode, acp::SessionConfigOptionCategory::Mode),
            select(
                "effort",
                "high",
                acp::SessionConfigOptionCategory::ThoughtLevel,
            ),
            select("model", "opus", acp::SessionConfigOptionCategory::Model),
        ]
    }

    fn pair(option: &str, value: &str) -> (String, String) {
        (option.to_owned(), value.to_owned())
    }

    #[test]
    fn restores_the_model_first_and_the_mode_last() {
        assert_eq!(
            wanted(&remembered("plan"), "claude-code", PermissionMode::Agent),
            [
                pair("model", "opus"),
                pair("effort", "high"),
                pair("mode", "plan")
            ]
        );
    }

    #[test]
    fn leaves_the_mode_to_the_host_under_ask() {
        assert_eq!(
            wanted(&remembered("plan"), "claude-code", PermissionMode::Ask),
            [pair("model", "opus"), pair("effort", "high")]
        );
    }

    #[test]
    fn does_not_bring_back_the_strict_mode_outside_ask() {
        assert_eq!(
            [
                wanted(&remembered("default"), "claude-code", PermissionMode::Agent),
                wanted(
                    &remembered("read-only"),
                    "codex",
                    PermissionMode::ApproveAll
                ),
            ],
            [
                vec![pair("model", "opus"), pair("effort", "high")],
                vec![pair("model", "opus"), pair("effort", "high")],
            ]
        );
    }
}
