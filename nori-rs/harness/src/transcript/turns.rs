//! Completed user turns and the exclusive end of each transcript prefix.
use super::Transcript;
use super::TranscriptEntry;
use nori_protocol::AcpEvent;
use nori_protocol::NoriEvent;
use nori_protocol::SessionEvent;
use nori_protocol::acp::v1 as acp;

pub(crate) fn boundaries<'a>(
    entries: impl Iterator<Item = &'a TranscriptEntry>,
) -> Vec<(usize, String)> {
    let mut turns = Vec::new();
    let mut pending = None;
    let mut replay = false;
    let mut answered = false;
    for (i, entry) in entries.enumerate() {
        match entry {
            TranscriptEntry::User(user) => pending = Some(user.content.clone()),
            TranscriptEntry::Assistant(_) => {
                if let Some(prompt) = pending.take() {
                    turns.push((i + 1, prompt));
                }
            }
            TranscriptEntry::SessionEvent(item) if !item.historical_evidence => match &item.event {
                SessionEvent::Nori(NoriEvent::ReplayStarted(_)) => replay = true,
                SessionEvent::Nori(NoriEvent::ReplayFinished) => {
                    if answered && let Some(prompt) = pending.take() {
                        turns.push((i + 1, prompt));
                    }
                    replay = false;
                    answered = false;
                }
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::AgentNotification::SessionNotification(n),
                )) if replay => match &n.update {
                    acp::SessionUpdate::UserMessageChunk(chunk) => {
                        if answered && let Some(prompt) = pending.take() {
                            turns.push((i, prompt));
                        }
                        answered = false;
                        if let acp::ContentBlock::Text(text) = &chunk.content {
                            pending.get_or_insert_with(String::new).push_str(&text.text);
                        }
                    }
                    acp::SessionUpdate::AgentMessageChunk(_) => answered = true,
                    _ => {}
                },
                SessionEvent::Acp(AcpEvent::Response {
                    response: Ok(acp::AgentResponse::PromptResponse(_)),
                    ..
                }) => {
                    if let Some(prompt) = pending.take() {
                        turns.push((i + 1, prompt));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    turns
}

impl Transcript {
    /// Prompt labels in the same one-based order used by historical forks.
    pub fn settled_turns(&self) -> Vec<String> {
        boundaries(self.entries.iter().map(|line| &line.entry))
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    }
}

/// Close a replay cut between two messages so another branch can still
/// recognize the last inherited turn.
pub(crate) fn truncate_at(
    lines: &mut Vec<super::types::TranscriptLine>,
    turn: usize,
) -> anyhow::Result<Option<super::ForkPoint>> {
    let turns = boundaries(lines.iter().map(|line| &line.entry));
    anyhow::ensure!(turn > 0 && turn <= turns.len(), "Select a completed turn");
    lines.truncate(turns[turn - 1].0);
    let point = lines.last().and_then(|line| match &line.entry {
        TranscriptEntry::SessionEvent(entry) => entry.fork_point.clone(),
        _ => None,
    });
    let in_replay = lines
        .iter()
        .rev()
        .find_map(|line| match &line.entry {
            TranscriptEntry::SessionEvent(entry) if !entry.historical_evidence => match entry.event
            {
                SessionEvent::Nori(NoriEvent::ReplayStarted(_)) => Some(true),
                SessionEvent::Nori(NoriEvent::ReplayFinished) => Some(false),
                _ => None,
            },
            _ => None,
        })
        .unwrap_or(false);
    if in_replay {
        let mut end = super::SessionEventEntry::new(SessionEvent::Nori(NoriEvent::ReplayFinished));
        end.fork_point = point.clone();
        lines.push(super::types::TranscriptLine::new(
            TranscriptEntry::SessionEvent(end),
        ));
    }
    Ok(point)
}

/// Carry positions only along a matching prefix. Native replay has no prompt
/// response events and can use different chunk boundaries.
pub(super) fn restore_positions(saved: &Transcript, replay: &mut [TranscriptEntry]) {
    let old = boundaries(saved.entries.iter().map(|line| &line.entry));
    let new = boundaries(replay.iter());
    for ((source, prompt), (target, text)) in old.into_iter().zip(new) {
        if prompt != text {
            break;
        }
        if let TranscriptEntry::SessionEvent(item) = &saved.entries[source - 1].entry
            && let TranscriptEntry::SessionEvent(dest) = &mut replay[target - 1]
        {
            dest.fork_point.clone_from(&item.fork_point);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::SessionEventEntry;
    use crate::transcript::TranscriptLine;
    use pretty_assertions::assert_eq;

    #[test]
    fn selected_replay_turn_survives_a_second_fork_without_later_prompts() {
        let event = |event| {
            TranscriptLine::new(TranscriptEntry::SessionEvent(SessionEventEntry::new(event)))
        };
        let message = |text: &str, user| {
            let chunk =
                acp::ContentChunk::new(acp::ContentBlock::Text(acp::TextContent::new(text)));
            let update = if user {
                acp::SessionUpdate::UserMessageChunk(chunk)
            } else {
                acp::SessionUpdate::AgentMessageChunk(chunk)
            };
            event(SessionEvent::Acp(AcpEvent::Notification(
                acp::AgentNotification::SessionNotification(acp::SessionNotification::new(
                    "source", update,
                )),
            )))
        };
        let mut lines = vec![
            event(SessionEvent::Nori(NoriEvent::ReplayStarted(
                nori_protocol::ReplayStarted {
                    source: nori_protocol::ReplaySource::Agent,
                },
            ))),
            message("first", true),
            message("one", false),
            message("second", true),
            message("two", false),
            event(SessionEvent::Nori(NoriEvent::ReplayFinished)),
        ];
        truncate_at(&mut lines, 1).expect("first turn");
        assert_eq!(
            boundaries(lines.iter().map(|l| &l.entry)),
            vec![(4, "first".to_string())]
        );
        truncate_at(&mut lines, 1).expect("first turn again");
    }
}
