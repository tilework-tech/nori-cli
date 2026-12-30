//! The harness subagent strip: per-subagent live rows under one header per
//! harness, rendered above the composer.
//!
//! Harness subagents are not CLI sessions. The CLI cannot switch to, steer,
//! or close them, so this module never registers them anywhere; it only
//! reads the parent session's ACP session updates. CLI-managed delegated
//! sessions are shown by `delegation.rs` and the session list instead.
//!
//! When a subagent reaches a final state (done, failed, or cancelled), its
//! live row is removed and handed back to `ChatWidget` as a
//! [`CompletedSubagent`] so a single [`SubagentCompletionCell`] prints in the
//! transcript. Foreground rows whose outcome was never reported are dropped
//! silently at turn end; background subagents stay live across turn
//! boundaries until their final update arrives. A Claude background subagent
//! with no final update ends with the turn that launched it (see
//! [`HarnessSubagentStrip::settle_turn`]); a cancelled turn keeps it live.
//! Tool calls of a Claude background subagent show only in its row, so they
//! never split the parent's streamed answer.
//!
//! Antigravity reports only that a subagent was launched. Its rows say so and
//! show no timer, and they leave when the turn ends.

mod completion_cell;
mod detect;
mod render;
mod settled;

use std::collections::HashMap;
use std::collections::HashSet;
use std::time::Duration;
use std::time::Instant;

pub(crate) use completion_cell::SubagentCompletionCell;
use detect::ChildReport;
use detect::ChildState;
use detect::Event;
use detect::Signal;
use nori_protocol::acp::v1 as acp;

use crate::answer_guard::Clock;
use crate::tui::FrameRequester;

/// Maximum bytes kept for a single child's live ticker line.
const MAX_TICKER_BYTES: usize = 256;

/// A subagent that just reached a final state and should print one transcript
/// completion cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompletedSubagent {
    pub(crate) label: Option<String>,
    pub(crate) task: Option<String>,
    pub(crate) state: ChildState,
    pub(crate) elapsed: Duration,
    pub(crate) reply: Option<String>,
}

/// What [`HarnessSubagentStrip::observe`] produced for `ChatWidget`.
#[derive(Debug, Default)]
pub(crate) struct ObserveOutcome {
    /// Whether the strip's rendered rows changed and need a redraw.
    pub(crate) changed: bool,
    /// When `Some(call_id)`, this update belongs to a tracked subagent launch
    /// or lifecycle tool call whose raw `ClientToolCell` should be suppressed
    /// so the transcript never shows a duplicate cell.
    pub(crate) suppress_tool_call: Option<String>,
    /// When `true`, this update is a child-attributed message/thought chunk
    /// that drives the live ticker and must not stream into the parent answer.
    pub(crate) suppress_chunk: bool,
    /// Subagents that finished on this update and need a completion history cell.
    pub(crate) completed: Vec<CompletedSubagent>,
}

pub(crate) struct HarnessSubagentStrip {
    harness: String,
    frame_requester: FrameRequester,
    animations_enabled: bool,
    clock: Clock,
    /// Tool calls announced that may still report on a subagent, without their
    /// content or full output. Finished ordinary calls are dropped.
    calls: HashMap<String, acp::ToolCall>,
    /// Launch/lifecycle tool call IDs whose raw `ClientToolCell` is suppressed.
    suppressed_calls: HashMap<String, String>,
    /// The subagent each child tool call belongs to, from its first tagged event.
    call_parents: HashMap<String, String>,
    /// Live rows, kept in insertion (start-time) order.
    children: Vec<Child>,
    /// Subagents a turn ended without a report, which may still be running.
    settled: HashMap<String, settled::SettledChild>,
    /// Counts of children settled during the current turn, shown in the header
    /// while at least one live row remains.
    settled_done: i32,
    settled_failed: i32,
    settled_cancelled: i32,
}

struct Child {
    key: String,
    label: Option<String>,
    task: Option<String>,
    /// Working or launched; a child that reaches an end leaves the strip.
    state: ChildState,
    activity: Option<String>,
    activity_from_chunk: bool,
    background: bool,
    /// Launched by a harness that holds the launching turn open until it settles.
    settles_with_turn: bool,
    launched_this_turn: bool,
    started_at: Instant,
}

impl HarnessSubagentStrip {
    pub(crate) fn new(
        harness: String,
        frame_requester: FrameRequester,
        animations_enabled: bool,
        clock: Clock,
    ) -> Self {
        Self {
            harness,
            frame_requester,
            animations_enabled,
            clock,
            calls: HashMap::new(),
            suppressed_calls: HashMap::new(),
            call_parents: HashMap::new(),
            children: Vec::new(),
            settled: HashMap::new(),
            settled_done: 0,
            settled_failed: 0,
            settled_cancelled: 0,
        }
    }

