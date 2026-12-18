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
