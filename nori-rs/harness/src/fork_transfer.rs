//! Portable history for a fork that continues on a different ACP agent.
//!
//! ACP session IDs and cursors belong to the agent that issued them, so a
//! fork onto another agent starts a new session there. This module turns the
//! source transcript into a bounded, labelled record of what the user could
//! see, which the child receives ahead of its first prompt.

use nori_protocol::AcpEvent;
use nori_protocol::SessionEvent;
use nori_protocol::acp::v1 as acp;

use crate::transcript::Transcript;
use crate::transcript::TranscriptRecord;

const FOOTER: &str = "[End of the fork record.]\n";
/// Last sentence of the fixed header, used to find where an inherited
/// record's turns begin.
const HEADER_END: &str = "Permissions in this session start fresh.";
const SHORTENED: &str = " [...shortened]";
/// Room kept for the omitted-turns line, whose length depends on the count.
const HEADER_SLACK: i64 = 96;

/// Size limits for the carried record.
#[derive(Debug, Clone, Copy)]
pub struct TransferLimits {
    /// Upper bound for the whole record, in characters.
    pub max_chars: i64,
    /// Upper bound for any single message or note, in characters.
    pub max_item_chars: i64,
}

impl Default for TransferLimits {
    fn default() -> Self {
        Self {
            max_chars: 48_000,
            max_item_chars: 8_000,
        }
    }
}

/// The record a child session receives, with counts for the user-facing
/// notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkTransfer {
    /// Text placed ahead of the child's first prompt.
    pub context: String,
    /// Completed turns included in `context`.
    pub turns_carried: i64,
    /// Completed turns left out to stay within the limits.
    pub turns_omitted: i64,
    /// The source's last turn had not finished and was left out.
    pub unfinished_turn_omitted: bool,
}

/// Why no record could be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransferError {
    #[error("the source conversation has no finished turns to carry")]
    NothingToCarry,
    #[error("the limits are too small to hold the fork record's header")]
    LimitsTooSmall,
}

/// Build the record of `transcript` for a child on another agent.
///
/// Only finished turns are carried: everything up to the last prompt the
/// agent answered (including a stop). Turns after it, such as a busy turn
/// and any follow-up injected into it, are left out. A record this
/// transcript itself received is passed on when it fits, keeping its turn
/// numbers.
pub fn build_fork_transfer(
    transcript: &Transcript,
    source_agent: &str,
    limits: TransferLimits,
) -> Result<ForkTransfer, TransferError> {
    let (turns, unfinished_turn_omitted) = read_turns(transcript);
    let inherited = read_inherited(transcript);
    if turns.is_empty() && inherited.is_none() {
        return Err(TransferError::NothingToCarry);
    }

    let header_estimate = char_len(&header(source_agent, 0));
    let mut room = limits.max_chars - header_estimate - HEADER_SLACK - char_len(FOOTER);
    if room <= char_len(SHORTENED) {
        return Err(TransferError::LimitsTooSmall);
    }
    let offset = inherited
        .as_ref()
        .map_or(0, |inherited| inherited.last_turn);
    let mut kept = Vec::new();
    for (index, turn) in turns.iter().enumerate().rev() {
        let rendered = render_turn(offset + index as i64 + 1, turn, limits.max_item_chars);
        let len = char_len(&rendered);
        if len <= room {
            room -= len;
            kept.push(rendered);
        } else if kept.is_empty() {
            kept.push(keep_end(&rendered, room));
            room = 0;
            break;
        } else {
            break;
        }
    }
    kept.reverse();
    let own_omitted = turns.len() as i64 - kept.len() as i64;

    let mut earlier = String::new();
    let mut inherited_carried = 0;
    if let Some(inherited) = inherited.filter(|_| own_omitted == 0) {
        let whole = inherited.intro(inherited.first_turn);
        if char_len(&whole) + char_len(&inherited.body) <= room {
            inherited_carried = inherited.last_turn - inherited.first_turn + 1;
            earlier = format!("{whole}{}", inherited.body);
        } else if room - char_len(&whole) > char_len(SHORTENED) * 4 {
            let body = keep_end(&inherited.body, room - char_len(&whole));
            let first_kept = body.lines().find_map(turn_number);
            if let Some(first_kept) = first_kept {
                inherited_carried = inherited.last_turn - first_kept + 1;
            }
            let intro = inherited.intro(first_kept.unwrap_or(inherited.last_turn + 1));
            earlier = format!("{intro}{body}");
        }
    }
    let turns_carried = inherited_carried + kept.len() as i64;
    let turns_omitted = offset - inherited_carried + own_omitted;

    let mut context = header(source_agent, turns_omitted);
    context.push_str(&earlier);
    for turn in kept {
        context.push_str(&turn);
    }
    context.push_str(FOOTER);

    Ok(ForkTransfer {
        context,
        turns_carried,
        turns_omitted,
        unfinished_turn_omitted,
    })
}

/// The turns of a record this transcript itself received, without that
/// record's own header and footer. Turn numbers are kept, so they continue
/// across generations.
struct Inherited {
    agent: String,
    body: String,
    first_turn: i64,
    last_turn: i64,
}

