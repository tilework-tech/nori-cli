//! Lifecycle hooks: the `[hooks]` scripts a session runs at fixed points.
//!
//! Every event runs through [`AcpBackend::run_hooks`]: the sync scripts run
//! in order and their output is routed to the session, then the `async_`
//! scripts start without being awaited. The session runtime decides *when*
//! each event happens.

use super::*;

/// A point in a session where `[hooks]` scripts run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    dead_code,
    reason = "the agent-response and tool-call events are parsed but not triggered yet"
)]
pub(crate) enum HookEvent {
    SessionStart,
    SessionEnd,
    PreUserPrompt,
    PostUserPrompt,
    PreAgentResponse,
    PostAgentResponse,
    PreToolCall,
    PostToolCall,
}

impl HookEvent {
    /// The `[hooks]` key without `async_`, also passed as `NORI_HOOK_EVENT`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            HookEvent::SessionStart => "session_start",
            HookEvent::SessionEnd => "session_end",
            HookEvent::PreUserPrompt => "pre_user_prompt",
            HookEvent::PostUserPrompt => "post_user_prompt",
            HookEvent::PreAgentResponse => "pre_agent_response",
            HookEvent::PostAgentResponse => "post_agent_response",
            HookEvent::PreToolCall => "pre_tool_call",
            HookEvent::PostToolCall => "post_tool_call",
        }
    }
}

/// One request to run an event's hooks, with the variables only that run
/// knows (such as the tool call it is about).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HookRun {
    pub(crate) event: HookEvent,
    pub(crate) env: Vec<(String, String)>,
}

/// The scripts configured for one event.
#[derive(Debug, Clone, Default)]
struct EventScripts {
    sync: Vec<PathBuf>,
    background: Vec<PathBuf>,
}

/// Every `[hooks]` script list of a session, with their time limit.
#[derive(Debug, Clone, Default)]
pub(crate) struct LifecycleHooks {
    session_start: EventScripts,
    session_end: EventScripts,
    pre_user_prompt: EventScripts,
    post_user_prompt: EventScripts,
    pre_agent_response: EventScripts,
    post_agent_response: EventScripts,
    pre_tool_call: EventScripts,
    post_tool_call: EventScripts,
    timeout: std::time::Duration,
}

impl LifecycleHooks {
    pub(crate) fn from_config(config: &AcpBackendConfig) -> Self {
        let scripts = |sync: &[PathBuf], background: &[PathBuf]| EventScripts {
            sync: sync.to_vec(),
            background: background.to_vec(),
        };
        Self {
            session_start: scripts(
                &config.session_start_hooks,
                &config.async_session_start_hooks,
            ),
            session_end: scripts(&config.session_end_hooks, &config.async_session_end_hooks),
            pre_user_prompt: scripts(
                &config.pre_user_prompt_hooks,
                &config.async_pre_user_prompt_hooks,
            ),
            post_user_prompt: scripts(
                &config.post_user_prompt_hooks,
                &config.async_post_user_prompt_hooks,
            ),
            pre_agent_response: scripts(
                &config.pre_agent_response_hooks,
                &config.async_pre_agent_response_hooks,
            ),
            post_agent_response: scripts(
                &config.post_agent_response_hooks,
                &config.async_post_agent_response_hooks,
            ),
            pre_tool_call: scripts(
                &config.pre_tool_call_hooks,
                &config.async_pre_tool_call_hooks,
            ),
            post_tool_call: scripts(
                &config.post_tool_call_hooks,
                &config.async_post_tool_call_hooks,
            ),
            timeout: config.script_timeout,
        }
    }

    fn scripts(&self, event: HookEvent) -> &EventScripts {
        match event {
            HookEvent::SessionStart => &self.session_start,
            HookEvent::SessionEnd => &self.session_end,
            HookEvent::PreUserPrompt => &self.pre_user_prompt,
            HookEvent::PostUserPrompt => &self.post_user_prompt,
            HookEvent::PreAgentResponse => &self.pre_agent_response,
            HookEvent::PostAgentResponse => &self.post_agent_response,
            HookEvent::PreToolCall => &self.pre_tool_call,
            HookEvent::PostToolCall => &self.post_tool_call,
        }
    }
}

