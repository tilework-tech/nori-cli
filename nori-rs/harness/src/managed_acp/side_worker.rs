//! Open a side endpoint and route ACP frames by its public session ID.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use serde_json::Value;
use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tokio_util::sync::DropGuard;

use super::SideEvent;
use super::SideLaunch;
use crate::backend::managed_additions::ManagedSessionAdditions;
use crate::managed_acp::NativeForks;
use crate::managed_acp::StandardAcpConnection;
use crate::managed_acp::connect;
use crate::managed_launch::SideProcess;

type Events = mpsc::Sender<(String, SideEvent)>;

fn failure(id: Value, code: i32, reason: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":reason}})
}

async fn exchange(
    acp: &mut StandardAcpConnection,
    method: &str,
    params: Value,
    expected_mode: Option<&str>,
) -> Result<Value> {
    // Setup requests run sequentially before any client requests are admitted.
    acp.input
        .send(json!({"jsonrpc":"2.0","id":0,"method":method,"params":params}))
        .await?;
    loop {
        let message = acp
            .output
            .recv()
            .await
            .context("side adapter disconnected during setup")?;
        if message["method"] == "session/update"
            && message["params"]["sessionId"] == params["sessionId"]
            && let Some(expected) = expected_mode
        {
            ensure!(
                matches_fixed_mode(
                    &message["params"]["update"],
                    expected,
                    params["configId"].as_str()
                ),
                "side adapter reported a different permission mode"
            );
        }
        if message.get("method").is_some() {
            if let Some(id) = message.get("id") {
                acp.input
                    .send(failure(
                        id.clone(),
                        -32601,
                        "client services unavailable during side setup",
                    ))
                    .await?;
            }
            continue;
        }
        ensure!(message["id"] == 0, "unexpected side setup response");
        if let Some(error) = message.get("error") {
            anyhow::bail!(
                "{method} failed: {}",
                error["message"].as_str().unwrap_or("adapter error")
            );
        }
        ensure!(message["result"].is_object(), "invalid side setup result");
        return Ok(message["result"].clone());
    }
}

fn option<'a>(result: &'a Value, category: &str) -> Option<&'a Value> {
    result["configOptions"]
        .as_array()?
        .iter()
        .find(|item| item["category"] == category)
}

fn matches_fixed_mode(state: &Value, expected: &str, config_id: Option<&str>) -> bool {
    if state["sessionUpdate"] == "current_mode_update" {
        return state["currentModeId"] == expected;
    }
    let Some(options) = state.get("configOptions") else {
        return state["sessionUpdate"] != "config_option_update";
    };
    matches_config_option(options, "mode", config_id, expected)
}

fn matches_config_option(
    options: &Value,
    category: &str,
    id: Option<&str>,
    expected: &str,
) -> bool {
    let Some(options) = options.as_array() else {
        return false;
    };
    let mut matches = options
        .iter()
        .filter(|item| item["category"] == category || id.is_some_and(|id| item["id"] == id));
    let Some(option) = matches.next() else {
        return id.is_none();
    };
    option["category"] == category
        && id.is_none_or(|id| option["id"] == id)
        && option["currentValue"] == expected
        && matches.next().is_none()
}

async fn select_option(
    acp: &mut StandardAcpConnection,
    result: &mut Value,
    sid: &str,
    category: &str,
    value: &str,
) -> Result<()> {
    let item = option(result, category).context("missing advertised side option")?;
    if category != "mode" && item["currentValue"] == value {
        return Ok(());
    }
    let id = item["id"]
        .as_str()
        .context("missing side configuration ID")?;
    let mut response = exchange(
        acp,
        "session/set_config_option",
        json!({"sessionId":sid,"configId":id,"value":value}),
        (category == "mode").then_some(value),
    )
    .await?;
    ensure!(
        matches_config_option(&response["configOptions"], category, Some(id), value),
        "side adapter did not apply the requested {category}"
    );
    result["configOptions"] = response["configOptions"].take();
    Ok(())
}

struct FixedMode {
    value: String,
    config_id: Option<String>,
}

