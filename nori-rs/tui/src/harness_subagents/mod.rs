//! The harness subagent strip: one or two lines above the composer that list
//! the subagents the agent's own harness started during the current turn.
//!
//! Harness subagents are not CLI sessions. The CLI cannot switch to, steer,
//! or close them, so this module never registers them anywhere; it only
//! reads the parent session's ACP tool calls. CLI-managed delegated sessions
//! are shown by `delegation.rs` and the session list instead.
//!
//! The strip lives for one parent turn. `BottomPane` clears it when the turn's
//! status indicator goes away, so a child whose outcome the harness never
//! reported is dropped, not shown as done.

mod detect;
mod render;

use std::collections::HashMap;
use std::time::Instant;

use detect::ChildReport;
use detect::ChildState;
use detect::Event;
use detect::Signal;
use nori_protocol::acp::v1 as acp;

use crate::tui::FrameRequester;

pub(crate) struct HarnessSubagentStrip {
    harness: String,
    frame_requester: FrameRequester,
    animations_enabled: bool,
    started: Option<Instant>,
    /// Tool calls announced this turn that may still say something about a
    /// subagent, without their content. Finished ordinary calls are dropped.
    calls: HashMap<String, acp::ToolCall>,
    /// The subagent each child tool call belongs to, from its first tagged event.
    call_parents: HashMap<String, String>,
    children: Vec<Child>,
    touches: i32,
}

struct Child {
    key: String,
    label: Option<String>,
    task: Option<String>,
    activity: Option<String>,
    state: ChildState,
    touched: i32,
}

impl HarnessSubagentStrip {
    pub(crate) fn new(
        harness: String,
        frame_requester: FrameRequester,
        animations_enabled: bool,
    ) -> Self {
        Self {
            harness,
            frame_requester,
            animations_enabled,
            started: None,
            calls: HashMap::new(),
            call_parents: HashMap::new(),
            children: Vec::new(),
            touches: 0,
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

    pub(crate) fn clear(&mut self) {
        self.started = None;
        self.calls.clear();
        self.call_parents.clear();
        self.children.clear();
    }

    /// Folds one session update in. Returns whether the strip changed.
    pub(crate) fn observe(&mut self, update: &acp::SessionUpdate) -> bool {
        let (call_id, announced, call, event) = match update {
            acp::SessionUpdate::ToolCall(tool_call) => {
                let call =
                    acp::ToolCall::new(tool_call.tool_call_id.clone(), tool_call.title.clone())
                        .kind(tool_call.kind)
                        .status(tool_call.status)
                        .raw_input(tool_call.raw_input.clone())
                        .raw_output(lean_output(tool_call.raw_output.as_ref()))
                        .meta(tool_call.meta.clone());
                let event = Event {
                    created: true,
                    fresh_input: true,
                    live: true,
                };
                (tool_call.tool_call_id.to_string(), true, call, event)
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
                let event = Event {
                    created: false,
                    fresh_input: fields.raw_input.is_some(),
                    live: matches!(
                        status,
                        Some(acp::ToolCallStatus::Pending | acp::ToolCallStatus::InProgress)
                    ),
                };
                (call_id, announced, call, event)
            }
            _ => return false,
        };
        let remembered = self.call_parents.get(&call_id).map(String::as_str);
        let signal = detect::classify(&call, event, remembered);
        let finished = matches!(
            call.status,
            acp::ToolCallStatus::Completed | acp::ToolCallStatus::Failed
        );
        let keep = match &signal {
            Signal::Child(_) | Signal::Children(_) => announced,
            Signal::Activity { .. } | Signal::None => announced && !finished,
        };
        if keep {
            self.calls.insert(call_id.clone(), call);
        }
        match signal {
            Signal::Child(report) => self.apply(report, announced),
            Signal::Children(reports) => reports.into_iter().fold(false, |changed, report| {
                self.apply(report, announced) || changed
            }),
            Signal::Activity {
                child,
                title,
                live,
                child_title,
            } => self.apply_activity(call_id, child, title, live, child_title),
            Signal::None => false,
        }
    }

    fn touch(&mut self) -> i32 {
        self.touches += 1;
        self.touches
    }

    /// Applies a reported state. Only a working report from a call announced
    /// in this turn may add a subagent, so late updates cannot revive one.
    fn apply(&mut self, report: ChildReport, may_create: bool) -> bool {
        let known = self.children.iter().any(|child| child.key == report.key);
        let may_add = may_create && report.state == ChildState::Working;
        if !(known || may_add) {
            return false;
        }
        let touched = self.touch();
        self.started.get_or_insert_with(Instant::now);
        match self
            .children
            .iter_mut()
            .find(|child| child.key == report.key)
        {
            Some(child) => {
                child.state = report.state;
                child.touched = touched;
                if report.label.is_some() {
                    child.label = report.label;
                }
                if report.task.is_some() {
                    child.task = report.task;
                }
            }
            None => self.children.push(Child {
                key: report.key,
                label: report.label,
                task: report.task,
                activity: None,
                state: report.state,
                touched,
            }),
        }
        true
    }

    fn apply_activity(
        &mut self,
        call_id: String,
        child_key: String,
        title: String,
        live: bool,
        child_title: Option<String>,
    ) -> bool {
        let known = self.children.iter().any(|child| child.key == child_key);
        if !known {
            // Only a harness that names its child sessions announces a child
            // through its activity; other activity needs a known launch.
            let Some(task) = child_title else {
                return false;
            };
            if !self.apply(
                ChildReport {
                    key: child_key.clone(),
                    label: None,
                    task: Some(task),
                    state: ChildState::Working,
                },
                live,
            ) {
                return false;
            }
        }
        self.call_parents.insert(call_id, child_key.clone());
        let touched = self.touch();
        let Some(child) = self
            .children
            .iter_mut()
            .find(|child| child.key == child_key)
        else {
            return false;
        };
        if !title.is_empty() {
            child.activity = Some(title);
        }
        child.touched = touched;
        if live && child.state == ChildState::Done {
            child.state = ChildState::Working;
        }
        true
    }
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
    use pretty_assertions::assert_eq;

    fn update(value: serde_json::Value) -> acp::SessionUpdate {
        serde_json::from_value(value).expect("session update")
    }

    /// A long turn of ordinary tool calls with large output keeps nothing
    /// once each call finishes.
    #[test]
    fn finished_ordinary_tool_calls_are_not_retained() {
        let mut strip =
            HarnessSubagentStrip::new("Claude Code".into(), FrameRequester::test_dummy(), false);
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
}