impl Inherited {
    fn intro(&self, first: i64) -> String {
        let agent = &self.agent;
        let last = self.last_turn;
        if first > last {
            format!(
                "\nPart of an earlier conversation with {agent} was carried into that conversation:\n"
            )
        } else if first == last {
            format!(
                "\nTurn {first} was carried into that conversation from an earlier one with {agent}.\n"
            )
        } else {
            format!(
                "\nTurns {first} to {last} were carried into that conversation from an earlier one with {agent}.\n"
            )
        }
    }
}

fn read_inherited(transcript: &Transcript) -> Option<Inherited> {
    let fork = transcript.meta.fork.as_ref()?;
    let context = fork.carried_context.as_deref()?;
    let start = match context.find(HEADER_END) {
        Some(index) => index + HEADER_END.len(),
        None => context.find("[Turn ").unwrap_or(0),
    };
    let mut body = String::new();
    let mut numbers = Vec::new();
    for line in context[start..].lines() {
        let header_rest = body.is_empty()
            && (line.trim().is_empty() || line.ends_with("left out to keep this record short."));
        if header_rest || line.starts_with("[End of the fork record") {
            continue;
        }
        numbers.extend(turn_number(line));
        body.push_str(line);
        body.push('\n');
    }
    let last_turn = numbers
        .iter()
        .copied()
        .max()
        .unwrap_or(0)
        .max(fork.turns_carried + fork.turns_omitted);
    let first_turn = numbers.first().copied().unwrap_or(fork.turns_omitted + 1);
    Some(Inherited {
        agent: fork
            .source_agent
            .clone()
            .unwrap_or_else(|| "another agent".to_string()),
        body,
        first_turn,
        last_turn,
    })
}

fn turn_number(line: &str) -> Option<i64> {
    line.strip_prefix("[Turn ")?.strip_suffix(']')?.parse().ok()
}

/// The entries of a parent transcript up to its last finished turn: an
/// unfinished last turn, with any pending request in it, is left out.
pub(crate) fn finished_history(
    mut entries: Vec<crate::transcript::TranscriptEntry>,
) -> Vec<crate::transcript::TranscriptEntry> {
    use crate::transcript::TranscriptEntry;
    let last_finish = entries.iter().rposition(|entry| match entry {
        TranscriptEntry::Assistant(_) => true,
        TranscriptEntry::SessionEvent(event) => matches!(
            event.event,
            SessionEvent::Acp(AcpEvent::Response {
                response: Ok(acp::AgentResponse::PromptResponse(_)),
                ..
            })
        ),
        TranscriptEntry::SessionMeta(_)
        | TranscriptEntry::User(_)
        | TranscriptEntry::ClientEvent(_)
        | TranscriptEntry::ToolCall(_)
        | TranscriptEntry::ToolResult(_)
        | TranscriptEntry::PatchApply(_) => false,
    });
    let from = last_finish.map_or(0, |index| index + 1);
    if let Some(cut) = entries[from..]
        .iter()
        .position(|entry| matches!(entry, TranscriptEntry::User(_)))
    {
        entries.truncate(from + cut);
    }
    entries
}

struct Turn {
    user: String,
    items: Vec<Item>,
    /// The last text item is still being streamed as one message.
    text_open: bool,
}

enum Item {
    Text(String),
    Tool {
        id: String,
        title: String,
        status: acp::ToolCallStatus,
    },
}

impl Turn {
    fn push_text(&mut self, text: &str) {
        match self.items.last_mut() {
            Some(Item::Text(existing)) if self.text_open => existing.push_str(text),
            Some(Item::Text(_)) | Some(Item::Tool { .. }) | None => {
                self.items.push(Item::Text(text.to_string()));
            }
        }
        self.text_open = true;
    }

    fn tool_mut(&mut self, wanted: &str) -> Option<(&mut String, &mut acp::ToolCallStatus)> {
        self.items.iter_mut().find_map(|item| match item {
            Item::Tool { id, title, status } if id == wanted => Some((title, status)),
            Item::Tool { .. } | Item::Text(_) => None,
        })
    }
}

/// The finished turns of `transcript`, and whether any turn after the last
/// answered prompt was left out.
fn read_turns(transcript: &Transcript) -> (Vec<Turn>, bool) {
    let mut turns: Vec<Turn> = Vec::new();
    let mut finished = 0;
    for record in transcript.records() {
        if let TranscriptRecord::User { content } = record {
            turns.push(Turn {
                user: content.to_string(),
                items: Vec::new(),
                text_open: false,
            });
            continue;
        }
        let count = turns.len();
        let Some(turn) = turns.last_mut() else {
            continue;
        };
        match record {
            TranscriptRecord::User { .. } => {}
            TranscriptRecord::Thinking { .. } => turn.text_open = false,
            TranscriptRecord::Assistant { content } => {
                turn.push_text(content);
                turn.text_open = false;
                finished = count;
            }
            TranscriptRecord::SessionEvent(event) => {
                if read_event(turn, event) {
                    finished = count;
                }
            }
        }
    }
    let unfinished = turns.len() > finished;
    turns.truncate(finished);
    (turns, unfinished)
}