impl AcpBackend {
    /// Run one event's hooks: the sync scripts in order, routing their
    /// output (`::context::` lines join the next prompt), then the `async_`
    /// scripts in the background. `session_end` waits for its background
    /// scripts to be started before the agent shuts down.
    pub(super) async fn run_hooks(&self, run: HookRun) {
        let scripts = self.hooks.scripts(run.event);
        if scripts.sync.is_empty() && scripts.background.is_empty() {
            return;
        }
        let mut env = self.hook_env(run.event.name()).await;
        env.extend(run.env);
        if !scripts.sync.is_empty() {
            let results =
                crate::hooks::execute_hooks_with_env(&scripts.sync, self.hooks.timeout, &env).await;
            route_hook_results(&results, &self.backend_event_tx, &self.pending_hook_context).await;
        }
        let background = crate::hooks::execute_hooks_fire_and_forget(
            scripts.background.clone(),
            self.hooks.timeout,
            env,
        );
        if run.event == HookEvent::SessionEnd
            && let Some(handle) = background
            && let Err(error) = handle.await
        {
            warn!("Async session_end hook task panicked: {error}");
        }
    }

    /// What every hook is told about the session it runs for. A value the
    /// session does not know yet is left unset.
    async fn hook_env(&self, event: &str) -> HashMap<String, String> {
        let conversation_id = self.conversation_id.read().await.to_string();
        let acp_session_id = self.session_id.read().await.to_string();
        [
            ("NORI_HOOK_EVENT", event.to_string()),
            ("NORI_HOOK_CONVERSATION_ID", conversation_id),
            ("NORI_HOOK_ACP_SESSION_ID", acp_session_id),
            ("NORI_HOOK_CWD", self.cwd.display().to_string()),
        ]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| (key.to_string(), value))
        .collect()
    }
}

/// Route parsed hook results to the session.
///
/// - Failed hooks become `Notice` events.
/// - `Log` lines go to `tracing::info!`.
/// - `Output`/`OutputWarn`/`OutputError` lines become `HookOutput` events.
/// - `Context` lines join `pending_hook_context` for the next prompt.
async fn route_hook_results(
    results: &[crate::hooks::HookResult],
    event_tx: &mpsc::Sender<BackendEvent>,
    pending_hook_context: &Mutex<Option<String>>,
) {
    for result in results {
        if !result.success {
            if let Some(ref err) = result.error {
                let _ = event_tx
                    .send(BackendEvent::Public(SessionEvent::Nori(
                        nori_protocol::NoriEvent::Notice(nori_protocol::Notice {
                            message: err.clone(),
                        }),
                    )))
                    .await;
            }
            continue;
        }
        let Some(ref output) = result.output else {
            continue;
        };
        for line in crate::hooks::parse_hook_output(output) {
            let (message, level) = match line {
                crate::hooks::HookOutputLine::Log(msg) => {
                    tracing::info!("hook [{}]: {msg}", result.path);
                    continue;
                }
                crate::hooks::HookOutputLine::Context(ctx) => {
                    let mut guard = pending_hook_context.lock().await;
                    match guard.as_mut() {
                        Some(existing) => {
                            existing.push('\n');
                            existing.push_str(&ctx);
                        }
                        None => *guard = Some(ctx),
                    }
                    continue;
                }
                crate::hooks::HookOutputLine::Output(msg) => {
                    (msg, nori_protocol::HookOutputLevel::Info)
                }
                crate::hooks::HookOutputLine::OutputWarn(msg) => {
                    (msg, nori_protocol::HookOutputLevel::Warn)
                }
                crate::hooks::HookOutputLine::OutputError(msg) => {
                    (msg, nori_protocol::HookOutputLevel::Error)
                }
            };
            let _ = event_tx
                .send(BackendEvent::Public(SessionEvent::Nori(
                    nori_protocol::NoriEvent::HookOutput(nori_protocol::HookOutput {
                        message,
                        level,
                    }),
                )))
                .await;
        }
    }
}
