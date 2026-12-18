//! ACP v1 draft cursors. Keep the wire adaptation here until the pinned
//! schema includes cursor_update and ForkSessionRequest.cursorId.
use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::Result;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Cursors {
    sessions: Mutex<HashMap<String, Session>>,
    checkpoint_parent: Mutex<Option<String>>,
}

#[derive(Default)]
struct Session {
    last_entity: Option<(String, String)>,
    end: Option<String>,
    forkable: HashMap<String, bool>,
    replayed: bool,
}

impl Cursors {
    pub fn begin_turn(&self, session: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            let state = sessions.entry(session.to_owned()).or_default();
            state.last_entity = None;
            state.end = None;
        }
    }

    pub fn begin_load(&self, session: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.insert(
                session.to_owned(),
                Session {
                    replayed: true,
                    ..Session::default()
                },
            );
        }
    }

    pub fn end(&self, session: &str) -> Option<String> {
        self.sessions.lock().ok()?.get(session)?.end.clone()
    }

    pub fn can_fork(&self, session: &str, cursor: &str) -> bool {
        let Ok(sessions) = self.sessions.lock() else {
            return false;
        };
        sessions.get(session).is_none_or(|state| {
            state
                .forkable
                .get(cursor)
                .copied()
                .unwrap_or(!state.replayed)
        })
    }

    pub fn invalidate(&self, session: &str, cursor: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions
                .entry(session.to_owned())
                .or_default()
                .update_capability(cursor, false);
        }
    }

    pub fn checkpoint(&self, session: &str) -> Result<Checkpoint<'_>> {
        let mut parent = self
            .checkpoint_parent
            .lock()
            .map_err(|_| anyhow::anyhow!("checkpoint lock poisoned"))?;
        anyhow::ensure!(parent.is_none(), "checkpoint already in progress");
        *parent = Some(session.to_owned());
        Ok(Checkpoint(self))
    }

    /// Called before the SDK decodes its closed SessionUpdate union. Child
    /// setup can send updates before the fork response identifies the child.
    pub fn consume(&self, params: &Value) -> bool {
        let Some(session) = params["sessionId"].as_str() else {
            return false;
        };
        if self
            .checkpoint_parent
            .lock()
            .is_ok_and(|parent| parent.as_deref().is_some_and(|s| s != session))
        {
            return true;
        }
        let update = &params["update"];
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        let is_cursor = kind == "cursor_update";
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(session)
        {
            state.observe(kind, update);
        }
        is_cursor
    }
}

pub(super) struct Checkpoint<'a>(&'a Cursors);

impl Drop for Checkpoint<'_> {
    fn drop(&mut self) {
        if let Ok(mut parent) = self.0.checkpoint_parent.lock() {
            *parent = None;
        }
    }
}

impl Session {
    fn update_capability(&mut self, id: &str, forkable: bool) {
        self.forkable.insert(id.to_owned(), forkable);
        if !forkable && self.end.as_deref() == Some(id) {
            self.end = None;
        }
    }

    fn observe(&mut self, kind: &str, update: &Value) {
        if kind == "cursor_update" {
            let Some(id) = update["cursorId"].as_str() else {
                return;
            };
            if let Some(caps) = update.get("capabilities") {
                self.update_capability(id, caps["fork"].is_object());
            }
            let anchor = &update["anchor"];
            if self.forkable.get(id) == Some(&true)
                && anchor["position"] == "after"
                && let Some((entity, key)) = &self.last_entity
                && anchor["type"].as_str() == Some(entity.as_str())
                && entity_id(anchor, entity) == Some(key.as_str())
            {
                self.end = Some(id.to_owned());
            }
            return;
        }
        let entity = match kind {
            "agent_message_chunk" => "agent_message",
            "agent_thought_chunk" => "agent_thought",
            "user_message_chunk" => "user_message",
            "session_message_chunk" => "session_message",
            "tool_call" => "tool_call",
            "compaction" => "compaction",
            _ => return,
        };
        self.end = None;
        self.last_entity = entity_id(update, entity).map(|key| (entity.to_owned(), key.to_owned()));
    }
}

fn entity_id<'a>(value: &'a Value, entity: &str) -> Option<&'a str> {
    value[match entity {
        "tool_call" => "toolCallId",
        "compaction" => "compactionId",
        _ => "messageId",
    }]
    .as_str()
}