    pub(crate) fn set_harness(&mut self, harness: String) {
        self.harness = harness;
    }

    #[cfg(test)]
    fn tracked_calls(&self) -> usize {
        self.calls.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.children.is_empty()
    }

    /// Drops foreground subagents at a turn boundary while keeping explicit
    /// background subagents alive until their final update arrives.
    pub(crate) fn on_turn_boundary(&mut self) -> bool {
        let had_any = !self.children.is_empty();
        self.children.retain(|child| child.background);
        for child in &mut self.children {
            child.launched_this_turn = false;
        }
        self.settled_done = 0;
        self.settled_failed = 0;
        self.settled_cancelled = 0;

        if self.children.is_empty() && self.settled.is_empty() {
            self.calls.clear();
            self.suppressed_calls.clear();
            self.call_parents.clear();
        } else {
            let live_keys: HashSet<&str> = self
                .children
                .iter()
                .map(|child| child.key.as_str())
                .chain(self.settled.keys().map(String::as_str))
                .collect();
            self.call_parents
                .retain(|_, parent| live_keys.contains(parent.as_str()));
            self.suppressed_calls
                .retain(|_, owner| live_keys.contains(owner.as_str()));
            let kept_calls: HashSet<String> = self
                .suppressed_calls
                .keys()
                .cloned()
                .chain(self.call_parents.keys().cloned())
                .chain(self.children.iter().map(|child| child.key.clone()))
                .collect();
            self.calls.retain(|id, _| kept_calls.contains(id));
        }
        had_any
    }