async fn open(
    acp: &mut StandardAcpConnection,
    mut init: Value,
    cwd: &Path,
    model: Option<&str>,
    confine_mode: bool,
) -> Result<(Value, String, Option<FixedMode>)> {
    // A side process can ask for permissions, while client-supplied filesystem
    // and terminal services are omitted so the side cannot bypass confinement
    // when OS confinement is enabled.
    init["clientCapabilities"] = json!({});
    exchange(acp, "initialize", init, None).await?;
    let mut result = exchange(acp, "session/new", json!({"cwd":cwd,"mcpServers":[]}), None).await?;
    let sid = result["sessionId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .context("missing side adapter session ID")?
        .to_owned();
    if let Some(model) = model {
        if option(&result, "model").is_some() {
            select_option(acp, &mut result, &sid, "model", model).await?;
        } else if result["models"]["currentModelId"]
            .as_str()
            .is_some_and(|current| current != model)
        {
            exchange(
                acp,
                "session/set_model",
                json!({"sessionId":sid,"modelId":model}),
                None,
            )
            .await?;
            result["models"]["currentModelId"] = json!(model);
        }
    }
    if !confine_mode {
        return Ok((result, sid, None));
    }

    let select = option(&result, "mode");
    let choices = select
        .map_or(
            &result["modes"]["availableModes"],
            |option| &option["options"],
        )
        .as_array()
        .context("side adapter has no selectable permission mode")?;
    let value = ["read-only", "plan"]
        .into_iter()
        .find(|name| {
            choices.iter().any(|entry| {
                if select.is_some() {
                    entry["value"] == *name
                        || entry["options"]
                            .as_array()
                            .is_some_and(|group| group.iter().any(|item| item["value"] == *name))
                } else {
                    entry["id"] == *name
                }
            })
        })
        .context("side adapter has no supported restrictive mode")?;
    let config_id = if let Some(option) = select {
        Some(
            option["id"]
                .as_str()
                .context("missing mode option ID")?
                .to_owned(),
        )
    } else {
        None
    };
    if config_id.is_some() {
        if !result["modes"].is_null() {
            ensure!(
                result["modes"]["availableModes"]
                    .as_array()
                    .is_some_and(|modes| modes.iter().any(|mode| mode["id"] == value)),
                "side adapter has no equivalent legacy permission mode"
            );
        }
        select_option(acp, &mut result, &sid, "mode", value).await?;
        if !result["modes"].is_null() {
            result["modes"]["currentModeId"] = json!(value);
        }
    } else if result["modes"]["currentModeId"] != value {
        exchange(
            acp,
            "session/set_mode",
            json!({"sessionId":sid,"modeId":value}),
            Some(value),
        )
        .await?;
        result["modes"]["currentModeId"] = json!(value);
    }
    Ok((
        result,
        sid,
        Some(FixedMode {
            value: value.into(),
            config_id,
        }),
    ))
}

pub(super) struct SideInput {
    pub sender: mpsc::Sender<Value>,
    _cancel: DropGuard,
}

pub(super) fn start_side(
    launch: SideLaunch,
    init_params: Value,
    request_id: Value,
    public_sid: String,
    events: Events,
) -> SideInput {
    let SideLaunch { connection, owner } = launch;
    let confined = owner.confined;
    let spec = connection.spec;
    let setup = async move {
        let additions = ManagedSessionAdditions::new(
            connection.home.join(".nori/cli"),
            connection.cwd.clone(),
            spec.agent.clone(),
            false,
            false,
        )
        .with_turn_errors(&connection.home);
        let mut acp = connect(
            connection.stdout,
            connection.stdin,
            connection.cwd.clone(),
            additions,
            false,
            false,
        );
        let (mut result, sid, mode) = open(
            &mut acp,
            init_params,
            &connection.cwd,
            spec.model.as_deref(),
            confined,
        )
        .await?;
        if !result["_meta"].is_object() {
            result["_meta"] = json!({});
        }
        result["_meta"]["nori.dev/sideConfinement"] =
            json!(if confined { "bubblewrap" } else { "none" });
        Ok((acp, result, sid, mode))
    };
    start(setup, Some(owner), request_id, public_sid, events)
}

pub(super) fn start_fork(
    forks: NativeForks,
    parent: String,
    params: Value,
    request_id: Value,
    public_sid: String,
    events: Events,
) -> SideInput {
    let setup = async move {
        let (acp, result) = forks.open(&parent, params).await?;
        let sid = result["sessionId"]
            .as_str()
            .context("missing fork session ID")?
            .to_owned();
        let mode = result["modes"]["currentModeId"]
            .as_str()
            .context("missing confirmed fork mode")?
            .to_owned();
        Ok((
            acp,
            result,
            sid,
            Some(FixedMode {
                value: mode,
                config_id: None,
            }),
        ))
    };
    start(setup, None, request_id, public_sid, events)
}

fn start(
    setup: impl Future<Output = Result<(StandardAcpConnection, Value, String, Option<FixedMode>)>>
    + Send
    + 'static,
    process: Option<Arc<SideProcess>>,
    request_id: Value,
    public_sid: String,
    events: Events,
) -> SideInput {
    let (sender, mut requests) = mpsc::channel(32);
    let cancel = CancellationToken::new();
    let input = SideInput {
        sender,
        _cancel: cancel.clone().drop_guard(),
    };
    tokio::spawn(async move {
        let send = |message| events.send((public_sid.clone(), SideEvent::Frame(message)));
        let run = async {
            let setup = tokio::time::timeout(Duration::from_secs(30), setup)
                .await
                .context("side adapter setup timed out")
                .and_then(|inner| inner);
            match setup {
                Ok((mut acp, mut result, internal_sid, mode)) => {
                    result["sessionId"] = json!(public_sid);
                    if send(json!({"jsonrpc":"2.0","id":request_id,"result":result}))
                        .await
                        .is_ok()
                    {
                        serve(
                            &mut acp,
                            &mut requests,
                            &events,
                            &public_sid,
                            &internal_sid,
                            mode.as_ref(),
                            process.is_some(),
                        )
                        .await
                    } else {
                        None
                    }
                }
                Err(error) => {
                    let mut reply = failure(request_id, -32000, &format!("{error:#}"));
                    if process.is_none() {
                        reply["error"]["data"] = json!({"fallback":"rebuilt"});
                    }
                    Some(reply)
                }
            }
        };
        let final_reply = tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            reply = run => reply,
        };
        let status = match process {
            Some(process) => process.stop().await.map_err(|error| error.to_string()),
            None => Ok(()),
        };
        if let Some(message) = final_reply {
            let reply = match &status {
                Ok(()) => message,
                Err(reason) => failure(message["id"].clone(), -32000, reason),
            };
            let _ = send(reply).await;
        }
        let _ = events.send((public_sid, SideEvent::Ended(status))).await;
    });
    input
}

