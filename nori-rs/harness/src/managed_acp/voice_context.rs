//! Private passive dialogue on the authenticated main-session relay.

use std::collections::HashMap;

use serde_json::Value;
use serde_json::json;

use super::Request;

pub(super) const APPEND: &str = "_nori/session/append_context";
const CAPABILITY: &str = "nori/voiceContext";

pub(super) struct VoiceContext {
    trusted: bool,
    supported: bool,
    main: Option<String>,
    open: bool,
}

impl VoiceContext {
    pub(super) fn new(trusted: bool) -> Self {
        Self {
            trusted,
            supported: false,
            main: None,
            open: false,
        }
    }

    pub(super) fn initialize(&mut self, result: &mut Value) {
        let Some(capabilities) = result.get_mut("agentCapabilities") else {
            return;
        };
        self.supported =
            self.trusted && capabilities["_meta"][CAPABILITY]["version"].as_i64() == Some(1);
        if !self.supported {
            if let Some(meta) = capabilities.get_mut("_meta").and_then(Value::as_object_mut) {
                meta.remove(CAPABILITY);
            }
        } else if let Some(sessions) = capabilities
            .get_mut("sessionCapabilities")
            .and_then(Value::as_object_mut)
        {
            // Native forks inherit thread history, outside the broker's transcript boundary.
            sessions.remove("fork");
        }
    }

    pub(super) fn selects_main(&self, method: &str, sid: Option<&str>) -> bool {
        self.supported
            && !self.open
            && match method {
                "session/new" => self.main.is_none(),
                "session/load" | "session/resume" => sid.is_some_and(|sid| {
                    !super::side_sessions::reserved(sid)
                        && self.main.as_deref().is_none_or(|main| main == sid)
                }),
                _ => false,
            }
    }

    pub(super) fn opened(&mut self, sid: &str) {
        if !sid.is_empty()
            && !super::side_sessions::reserved(sid)
            && self.main.as_deref().is_none_or(|main| main == sid)
        {
            self.main = Some(sid.to_owned());
            self.open = true;
        }
    }

    pub(super) fn closed(&mut self, sid: &str) {
        if self.main.as_deref() == Some(sid) {
            self.open = false;
        }
    }

    pub(super) fn check_append(
        &self,
        params: &Value,
        id: Option<&Value>,
        requests: &HashMap<Value, Request>,
    ) -> Option<(i32, &'static str)> {
        if !self.supported {
            return Some((-32601, "passive voice context is unavailable"));
        }
        if id.is_none() {
            return Some((-32600, "append_context requires a request id"));
        }
        let sid = params["sessionId"].as_str();
        if !self.open
            || sid.is_none()
            || sid != self.main.as_deref()
            || requests
                .values()
                .any(|request| retires_session(&request.method) && request.sid.as_deref() == sid)
        {
            return Some((-32602, "the main session is not open for passive context"));
        }
        None
    }
}

pub(super) fn retires_session(method: &str) -> bool {
    matches!(method, "session/close" | "session/delete")
}

pub(super) fn sanitize_reply(message: Value) -> Value {
    let id = &message["id"];
    if message.get("error").is_none()
        && let Some(outcome @ ("appended" | "staged")) = message["result"]["outcome"].as_str()
    {
        return json!({"jsonrpc":"2.0","id":id,"result":{"outcome":outcome}});
    }
    let (code, reason) = match message["error"]["code"].as_i64() {
        Some(-32601) => (-32601, "adapter does not support passive voice context"),
        Some(-32602) => (-32602, "adapter rejected passive voice context"),
        _ => (-32603, "adapter could not append passive voice context"),
    };
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":reason}})
}