    /// Folds one session update in. Returns redraw status, suppression hint,
    /// and any subagents that reached a final state.
    pub(crate) fn observe(&mut self, update: &acp::SessionUpdate) -> ObserveOutcome {
        match update {
            acp::SessionUpdate::AgentMessageChunk(chunk) => {
                return self.observe_chunk(chunk, false);
            }
            acp::SessionUpdate::AgentThoughtChunk(chunk) => {
                return self.observe_chunk(chunk, true);
            }
            acp::SessionUpdate::ToolCall(_) | acp::SessionUpdate::ToolCallUpdate(_) => {}
            _ => return ObserveOutcome::default(),
        }

        let (call_id, announced, call, event_created, event_fresh_input, event_live) = match update
        {
            acp::SessionUpdate::ToolCall(tool_call) => {
                let call =
                    acp::ToolCall::new(tool_call.tool_call_id.clone(), tool_call.title.clone())
                        .kind(tool_call.kind)
                        .status(tool_call.status)
                        .raw_input(tool_call.raw_input.clone())
                        .raw_output(lean_output(tool_call.raw_output.as_ref()))
                        .meta(tool_call.meta.clone());
                (
                    tool_call.tool_call_id.to_string(),
                    true,
                    call,
                    true,
                    true,
                    true,
                )
            }
            acp::SessionUpdate::ToolCallUpdate(update) => {
                let call_id = update.tool_call_id.to_string();
                let tracked = self.calls.remove(&call_id);
                let announced = tracked.is_some();
                let mut call = tracked.unwrap_or_else(|| {
                    acp::ToolCall::new(update.tool_call_id.clone(), String::new())
                });
                let fields = &update.fields;
                call.update(
                    acp::ToolCallUpdateFields::new()
                        .kind(fields.kind)
                        .status(fields.status)
                        .title(fields.title.clone())
                        .raw_input(fields.raw_input.clone())
                        .raw_output(lean_output(fields.raw_output.as_ref())),
                );
                if let Some(meta) = &update.meta {
                    crate::presentation::tool_details::merge_meta(&mut call.meta, meta);
                }
                // An untracked call's status is only known when this event states it.
                let status = if announced {
                    Some(call.status)
                } else {
                    fields.status
                };
                let live = matches!(
                    status,
                    Some(acp::ToolCallStatus::Pending | acp::ToolCallStatus::InProgress)
                );
                (
                    call_id,
                    announced,
                    call,
                    false,
                    fields.raw_input.is_some(),
                    live,
                )
            }
            _ => unreachable!("handled above"),
        };

        let (event_content, event_raw_output) = match update {
            acp::SessionUpdate::ToolCall(tc) => {
                (Some(tc.content.as_slice()), tc.raw_output.as_ref())
            }
            acp::SessionUpdate::ToolCallUpdate(upd) => (
                upd.fields.content.as_deref(),
                upd.fields.raw_output.as_ref(),
            ),
            _ => (None, None),
        };
        let event = Event {
            created: event_created,
            fresh_input: event_fresh_input,
            live: event_live,
            content: event_content,
            raw_output: event_raw_output,
        };

        let remembered = self.call_parents.get(&call_id).map(String::as_str);
        let signal = detect::classify(&call, event, remembered);
        let finished = matches!(
            call.status,
            acp::ToolCallStatus::Completed | acp::ToolCallStatus::Failed
        );

        let mut outcome = ObserveOutcome::default();
        let was_suppressed = self.suppressed_calls.contains_key(&call_id);

        let keep_call = match &signal {
            Signal::Child(report) => {
                let keep = announced && !report.state.is_terminal();
                let suppress = announced || was_suppressed || self.has_child(&report.key);
                // A call that reports an end before it finishes (Codex's
                // "Complete subagent") stays hidden through its own completion.
                if keep || report.background || (suppress && !finished) {
                    self.suppressed_calls
                        .insert(call_id.clone(), report.key.clone());
                } else if was_suppressed {
                    self.suppressed_calls.remove(&call_id);
                }
                if suppress {
                    outcome.suppress_tool_call = Some(call_id.clone());
                }
                keep || (announced && report.background)
            }
            Signal::Children(reports) => {
                if !reports.is_empty() {
                    if let Some(first) = reports.first() {
                        self.suppressed_calls
                            .insert(call_id.clone(), first.key.clone());
                    }
                    outcome.suppress_tool_call = Some(call_id.clone());
                }
                announced && !finished
            }
            Signal::Handback { child, .. } => {
                if self.has_child(child) || self.settled.contains_key(child) || was_suppressed {
                    self.suppressed_calls.insert(call_id.clone(), child.clone());
                    outcome.suppress_tool_call = Some(call_id.clone());
                }
                announced && !finished
            }
            Signal::Activity { child, .. } => {
                // Only a Claude background child (one whose launching turn is
                // held for it) runs beside the parent's streamed answer.
                let beside_parent = self.settled.contains_key(child)
                    || self
                        .children
                        .iter()
                        .any(|live| &live.key == child && live.settles_with_turn);
                if beside_parent {
                    self.suppressed_calls.insert(call_id.clone(), child.clone());
                    outcome.suppress_tool_call = Some(call_id.clone());
                } else if was_suppressed {
                    outcome.suppress_tool_call = Some(call_id.clone());
                }
                announced && !finished
            }
            Signal::None => {
                if was_suppressed {
                    outcome.suppress_tool_call = Some(call_id.clone());
                    if finished {
                        self.suppressed_calls.remove(&call_id);
                    }
                }
                announced && !finished
            }
        };

        if keep_call {
            self.calls.insert(call_id.clone(), call);
        }

        match signal {
            Signal::Child(report) => {
                if let Some(done) = self.apply(report, announced, &mut outcome.changed) {
                    outcome.completed.push(done);
                }
            }
            Signal::Children(reports) => {
                let mut completed_with_order: Vec<(usize, CompletedSubagent)> = Vec::new();
                for report in reports {
                    let order = self
                        .children
                        .iter()
                        .position(|c| c.key == report.key)
                        .unwrap_or(usize::MAX);
                    if let Some(done) = self.apply(report, announced, &mut outcome.changed) {
                        completed_with_order.push((order, done));
                    }
                }
                completed_with_order.sort_by_key(|(order, _)| *order);
                outcome
                    .completed
                    .extend(completed_with_order.into_iter().map(|(_, done)| done));
            }
            Signal::Handback {
                child,
                delivered,
                failed,
                report,
            } => {
                if delivered && let Some(done) = self.finish_settled(&child, report.clone()) {
                    outcome.changed = true;
                    outcome.completed.push(done);
                } else if delivered {
                    let done = ChildReport {
                        key: child,
                        label: None,
                        task: None,
                        state: ChildState::Done,
                        background: false,
                        settles_with_turn: false,
                        reply: report,
                    };
                    if let Some(done) = self.apply(done, false, &mut outcome.changed) {
                        outcome.completed.push(done);
                    }
                } else if !failed {
                    outcome.changed = self.apply_activity(
                        Some(call_id),
                        child,
                        "handing back its report".to_string(),
                        true,
                        None,
                        false,
                    );
                }
            }
            Signal::Activity {
                child,
                title,
                live,
                child_title,
                append_chunk,
            } => {
                outcome.changed = self.apply_activity(
                    Some(call_id),
                    child,
                    title,
                    live,
                    child_title,
                    append_chunk,
                );
            }
            Signal::None => {}
        }

        if self.children.is_empty() {
            self.settled_done = 0;
            self.settled_failed = 0;
            self.settled_cancelled = 0;
        }
        outcome
    }