async fn serve(
    acp: &mut StandardAcpConnection,
    requests: &mut mpsc::Receiver<Value>,
    events: &Events,
    public_sid: &str,
    internal_sid: &str,
    mode: Option<&FixedMode>,
    owns_process: bool,
) -> Option<Value> {
    let mut closing = None;
    loop {
        tokio::select! {
            request = requests.recv() => {
                let mut request = request?;
                if let Some(method) = request["method"].as_str() {
                    if closing.is_some() {
                        if let Some(id) = request.get("id") {
                            events.send((public_sid.into(), SideEvent::Frame(failure(id.clone(), -32015, "side session is closing")))).await.ok()?;
                        }
                        continue;
                    }
                    if method == "session/close" {
                        if owns_process {
                            return Some(json!({"jsonrpc":"2.0","id":request["id"],"result":{}}));
                        }
                        closing = request.get("id").cloned();
                    }
                    if let Some(mode) = mode {
                        if (method == "session/set_mode" && request["params"]["modeId"] != mode.value)
                            || (method == "session/set_config_option"
                                && !(mode.config_id.as_deref().is_some_and(|id| request["params"]["configId"] == id)
                                    && request["params"]["value"] == mode.value)) {
                            events.send((public_sid.into(), SideEvent::Frame(failure(request["id"].clone(), -32602, "side session permission mode is fixed")))).await.ok()?;
                            continue;
                        }
                        if method == "session/set_mode" && !owns_process {
                            events.send((public_sid.into(), SideEvent::Frame(json!({"jsonrpc":"2.0","id":request["id"],"result":{}})))).await.ok()?;
                            continue;
                        }
                    }
                    request["params"]["sessionId"] = json!(internal_sid);
                }
                acp.input.try_send(request).ok()?;
            }
            message = acp.output.recv() => {
                let mut message = message?;
                if let Some(method) = message["method"].as_str() {
                    if !matches!(method, "session/update" | "session/request_permission") || message["params"]["sessionId"] != internal_sid {
                        if let Some(id) = message.get("id") {
                            acp.input.try_send(failure(id.clone(), -32601, "client service unavailable on a side session")).ok()?;
                        }
                        continue;
                    }
                    if method == "session/update"
                        && let Some(mode) = mode
                        && !matches_fixed_mode(&message["params"]["update"], &mode.value, mode.config_id.as_deref()) {
                        return None;
                    }
                    message["params"]["sessionId"] = json!(public_sid);
                } else if let Some(mode) = mode
                    && !matches_fixed_mode(&message["result"], &mode.value, mode.config_id.as_deref()) {
                    return None;
                } else if closing.as_ref().is_some_and(|id| message["id"] == *id) {
                    if message.get("result").is_some() {
                        return Some(message);
                    }
                    closing = None;
                }
                events.send((public_sid.into(), SideEvent::Frame(message))).await.ok()?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn fixture_connection(
        input: mpsc::Sender<Value>,
        output: mpsc::Receiver<Value>,
    ) -> StandardAcpConnection {
        StandardAcpConnection {
            input,
            output,
            finished: tokio::spawn(async { Ok(()) }),
        }
    }

    async fn open_with_modes(
        initial: Value,
        setting_reply: Value,
        setting_update: Option<Value>,
    ) -> Result<Value> {
        let (input, _requests) = mpsc::channel(4);
        let (responses, output) = mpsc::channel(4);
        for result in [json!({"protocolVersion":1}), initial] {
            responses.try_send(json!({"id":0,"result":result})).unwrap();
        }
        if let Some(update) = setting_update {
            responses.try_send(json!({"method":"session/update","params":{"sessionId":"side","update":update}})).unwrap();
        }
        responses
            .try_send(json!({"id":0,"result":setting_reply}))
            .unwrap();
        drop(responses);
        open(
            &mut fixture_connection(input, output),
            json!({}),
            Path::new("/work"),
            None,
            true,
        )
        .await
        .map(|(result, _, _)| result)
    }

    fn mode_options(current: &str) -> Value {
        json!([{"type":"select","category":"mode","id":"mode","currentValue":current,
                 "options":[{"value":"auto","name":"Auto"},{"value":"plan","name":"Plan"}]}])
    }

    fn dual_modes() -> Value {
        json!({"sessionId":"side", "configOptions":mode_options("auto"),
               "modes":{"currentModeId":"auto", "availableModes":[{"id":"auto","name":"Auto"},{"id":"plan","name":"Plan"}]}})
    }

    #[tokio::test]
    async fn confirmed_side_mode_is_reported_in_both_acp_selectors() {
        let mut expected = dual_modes();
        expected["configOptions"] = mode_options("plan");
        expected["modes"]["currentModeId"] = json!("plan");
        let result = open_with_modes(
            dual_modes(),
            json!({"configOptions":mode_options("plan")}),
            None,
        )
        .await
        .unwrap();
        assert_eq!(result, expected);
    }

    #[tokio::test]
    async fn side_mode_requires_confirmation_from_the_selected_config_option() {
        let mut wrong_option = mode_options("plan");
        wrong_option[0]["id"] = json!("other");
        let mut initial = dual_modes();
        initial["configOptions"] = mode_options("plan");
        let conflicting = json!([mode_options("plan")[0], mode_options("auto")[0]]);
        for returned in [mode_options("auto"), json!([]), wrong_option, conflicting] {
            assert!(
                open_with_modes(initial.clone(), json!({"configOptions":returned}), None)
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn removing_the_pinned_mode_from_a_config_update_refuses_the_side() {
        let update = json!({"sessionUpdate":"config_option_update", "configOptions":[]});
        assert!(
            open_with_modes(
                dual_modes(),
                json!({"configOptions":mode_options("plan")}),
                Some(update)
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn side_mode_requires_an_equivalent_legacy_id_when_both_selectors_are_present() {
        let mut session = dual_modes();
        session["modes"]["availableModes"][1]["id"] = json!("draft");
        assert!(
            open_with_modes(session, json!({"configOptions":mode_options("plan")}), None)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_permission_prompt_mode_is_insufficient_for_a_rebuilt_side() {
        let session = json!({"sessionId":"side", "modes":{"currentModeId":"default",
            "availableModes":[{"id":"default","name":"Read only"}]}});
        assert!(open_with_modes(session, json!({}), None).await.is_err());
    }

    #[tokio::test]
    async fn explicit_mode_fallback_refuses_the_side_even_with_a_successful_setter_reply() {
        let legacy = json!({"sessionId":"side", "modes":dual_modes()["modes"]});
        let fallback = json!({"sessionUpdate":"current_mode_update","currentModeId":"auto"});
        for (session, reply) in [
            (legacy, json!({})),
            (dual_modes(), json!({"configOptions":mode_options("plan")})),
        ] {
            assert!(
                open_with_modes(session, reply, Some(fallback.clone()))
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn side_session_never_advertises_terminal_or_fs_capabilities() {
        let (input, mut requests) = mpsc::channel(4);
        let (responses, output) = mpsc::channel(4);
        responses
            .try_send(json!({"id":0,"result":{"protocolVersion":1}}))
            .unwrap();
        responses
            .try_send(json!({"id":0,"result":{"sessionId":"side"}}))
            .unwrap();
        drop(responses);

        open(
            &mut fixture_connection(input, output),
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "terminal": true,
                    "fs": { "readTextFile": true, "writeTextFile": true }
                }
            }),
            Path::new("/work"),
            None,
            false,
        )
        .await
        .unwrap();

        let init_frame = requests.recv().await.expect("initialize frame");
        assert_eq!(init_frame["method"], "initialize");
        assert_eq!(init_frame["params"]["clientCapabilities"], json!({}));
    }
}
