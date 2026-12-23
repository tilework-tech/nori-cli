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
use detect::Signal;
use nori_protocol::acp::v1 as acp;

use crate::tui::FrameRequester;

pub(crate) struct HarnessSubagentStrip {
    harness: String,
    frame_requester: FrameRequester,
    animations_enabled: bool,
    started: Option<Instant>,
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
        let (call_id, created) = match update {
            acp::SessionUpdate::ToolCall(tool_call) => {
                let call_id = tool_call.tool_call_id.to_string();
                self.calls.insert(call_id.clone(), tool_call.clone());
                (call_id, true)
            }
            acp::SessionUpdate::ToolCallUpdate(update) => {
                let call_id = update.tool_call_id.to_string();
                let entry = self.calls.entry(call_id.clone()).or_insert_with(|| {
                    acp::ToolCall::new(update.tool_call_id.clone(), String::new())
                });
                entry.update(update.fields.clone());
                if let Some(meta) = &update.meta {
                    crate::presentation::tool_details::merge_meta(&mut entry.meta, meta);
                }
                (call_id, false)
            }
            _ => return false,
        };
        let Some(call) = self.calls.get(&call_id) else {
            return false;
        };
        let remembered = self.call_parents.get(&call_id).map(String::as_str);
        match detect::classify(call, created, remembered) {
            Signal::Child(report) => {
                self.apply(report);
                true
            }
            Signal::Children(reports) => {
                let changed = !reports.is_empty();
                for report in reports {
                    self.apply(report);
                }
                changed
            }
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

    fn apply(&mut self, report: ChildReport) {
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
            self.apply(ChildReport {
                key: child_key.clone(),
                label: None,
                task: Some(task),
                state: ChildState::Working,
            });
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