    fn observe_chunk(&mut self, chunk: &acp::ContentChunk, is_thought: bool) -> ObserveOutcome {
        let Signal::Activity {
            child,
            title,
            live,
            child_title,
            append_chunk,
        } = detect::classify_chunk(chunk, is_thought)
        else {
            return ObserveOutcome::default();
        };
        let changed = self.apply_activity(None, child, title, live, child_title, append_chunk);
        ObserveOutcome {
            changed,
            suppress_tool_call: None,
            suppress_chunk: true,
            completed: Vec::new(),
        }
    }

    fn has_child(&self, key: &str) -> bool {
        self.children.iter().any(|child| child.key == key)
    }

    /// Applies a reported state. Only a live report from a call announced
    /// in this turn may add a subagent, so late updates cannot revive one.
    fn apply(
        &mut self,
        report: ChildReport,
        may_create: bool,
        changed: &mut bool,
    ) -> Option<CompletedSubagent> {
        let position = self
            .children
            .iter()
            .position(|child| child.key == report.key);
        let may_add = may_create && !report.state.is_terminal();
        if position.is_none() && !may_add {
            return None;
        }
        *changed = true;
        if report.state.is_terminal() {
            let idx = position?;
            let child = self.children.remove(idx);
            let elapsed = completion_cell::elapsed_since(self.clock.now(), child.started_at);
            self.call_parents.retain(|_, parent| parent != &child.key);
            self.calls.remove(&child.key);
            match report.state {
                ChildState::Done => self.settled_done += 1,
                ChildState::Failed => self.settled_failed += 1,
                ChildState::Cancelled => self.settled_cancelled += 1,
                ChildState::Working | ChildState::Launched | ChildState::Unreported => {}
            }
            return Some(CompletedSubagent {
                label: report.label.or(child.label),
                task: report.task.or(child.task),
                state: report.state,
                elapsed,
                reply: report.reply,
            });
        }

        match position {
            Some(idx) => {
                let child = &mut self.children[idx];
                child.state = report.state;
                if report.label.is_some() {
                    child.label = report.label;
                }
                if report.task.is_some() {
                    child.task = report.task;
                }
                if report.background {
                    child.background = true;
                }
                if report.settles_with_turn {
                    child.settles_with_turn = true;
                }
            }
            None => self.children.push(Child {
                key: report.key,
                label: report.label,
                task: report.task,
                state: report.state,
                activity: None,
                activity_from_chunk: false,
                background: report.background,
                settles_with_turn: report.settles_with_turn,
                launched_this_turn: true,
                started_at: self.clock.now(),
            }),
        }
        None
    }

    fn apply_activity(
        &mut self,
        call_id: Option<String>,
        child_key: String,
        title: String,
        live: bool,
        child_title: Option<String>,
        append_chunk: bool,
    ) -> bool {
        if !self.has_child(&child_key) {
            // Only a harness that names its child sessions announces a child
            // through its activity; other activity needs a known launch.
            let Some(task) = child_title else {
                return false;
            };
            let mut created = false;
            self.apply(
                ChildReport {
                    key: child_key.clone(),
                    label: None,
                    task: Some(task),
                    state: ChildState::Working,
                    background: false,
                    settles_with_turn: false,
                    reply: None,
                },
                live,
                &mut created,
            );
            if !created {
                return false;
            }
        }
        if let Some(call_id) = call_id {
            self.call_parents.insert(call_id, child_key.clone());
        }
        let Some(child) = self
            .children
            .iter_mut()
            .find(|child| child.key == child_key)
        else {
            return false;
        };
        if append_chunk {
            update_chunk_ticker(child, &title);
        } else if !title.is_empty() {
            child.activity = Some(cap_ticker(&title));
            child.activity_from_chunk = false;
        }
        true
    }
}

fn update_chunk_ticker(child: &mut Child, delta: &str) {
    // Keep the last non-empty line when a delta contains newlines.
    if let Some((before_last, last)) = delta.rsplit_once('\n') {
        let chosen = if !last.trim().is_empty() {
            last
        } else {
            before_last
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("")
        };
        if !chosen.trim().is_empty() {
            child.activity = Some(cap_ticker(chosen));
            child.activity_from_chunk = true;
        }
        return;
    }
    if child.activity_from_chunk
        && let Some(existing) = child.activity.as_mut()
    {
        existing.push_str(delta);
        if existing.len() > MAX_TICKER_BYTES {
            *existing = cap_ticker(existing);
        }
    } else {
        child.activity = Some(cap_ticker(delta));
        child.activity_from_chunk = true;
    }
}