/// Apply `event` to `turn`; true when it answers the turn's prompt.
fn read_event(turn: &mut Turn, event: &SessionEvent) -> bool {
    match event {
        SessionEvent::Acp(AcpEvent::Notification(acp::AgentNotification::SessionNotification(
            notification,
        ))) => match &notification.update {
            acp::SessionUpdate::AgentMessageChunk(chunk) => {
                if let acp::ContentBlock::Text(text) = &chunk.content {
                    turn.push_text(&text.text);
                }
            }
            acp::SessionUpdate::AgentThoughtChunk(_) | acp::SessionUpdate::Plan(_) => {
                turn.text_open = false;
            }
            acp::SessionUpdate::ToolCall(call) => {
                turn.text_open = false;
                let id = call.tool_call_id.to_string();
                if let Some((title, status)) = turn.tool_mut(&id) {
                    *title = call.title.clone();
                    *status = call.status;
                } else {
                    turn.items.push(Item::Tool {
                        id,
                        title: call.title.clone(),
                        status: call.status,
                    });
                }
            }
            acp::SessionUpdate::ToolCallUpdate(update) => {
                turn.text_open = false;
                if let Some((title, status)) = turn.tool_mut(&update.tool_call_id.to_string()) {
                    if let Some(new_title) = &update.fields.title {
                        *title = new_title.clone();
                    }
                    if let Some(new_status) = update.fields.status {
                        *status = new_status;
                    }
                }
            }
            _ => {}
        },
        SessionEvent::Acp(AcpEvent::Response {
            response: Ok(acp::AgentResponse::PromptResponse(_)),
            ..
        }) => return true,
        SessionEvent::Acp(AcpEvent::Request { .. }) => turn.text_open = false,
        SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
    }
    false
}

fn header(source_agent: &str, turns_omitted: i64) -> String {
    let source_agent = if source_agent.is_empty() {
        "an unrecorded agent"
    } else {
        source_agent
    };
    let mut header = format!(
        "[Nori fork record]\n\
         This session continues a conversation the user had in an earlier session with {source_agent}. \
         The record below is reconstructed from that conversation's visible messages; it is not a \
         replay of the other agent's session. It leaves out that agent's private reasoning, tool \
         output, and any approvals the user gave it. Tool calls listed below already ran, failed, \
         or stopped in the earlier session: treat them as history and do not repeat them unless \
         the user asks. Permissions in this session start fresh.\n"
    );
    match turns_omitted {
        0 => {}
        1 => header.push_str("1 earlier turn was left out to keep this record short.\n"),
        _ => header.push_str(&format!(
            "{turns_omitted} earlier turns were left out to keep this record short.\n"
        )),
    }
    header
}

fn render_turn(number: i64, turn: &Turn, max_item_chars: i64) -> String {
    let mut out = format!(
        "\n[Turn {number}]\nUser: {}\n",
        indent(&shorten(&turn.user, max_item_chars))
    );
    for item in &turn.items {
        match item {
            Item::Text(text) => {
                out.push_str(&format!(
                    "Agent: {}\n",
                    indent(&shorten(text, max_item_chars))
                ));
            }
            Item::Tool { title, status, .. } => {
                let outcome = match status {
                    acp::ToolCallStatus::Completed => "completed",
                    acp::ToolCallStatus::Failed => "failed",
                    acp::ToolCallStatus::Pending | acp::ToolCallStatus::InProgress => {
                        "did not finish"
                    }
                    // Statuses added by later ACP versions have no known outcome.
                    _ => "status unknown",
                };
                out.push_str(&format!(
                    "  (earlier tool call, {outcome}: {})\n",
                    indent(&shorten(title, max_item_chars))
                ));
            }
        }
    }
    out
}

/// Indent every line after the first, so a message line never reads as a
/// turn marker.
fn indent(text: &str) -> String {
    text.replace('\n', "\n  ")
}

fn char_len(text: &str) -> i64 {
    text.chars().count() as i64
}

/// Cut `text` to at most `max` characters from its start, marking the cut
/// and keeping the ending, where an answer usually concludes.
fn keep_end(text: &str, max: i64) -> String {
    let total = char_len(text);
    if total <= max {
        return text.to_string();
    }
    let keep = (max - char_len(SHORTENED)).max(0);
    let skip = usize::try_from(total - keep).unwrap_or(0);
    let mut out = SHORTENED.trim_start().to_string();
    out.push(' ');
    out.extend(text.chars().skip(skip));
    out
}

/// Cut `text` to at most `max` characters, marking the cut.
fn shorten(text: &str, max: i64) -> String {
    if char_len(text) <= max {
        return text.to_string();
    }
    let keep = (max - char_len(SHORTENED)).max(0);
    let mut out: String = text.chars().take(keep as usize).collect();
    out.push_str(SHORTENED);
    out
}

#[cfg(test)]
#[path = "fork_transfer_tests.rs"]
mod tests;