fn cap_ticker(text: &str) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.len() <= MAX_TICKER_BYTES {
        return single;
    }
    let mut end = MAX_TICKER_BYTES;
    while !single.is_char_boundary(end) {
        end -= 1;
    }
    single[..end].to_string()
}

/// Keeps only `rawOutput.metadata`, the one part of a tool's output that
/// identifies a subagent.
fn lean_output(output: Option<&serde_json::Value>) -> Option<serde_json::Value> {
    let metadata = output?.get("metadata")?;
    Some(serde_json::json!({ "metadata": metadata }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::renderable::Renderable;
    use pretty_assertions::assert_eq;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    fn update(value: serde_json::Value) -> acp::SessionUpdate {
        serde_json::from_value(value).expect("session update")
    }

    /// A long turn of ordinary tool calls with large output keeps nothing
    /// once each call finishes.
    #[test]
    fn finished_ordinary_tool_calls_are_not_retained() {
        let mut strip = HarnessSubagentStrip::new(
            "Claude Code".into(),
            FrameRequester::test_dummy(),
            false,
            Clock::system(),
        );
        let output = "x".repeat(64 * 1024);
        for n in 0..200 {
            let id = format!("call-{n}");
            strip.observe(&update(serde_json::json!({
                "sessionUpdate": "tool_call", "toolCallId": id, "kind": "execute",
                "title": "cat big.log", "status": "in_progress", "rawInput": {"command": "cat big.log"}
            })));
            strip.observe(&update(serde_json::json!({
                "sessionUpdate": "tool_call_update", "toolCallId": id, "status": "completed",
                "content": [{"type": "content", "content": {"type": "text", "text": output}}],
                "rawOutput": {"output": output}
            })));
        }

        assert_eq!(strip.tracked_calls(), 0);
        assert!(strip.is_empty());
    }

    /// Completed subagents drop their metadata and do not retain their replies
    /// inside the strip after `observe` returns them.
    #[test]
    fn completed_subagents_are_not_retained_in_strip() {
        let mut strip = HarnessSubagentStrip::new(
            "Claude Code".into(),
            FrameRequester::test_dummy(),
            false,
            Clock::system(),
        );
        let reply = "r".repeat(64 * 1024);
        strip.observe(&update(serde_json::json!({
            "sessionUpdate": "tool_call", "toolCallId": "toolu_big", "kind": "think",
            "title": "Big report", "status": "pending",
            "rawInput": {"description": "Big report", "subagent_type": "Explore"},
            "_meta": {"claudeCode": {"toolName": "Agent"}}
        })));
        let outcome = strip.observe(&update(serde_json::json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "toolu_big", "status": "completed",
            "content": [{"type": "content", "content": {"type": "text", "text": reply}}],
            "_meta": {"claudeCode": {"toolName": "Agent"}}
        })));

        assert_eq!(outcome.completed.len(), 1);
        assert_eq!(strip.tracked_calls(), 0);
        assert!(strip.is_empty());
    }

    /// Only a subagent known to be working animates. One that was merely
    /// launched may have ended, so its row asks for no redraws.
    #[test]
    fn launched_rows_stay_still_while_working_rows_animate() {
        let requests_a_frame = |harness: &str, launch: serde_json::Value| {
            let (frame_requester, mut frames) = FrameRequester::test_channel();
            let mut strip =
                HarnessSubagentStrip::new(harness.into(), frame_requester, true, Clock::system());
            strip.observe(&update(launch));
            assert!(!strip.is_empty(), "{harness} shows a row");

            let area = Rect::new(0, 0, 60, strip.desired_height(60));
            strip.render(area, &mut Buffer::empty(area));
            frames.try_recv().is_ok()
        };

        assert!(requests_a_frame(
            "Claude Code",
            serde_json::json!({
                "sessionUpdate": "tool_call", "toolCallId": "toolu_1", "kind": "think",
                "title": "Map the router", "status": "pending",
                "rawInput": {"description": "Map the router", "subagent_type": "Explore"},
                "_meta": {"claudeCode": {"toolName": "Agent"}}
            })
        ));
        assert!(!requests_a_frame(
            "Antigravity",
            serde_json::json!({
                "sessionUpdate": "tool_call", "toolCallId": "call_1", "kind": "other",
                "title": "Run invoke_subagent", "status": "in_progress",
                "rawInput": {"Prompt": "Map the router.", "TypeName": "self"}
            })
        ));
    }
}
