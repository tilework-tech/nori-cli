//! The backend-owned `nori-client` MCP server.
//!
//! This is Nori's harness-side channel to the external ACP agent: the single
//! loopback MCP server through which Nori exposes harness-specific tooling that
//! the ACP protocol itself does not (yet) provide. Today it carries the goal
//! tools (`get_goal`/`create_goal`/`update_goal`); it is named `nori-client`
//! rather than `nori-goal` because it is the general point of contact, not a
//! goal-only surface.
//!
//! The transport is rmcp's spec-compliant streamable-HTTP server, served on a
//! loopback port and protected by a per-session bearer token before requests
//! reach rmcp. The tools are typed `#[tool]` handlers; there is no hand-rolled
//! HTTP or JSON-RPC framing here.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use anyhow::Context as _;
use anyhow::Result;
use axum::body::Body;
use axum::extract::State;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::middleware;
use axum::middleware::Next;
use axum::response::Response;
use rmcp::ErrorData as McpError;
use rmcp::RoleServer;
use rmcp::ServerHandler;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::model::ContentBlock;
use rmcp::model::GetPromptRequestParams;
use rmcp::model::GetPromptResponse;
use rmcp::model::Implementation;
use rmcp::model::InitializeRequestParams;
use rmcp::model::InitializeResult;
use rmcp::model::ListPromptsResult;
use rmcp::model::ListResourcesResult;
use rmcp::model::PaginatedRequestParams;
use rmcp::model::ProtocolVersion;
use rmcp::model::ReadResourceRequestParams;
use rmcp::model::ReadResourceResponse;
use rmcp::model::ServerCapabilities;
use rmcp::model::ServerConfig;
use rmcp::schemars;
use rmcp::service::RequestContext;
use rmcp::tool;
use rmcp::tool_handler;
use rmcp::tool_router;
use rmcp::transport::streamable_http_server::StreamableHttpService;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::tower::StreamableHttpServerConfig;
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use super::thread_goal::GoalStatus;
use super::*;

const NORI_TV_SERVER: &str = "nori-tv";
const NORI_TV_PATH: &str = "/nori-tv";
const DUPLICATE_CREATE_GOAL_ERROR: &str = "cannot create a new goal because this thread already has a goal; use update_goal only when the existing goal is complete";

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
struct DelegateRequest {
    /// Agent kind registered with Nori, for example claude-code or codex.
    agent: String,
    /// Complete task instructions for the child session.
    task: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
struct CreateGoalRequest {
    /// Required. The concrete objective to start pursuing. This starts a new
    /// active goal only when no goal is currently defined; if a goal already
    /// exists, this tool fails.
    objective: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
struct UpdateGoalRequest {
    /// Required. Set to `complete` only when the objective is achieved and no
    /// required work remains. Set to `blocked` only after the same blocking
    /// condition has repeated and the agent is at an impasse.
    status: GoalCompletion,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
struct LinkNoriTvRequest {
    /// The code that Nori TV shows on the TV right now.
    pairing_code: String,
    /// What to call the TV, for example Living room TV. The TV shows this name.
    nickname: String,
}

/// The only goal transitions the agent may drive through `update_goal`. Other
/// statuses (active/paused/usage_limited/budget_limited) are owned by the user
/// or the backend, so they are intentionally not representable here.
#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
enum GoalCompletion {
    Complete,
    Blocked,
}

impl From<GoalCompletion> for GoalStatus {
    fn from(value: GoalCompletion) -> Self {
        match value {
            GoalCompletion::Complete => GoalStatus::Complete,
            GoalCompletion::Blocked => GoalStatus::Blocked,
        }
    }
}

/// The Arcs the `nori-client` tools operate on, shared across every request the
/// streamable-HTTP transport spawns. Cloned (cheaply) into each per-session
/// [`NoriClientService`] by the service factory.
#[derive(Clone, Default)]
pub(crate) struct NoriClientShared {
    thread_goal_state: Arc<Mutex<thread_goal::ThreadGoalState>>,
    harness: Option<HarnessEvents>,
    delegation_context: Option<crate::session_manager::DelegationContext>,
    nori_tv: Option<NoriTv>,
}

/// Nori's own link to the person's TVs.
#[derive(Clone)]
struct NoriTv {
    link: Arc<nori_tv::TvLink>,
    /// Whether to give the agent the tool that links a TV.
    offered: bool,
}

#[derive(Clone)]
struct HarnessEvents {
    backend_event_tx: mpsc::Sender<BackendEvent>,
    connected: Arc<AtomicBool>,
    agent_capabilities: crate::normalized::AgentCapabilitiesView,
    nori_client_advertised: bool,
    goal_ext_advertised: bool,
}

impl NoriClientShared {
    pub(crate) fn new(
        thread_goal_state: Arc<Mutex<thread_goal::ThreadGoalState>>,
        backend_event_tx: mpsc::Sender<BackendEvent>,
        connected: Arc<AtomicBool>,
        agent_capabilities: crate::normalized::AgentCapabilitiesView,
        nori_client_advertised: bool,
        goal_ext_advertised: bool,
    ) -> Self {
        Self {
            thread_goal_state,
            harness: Some(HarnessEvents {
                backend_event_tx,
                connected,
                agent_capabilities,
                nori_client_advertised,
                goal_ext_advertised,
            }),
            delegation_context: None,
            nori_tv: None,
        }
    }
}

/// One rmcp server handler instance. The transport constructs a fresh service
/// per session via the factory; all instances share the same [`NoriClientShared`]
/// Arcs, so goal state and the connected flag are global to the backend.
#[derive(Clone)]
pub(crate) struct NoriClientService {
    shared: NoriClientShared,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl NoriClientService {
    fn new(shared: NoriClientShared) -> Self {
        let mut tool_router = Self::tool_router();
        if shared.delegation_context.is_none() {
            tool_router.remove_route("delegate");
        }
        if !shared.nori_tv.as_ref().is_some_and(|tv| tv.offered) {
            tool_router.remove_route("link_nori_tv");
        }
        Self {
            shared,
            tool_router,
        }
    }

    #[tool(
        description = "Delegate a task to a child Nori session. Same-kind children start immediately; a different agent kind waits for user approval. Results return automatically. At most two delegation levels below the top session are allowed."
    )]
    async fn delegate(
        &self,
        Parameters(DelegateRequest { agent, task }): Parameters<DelegateRequest>,
    ) -> Result<CallToolResult, McpError> {
        let Some(context) = &self.shared.delegation_context else {
            return Ok(tool_error(
                "delegation is available only in sessions the session manager runs",
            ));
        };
        match context.delegate(agent, task).await {
            Ok(delegation) => Ok(tool_success(
                serde_json::json!({ "delegation": delegation }),
            )),
            Err(error) => Ok(tool_error(error.to_string())),
        }
    }

    #[tool(
        description = "Get the current goal for this thread, including status, token and elapsed-time usage."
    )]
    async fn get_goal(&self) -> Result<CallToolResult, McpError> {
        let state = self.shared.thread_goal_state.lock().await;
        let goal = state.snapshot(thread_goal::now_seconds()).map(goal_json);
        Ok(tool_success(serde_json::json!({ "goal": goal })))
    }

    #[tool(
        description = "Create a goal only when explicitly requested by the user or system/developer instructions; do not infer goals from ordinary tasks. Fails if a goal exists; use update_goal only for status."
    )]
    async fn create_goal(
        &self,
        Parameters(CreateGoalRequest { objective }): Parameters<CreateGoalRequest>,
    ) -> Result<CallToolResult, McpError> {
        let objective = objective.trim().to_string();
        let result = {
            let now = thread_goal::now_seconds();
            let mut state = self.shared.thread_goal_state.lock().await;
            if state.snapshot(now).is_some() {
                return Ok(tool_error(DUPLICATE_CREATE_GOAL_ERROR));
            }
            state.set_objective(objective, Some(GoalStatus::Active), now)
        };
        Ok(self.respond_with_goal(result).await)
    }

    #[tool(
        description = "Update the existing goal. Use this tool only to mark the goal achieved or genuinely blocked. Pause, resume, budget-limited, and usage-limited transitions are controlled by the user or system, not this tool."
    )]
    async fn update_goal(
        &self,
        Parameters(UpdateGoalRequest { status }): Parameters<UpdateGoalRequest>,
    ) -> Result<CallToolResult, McpError> {
        let result = {
            let now = thread_goal::now_seconds();
            let mut state = self.shared.thread_goal_state.lock().await;
            state.set_status(status.into(), now)
        };
        Ok(self.respond_with_goal(result).await)
    }

    #[tool(
        description = "Link Nori CLI to a TV that runs Nori TV, only when the user asks to connect it to Nori CLI. Nori keeps the sign-in and shows a welcome page on the TV. A code works once and for five minutes. After it succeeds, the user must restart Nori CLI once to get the nori-tv tools."
    )]
    async fn link_nori_tv(
        &self,
        Parameters(LinkNoriTvRequest {
            pairing_code,
            nickname,
        }): Parameters<LinkNoriTvRequest>,
    ) -> Result<CallToolResult, McpError> {
        let Some(NoriTv { link, .. }) = &self.shared.nori_tv else {
            return Ok(tool_error("Nori TV is not available in this session"));
        };
        let tv = match link.pair(&pairing_code, &nickname).await {
            Ok(tv) => tv,
            Err(error) => return Ok(tool_error(error.to_string())),
        };
        // The TV is linked either way, so this must not read as a failure to link.
        let welcome_page = match link.show_welcome_page(&tv).await {
            Ok(()) => "sent".to_string(),
            Err(error) => format!("not sent: {error}"),
        };
        Ok(tool_success(serde_json::json!({
            "linked": true,
            "connection_id": tv.connection_id,
            "welcome_page": welcome_page,
            "next": "The nori-tv tools load the next time Nori CLI starts.",
        })))
    }

    /// Emit a `ThreadGoalUpdated` client event and render the tool reply for a
    /// state mutation, or surface the validation error as a tool error.
    async fn respond_with_goal(
        &self,
        result: Result<thread_goal::ThreadGoalSnapshot, String>,
    ) -> CallToolResult {
        match result {
            Ok(goal) => {
                if let Some(harness) = &self.shared.harness {
                    let event = nori_protocol::NoriEvent::GoalChanged(Some(
                        goal.clone().into_client_goal(),
                    ));
                    let _ = harness
                        .backend_event_tx
                        .send(BackendEvent::Public(SessionEvent::Nori(event)))
                        .await;
                }
                tool_success(serde_json::json!({ "goal": goal_json(goal) }))
            }
            Err(err) => tool_error(err),
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for NoriClientService {
    fn supported_protocol_versions(&self) -> std::borrow::Cow<'static, [ProtocolVersion]> {
        std::borrow::Cow::Borrowed(ProtocolVersion::known_up_to(&ProtocolVersion::V_2024_11_05))
    }

    async fn discover(
        &self,
        _context: RequestContext<RoleServer>,
    ) -> Result<rmcp::model::DiscoverResult, McpError> {
        Err(McpError::method_not_found::<
            rmcp::model::DiscoverRequestMethod,
        >())
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .enable_prompts()
            .build())
            .with_protocol_version(ProtocolVersion::V_2024_11_05)
            .with_server_info(Implementation::new("nori-client", env!("CARGO_PKG_VERSION")))
            .with_instructions(format!(
                "Use nori-client resources and prompts for Nori CLI harness context; use tools only for Nori-owned live state.\n\n{}",
                thread_goal::NORI_GOAL_CONTROL_INSTRUCTIONS
            ))
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Ok(nori_client_context::list_resources())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        nori_client_context::read_resource(request.uri).map(Into::into)
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, McpError> {
        Ok(nori_client_context::list_prompts())
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, McpError> {
        nori_client_context::get_prompt(request.name).map(Into::into)
    }

    /// Mark the agent connected on initialize. This flag is the sole gate that
    /// lets hidden goal continuations chain (see the safety invariant in
    /// `session_runtime_driver.rs`): an agent that never opens this server can
    /// never reach `update_goal`, so it must not be allowed to self-chain.
    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, McpError> {
        if let Some(harness) = &self.shared.harness
            && !harness.connected.swap(true, Ordering::Relaxed)
        {
            let update = capabilities_update(
                harness.agent_capabilities.clone(),
                harness.nori_client_advertised,
                true,
                harness.goal_ext_advertised,
            );
            let _ = harness
                .backend_event_tx
                .send(BackendEvent::Public(SessionEvent::Nori(
                    nori_protocol::NoriEvent::CapabilitiesChanged(public_nori_capabilities(update)),
                )))
                .await;
        }
        if context.peer.peer_info().is_none() {
            context.peer.set_peer_info(request);
        }
        Ok(self.get_info())
    }
}

fn tool_success(body: serde_json::Value) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(body.to_string())])
}

fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

fn goal_json(goal: thread_goal::ThreadGoalSnapshot) -> serde_json::Value {
    serde_json::json!({
        "objective": goal.objective,
        "status": status_label(goal.status),
        "tokens_used": goal.tokens_used,
        "token_budget": null,
        "tokens_remaining": null,
        "time_used_seconds": goal.time_used_seconds,
        "created_at": goal.created_at,
        "updated_at": goal.updated_at,
    })
}

fn status_label(status: GoalStatus) -> &'static str {
    match status {
        GoalStatus::Active => "active",
        GoalStatus::Paused => "paused",
        GoalStatus::Blocked => "blocked",
        GoalStatus::UsageLimited => "usage_limited",
        GoalStatus::BudgetLimited => "budget_limited",
        GoalStatus::Complete => "complete",
    }
}

/// Loopback `nori-client` MCP server. Bound on first use and torn down on drop.
pub(crate) struct NoriClientServer {
    url: String,
    authorization_header_value: String,
    nori_tv: Option<(String, Arc<nori_tv::TvLink>)>,
    task: tokio::task::JoinHandle<()>,
}

impl NoriClientServer {
    pub(crate) async fn spawn(shared: NoriClientShared) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .context("failed to bind local nori-client MCP server")?;
        let origin = format!("http://{}", listener.local_addr()?);
        let url = format!("{origin}/mcp");
        let nori_tv = shared
            .nori_tv
            .as_ref()
            .map(|tv| (format!("{origin}{NORI_TV_PATH}"), Arc::clone(&tv.link)));
        let authorization_header_value = format!("Bearer {}", uuid::Uuid::new_v4());
        let expected_authorization = Arc::new(authorization_header_value.clone());

        let service = StreamableHttpService::new(
            move || Ok(NoriClientService::new(shared.clone())),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig::default()
                .with_legacy_session_mode(false)
                .with_sse_keep_alive(None),
        );
        let mut router = axum::Router::new().nest_service("/mcp", service);
        if let Some((_, link)) = &nori_tv {
            router = router.merge(nori_tv::proxy::router(NORI_TV_PATH, Arc::clone(link)));
        }
        let router = router.layer(middleware::from_fn_with_state(
            expected_authorization,
            require_bearer_token,
        ));
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let _ = ready_tx.send(());
            if let Err(err) = axum::serve(listener, router).await {
                tracing::debug!("nori-client MCP server stopped: {err}");
            }
        });
        ready_rx
            .await
            .context("nori-client MCP server task exited before becoming ready")?;

        Ok(Self {
            url,
            authorization_header_value,
            nori_tv,
            task,
        })
    }

    #[cfg(test)]
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    fn authorization_header(&self) -> acp::HttpHeader {
        acp::HttpHeader::new("Authorization", self.authorization_header_value.clone())
    }

    pub(super) fn as_mcp_server(&self) -> acp::McpServer {
        acp::McpServer::Http(
            acp::McpServerHttp::new("nori-client", self.url.clone())
                .headers(vec![self.authorization_header()]),
        )
    }

    /// Add `nori-client`, and `nori-tv` once a TV is linked. A server that the
    /// user configured under that name wins.
    pub(super) fn advertise(&self, mcp_servers: &mut Vec<acp::McpServer>) {
        mcp_servers.push(self.as_mcp_server());
        let Some((url, link)) = &self.nori_tv else {
            return;
        };
        let taken = mcp_servers.iter().any(|server| {
            serde_json::to_value(server).is_ok_and(|server| server["name"] == NORI_TV_SERVER)
        });
        if link.is_linked() && !taken {
            mcp_servers.push(acp::McpServer::Http(
                acp::McpServerHttp::new(NORI_TV_SERVER, url.clone())
                    .headers(vec![self.authorization_header()]),
            ));
        }
    }
}

impl Drop for NoriClientServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(super) struct PendingNoriClientServer {
    server: Option<NoriClientServer>,
    connected: Arc<AtomicBool>,
    previous_connected: bool,
    committed: bool,
}

impl PendingNoriClientServer {
    pub(super) async fn commit(mut self, http_server: &Arc<Mutex<Option<NoriClientServer>>>) {
        *http_server.lock().await = self.server.take();
        self.committed = true;
    }
}

impl Drop for PendingNoriClientServer {
    fn drop(&mut self) {
        if !self.committed {
            self.connected
                .store(self.previous_connected, Ordering::Relaxed);
        }
    }
}

async fn require_bearer_token(
    State(expected): State<Arc<String>>,
    request: Request<Body>,
    next: Next,
) -> std::result::Result<Response, StatusCode> {
    if request
        .headers()
        .get(AUTHORIZATION)
        .is_some_and(|value| value.as_bytes() == expected.as_bytes())
    {
        Ok(next.run(request).await)
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

pub(super) fn capabilities_update_for_session(
    connection: &AcpConnection,
    connected: &AtomicBool,
) -> crate::normalized::SessionCapabilitiesView {
    capabilities_update_for_nori_client(
        connection,
        connection.capabilities().mcp_capabilities.http,
        connected.load(Ordering::Relaxed),
    )
}

pub(super) fn capabilities_update_for_nori_client(
    connection: &AcpConnection,
    nori_client_advertised: bool,
    nori_client_initialized: bool,
) -> crate::normalized::SessionCapabilitiesView {
    let goal_ext_advertised =
        goal_ext::GoalExtCapability::from_initialize_meta(connection.initialize_meta()).is_some();
    capabilities_update(
        agent_capabilities_view(connection),
        nori_client_advertised,
        nori_client_initialized,
        goal_ext_advertised,
    )
}

/// Project the agent's ACP capabilities into the client-facing view.
pub(crate) fn agent_capabilities_view(
    connection: &AcpConnection,
) -> crate::normalized::AgentCapabilitiesView {
    let capabilities = connection.capabilities();
    crate::normalized::AgentCapabilitiesView {
        http_mcp: capabilities.mcp_capabilities.http,
        load_session: capabilities.load_session,
        session_list: capabilities.session_capabilities.list.is_some(),
        session_resume: capabilities.session_capabilities.resume.is_some(),
        session_close: capabilities.session_capabilities.close.is_some(),
        session_fork: capabilities.session_capabilities.fork.is_some(),
    }
}

fn capabilities_update(
    agent: crate::normalized::AgentCapabilitiesView,
    nori_client_advertised: bool,
    nori_client_initialized: bool,
    goal_ext_advertised: bool,
) -> crate::normalized::SessionCapabilitiesView {
    let goal_available = nori_client_advertised || goal_ext_advertised;
    crate::normalized::SessionCapabilitiesView {
        agent,
        nori_client: crate::normalized::NoriClientCapabilitiesView {
            advertised: nori_client_advertised,
            initialized: nori_client_initialized,
        },
        builtin_commands: HashMap::from([(
            "goal".to_string(),
            nori_protocol::CommandAvailability {
                enabled: goal_available,
                reason: (!goal_available).then(|| {
                    "The active agent advertises neither HTTP MCP support nor the goal extension, so /goal is unavailable."
                        .to_string()
                }),
            },
        )]),
    }
}

pub(super) async fn register_for_session(
    connection: &AcpConnection,
    mcp_servers: &mut Vec<acp::McpServer>,
    thread_goal_state: Arc<Mutex<thread_goal::ThreadGoalState>>,
    backend_event_tx: mpsc::Sender<BackendEvent>,
    connected: Arc<AtomicBool>,
    delegation_context: Option<crate::session_manager::DelegationContext>,
    nori_home: &std::path::Path,
) -> Result<Option<PendingNoriClientServer>> {
    if !connection.capabilities().mcp_capabilities.http {
        return Ok(None);
    }

    let mut shared = NoriClientShared::new(
        thread_goal_state,
        backend_event_tx,
        Arc::clone(&connected),
        agent_capabilities_view(connection),
        true,
        goal_ext::GoalExtCapability::from_initialize_meta(connection.initialize_meta()).is_some(),
    );
    shared.delegation_context = delegation_context;
    shared.nori_tv = match nori_tv::TvLink::new(nori_home) {
        Ok(link) => Some(NoriTv {
            link: Arc::new(link),
            offered: nori_tv::read_offer(nori_home),
        }),
        Err(error) => {
            warn!("Nori TV is not available in this session: {error}");
            None
        }
    };
    let next_server = NoriClientServer::spawn(shared).await?;
    let previous_connected = connected.swap(false, Ordering::Relaxed);
    next_server.advertise(mcp_servers);

    Ok(Some(PendingNoriClientServer {
        server: Some(next_server),
        connected,
        previous_connected,
        committed: false,
    }))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn test_agent_capabilities() -> crate::normalized::AgentCapabilitiesView {
        crate::normalized::AgentCapabilitiesView {
            http_mcp: true,
            load_session: false,
            session_list: false,
            session_resume: false,
            session_close: false,
            session_fork: false,
        }
    }

    #[test]
    fn goal_command_enabled_by_goal_extension_without_nori_client() {
        let view = capabilities_update(test_agent_capabilities(), false, false, true);
        let goal = view.builtin_commands.get("goal").expect("goal command");
        assert!(goal.enabled);
        assert_eq!(goal.reason, None);
    }

    #[test]
    fn goal_command_disabled_without_nori_client_or_goal_extension() {
        let view = capabilities_update(test_agent_capabilities(), false, false, false);
        let goal = view.builtin_commands.get("goal").expect("goal command");
        assert!(!goal.enabled);
        assert!(goal.reason.as_deref().is_some_and(|reason| {
            reason.contains("neither HTTP MCP support nor the goal extension")
        }));
    }

    fn service() -> NoriClientService {
        let (backend_event_tx, _backend_event_rx) = mpsc::channel(8);
        NoriClientService::new(NoriClientShared::new(
            Arc::new(Mutex::new(thread_goal::ThreadGoalState::default())),
            backend_event_tx,
            Arc::new(AtomicBool::new(false)),
            test_agent_capabilities(),
            true,
            false,
        ))
    }

    fn tool_text(result: &CallToolResult) -> &str {
        result.content[0]
            .as_text()
            .expect("tool result should contain text content")
            .text
            .as_str()
    }

    fn is_error(result: &CallToolResult) -> bool {
        result.is_error.unwrap_or(false)
    }

    fn parsed_tool_text(result: &CallToolResult) -> serde_json::Value {
        serde_json::from_str(tool_text(result)).expect("tool text should be json")
    }

    async fn create(service: &NoriClientService, objective: &str) -> CallToolResult {
        service
            .create_goal(Parameters(CreateGoalRequest {
                objective: objective.to_string(),
            }))
            .await
            .expect("create_goal should not fail at the protocol level")
    }

    async fn get(service: &NoriClientService) -> CallToolResult {
        service
            .get_goal()
            .await
            .expect("get_goal should not fail at the protocol level")
    }

    async fn update(service: &NoriClientService, status: GoalCompletion) -> CallToolResult {
        service
            .update_goal(Parameters(UpdateGoalRequest { status }))
            .await
            .expect("update_goal should not fail at the protocol level")
    }

    fn authenticated_transport(
        url: String,
        authorization_header_value: String,
    ) -> impl rmcp::transport::Transport<rmcp::RoleClient> {
        use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;

        let bearer_token = authorization_header_value
            .strip_prefix("Bearer ")
            .expect("generated Authorization header should be a bearer token")
            .to_string();
        let config = StreamableHttpClientTransportConfig::with_uri(url).auth_header(bearer_token);
        rmcp::transport::StreamableHttpClientTransport::from_config(config)
    }

    #[test]
    fn get_info_advertises_nori_client_surface() {
        let info = service().get_info();
        assert_eq!(info.server_info.name, "nori-client");
        assert!(info.capabilities.tools.is_some());
        assert!(info.capabilities.resources.is_some());
        assert!(info.capabilities.prompts.is_some());
    }

    #[tokio::test]
    async fn get_goal_returns_null_without_goal() {
        let result = get(&service()).await;
        assert!(!is_error(&result));
        assert_eq!(parsed_tool_text(&result), json!({ "goal": null }));
    }

    #[tokio::test]
    async fn create_goal_creates_active_goal_and_emits_event() {
        let (backend_event_tx, mut backend_event_rx) = mpsc::channel(8);
        let service = NoriClientService::new(NoriClientShared::new(
            Arc::new(Mutex::new(thread_goal::ThreadGoalState::default())),
            backend_event_tx,
            Arc::new(AtomicBool::new(false)),
            test_agent_capabilities(),
            true,
            false,
        ));

        let create_result = create(&service, "Ship the ACP goal bridge").await;
        assert!(!is_error(&create_result));
        assert!(tool_text(&create_result).contains("Ship the ACP goal bridge"));

        let emitted_event = tokio::time::timeout(
            std::time::Duration::from_millis(200),
            backend_event_rx.recv(),
        )
        .await
        .expect("create_goal should emit a client event before timeout")
        .expect("create_goal should emit a client event");
        match emitted_event {
            BackendEvent::Public(SessionEvent::Nori(nori_protocol::NoriEvent::GoalChanged(
                Some(goal),
            ))) => assert_eq!(goal.objective, "Ship the ACP goal bridge"),
            other => panic!("expected thread goal update, got {other:?}"),
        }

        let get_result = get(&service).await;
        let goal = &parsed_tool_text(&get_result)["goal"];
        assert_eq!(goal["status"], "active");
        assert_eq!(goal["objective"], "Ship the ACP goal bridge");
    }

    #[tokio::test]
    async fn create_goal_rejects_existing_goal() {
        let service = service();
        assert!(!is_error(&create(&service, "First goal").await));

        let second = create(&service, "Second goal").await;
        assert!(is_error(&second));
        assert!(tool_text(&second).contains("already has a goal"));

        let goal = parsed_tool_text(&get(&service).await);
        assert_eq!(goal["goal"]["objective"], "First goal");
    }

    #[tokio::test]
    async fn update_goal_marks_goal_complete() {
        let service = service();
        assert!(!is_error(&create(&service, "Finish completely").await));

        let complete = update(&service, GoalCompletion::Complete).await;
        assert!(!is_error(&complete));
        assert_eq!(parsed_tool_text(&complete)["goal"]["status"], "complete");
    }

    #[tokio::test]
    async fn update_goal_marks_goal_blocked() {
        let service = service();
        assert!(!is_error(&create(&service, "Finish carefully").await));

        let blocked = update(&service, GoalCompletion::Blocked).await;
        assert!(!is_error(&blocked));
        assert_eq!(parsed_tool_text(&blocked)["goal"]["status"], "blocked");
    }

    #[tokio::test]
    async fn update_goal_reports_missing_goal() {
        let result = update(&service(), GoalCompletion::Complete).await;
        assert!(is_error(&result));
        assert!(tool_text(&result).contains("no goal exists"));
    }

    /// End-to-end: a real spec-compliant rmcp client connects to the loopback
    /// server over HTTP, exercising the streamable-HTTP transport, the
    /// `initialize` handshake (which must flip `connected`), tool discovery, and
    /// a `create_goal` round-trip, i.e. the path a real ACP agent takes.
    #[tokio::test]
    async fn real_mcp_client_round_trips_over_http() {
        use rmcp::ServiceExt;
        use rmcp::model::CallToolRequestParams;

        let connected = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(thread_goal::ThreadGoalState::default()));
        let (backend_event_tx, _backend_event_rx) = mpsc::channel(8);
        let server = NoriClientServer::spawn(NoriClientShared::new(
            Arc::clone(&state),
            backend_event_tx,
            Arc::clone(&connected),
            test_agent_capabilities(),
            true,
            false,
        ))
        .await
        .expect("nori-client server should spawn");

        let transport = authenticated_transport(
            server.url().to_string(),
            server.authorization_header_value.clone(),
        );
        let client = ()
            .serve(transport)
            .await
            .expect("rmcp client should complete the initialize handshake");

        assert!(
            connected.load(Ordering::Relaxed),
            "initialize handshake must flip the connected gate"
        );
        assert_eq!(
            client
                .peer()
                .peer_info()
                .expect("server info")
                .protocol_version,
            ProtocolVersion::V_2024_11_05,
        );
        let discovery = client
            .discover(rmcp::model::RequestMetaObject::with_client_context(
                ProtocolVersion::V_2024_11_05,
                Implementation::new("nori-test", "1"),
                rmcp::model::ClientCapabilities::default(),
            ))
            .await;
        assert!(
            matches!(discovery, Err(rmcp::service::ServiceError::McpError(error)) if error.code == rmcp::model::ErrorCode::METHOD_NOT_FOUND)
        );
        let instructions = client
            .peer()
            .peer_info()
            .and_then(|info| info.instructions.clone())
            .expect("initialized nori-client instructions");
        assert!(instructions.contains("Nori CLI is the authoritative owner of this goal state"));
        assert!(instructions.contains(
            "Do not use native or unqualified `create_goal`, `get_goal`, or `update_goal` tools"
        ));
        assert!(instructions.contains("`get_goal` from the `nori-client` MCP server"));
        assert!(instructions.contains("`update_goal` from the `nori-client` MCP server"));

        let tools = client
            .list_all_tools()
            .await
            .expect("client should list tools");
        let tool_names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
        assert!(tool_names.contains(&"get_goal"));
        assert!(tool_names.contains(&"create_goal"));
        assert!(tool_names.contains(&"update_goal"));
        assert!(
            !tool_names.contains(&"delegate"),
            "unmanaged sessions do not advertise delegation"
        );

        let create = client
            .call_tool(
                CallToolRequestParams::new("create_goal").with_arguments(
                    serde_json::json!({ "objective": "Round-trip over real MCP" })
                        .as_object()
                        .expect("object")
                        .clone(),
                ),
            )
            .await
            .expect("create_goal call should succeed");
        assert_eq!(create.is_error, Some(false));

        let get = client
            .call_tool(CallToolRequestParams::new("get_goal"))
            .await
            .expect("get_goal call should succeed");
        let goal_text = get.content[0]
            .as_text()
            .expect("get_goal returns text")
            .text
            .as_str();
        let goal: serde_json::Value = serde_json::from_str(goal_text).expect("goal json");
        assert_eq!(goal["goal"]["objective"], "Round-trip over real MCP");
        assert_eq!(goal["goal"]["status"], "active");

        client.cancel().await.expect("client should shut down");
    }

    #[tokio::test]
    async fn real_mcp_client_discovers_context_resources_over_http() {
        use std::collections::BTreeSet;

        use rmcp::ServiceExt;
        use rmcp::model::ReadResourceRequestParams;
        use rmcp::model::ResourceContents;

        let connected = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(thread_goal::ThreadGoalState::default()));
        let (backend_event_tx, _backend_event_rx) = mpsc::channel(8);
        let server = NoriClientServer::spawn(NoriClientShared::new(
            Arc::clone(&state),
            backend_event_tx,
            Arc::clone(&connected),
            test_agent_capabilities(),
            true,
            false,
        ))
        .await
        .expect("nori-client server should spawn");

        let transport = authenticated_transport(
            server.url().to_string(),
            server.authorization_header_value.clone(),
        );
        let client = ()
            .serve(transport)
            .await
            .expect("rmcp client should complete the initialize handshake");

        let resources = client
            .list_all_resources()
            .await
            .expect("client should list resources");
        let resource_uris: BTreeSet<&str> = resources
            .iter()
            .map(|resource| resource.uri.as_str())
            .collect();
        assert_eq!(
            resource_uris,
            BTreeSet::from([
                "nori://context/cli",
                "nori://context/repo",
                "nori://help/acp-wire-logs",
                "nori://help/custom-acp-agent",
            ])
        );

        let context = client
            .read_resource(ReadResourceRequestParams::new(
                "nori://context/cli".to_string(),
            ))
            .await
            .expect("client should read CLI context");
        assert_eq!(context.contents.len(), 1);
        let ResourceContents::TextResourceContents { text, .. } = &context.contents[0] else {
            panic!("CLI context should be text");
        };
        assert!(text.contains("terminal harness for agent sessions"));
        assert!(text.contains("internal-only, backend-owned MCP server"));
        assert!(text.contains("https://github.com/tilework-tech/nori-cli"));

        let repo = client
            .read_resource(ReadResourceRequestParams::new(
                "nori://context/repo".to_string(),
            ))
            .await
            .expect("client should read repo source context");
        let ResourceContents::TextResourceContents { text, .. } = &repo.contents[0] else {
            panic!("repo context should be text");
        };
        assert!(text.contains("answering Nori CLI questions"));
        assert!(text.contains("nori-rs/acp"));
        assert!(text.contains("nori-rs/tui"));

        let custom_agent = client
            .read_resource(ReadResourceRequestParams::new(
                "nori://help/custom-acp-agent".to_string(),
            ))
            .await
            .expect("client should read custom ACP agent help");
        let ResourceContents::TextResourceContents { text, .. } = &custom_agent.contents[0] else {
            panic!("custom ACP agent help should be text");
        };
        assert!(text.contains("[[agents]]"));
        assert!(text.contains("exactly one distribution block"));
        assert!(text.contains("[agents.distribution.uvx]"));

        let wire_logs = client
            .read_resource(ReadResourceRequestParams::new(
                "nori://help/acp-wire-logs".to_string(),
            ))
            .await
            .expect("client should read ACP wire logs help");
        let ResourceContents::TextResourceContents { text, .. } = &wire_logs.contents[0] else {
            panic!("ACP wire logs help should be text");
        };
        assert!(text.contains("off by default"));
        assert!(text.contains("many MB per log file"));
        assert!(text.contains("sensitive environment variables or command output"));
        assert!(text.contains("[acp_proxy]"));
        assert!(text.contains("$NORI_HOME/acp-wire"));
        assert!(text.contains("direction"));

        client.cancel().await.expect("client should shut down");
    }

    #[tokio::test]
    async fn real_mcp_client_discovers_workflow_prompts_over_http() {
        use std::collections::BTreeSet;

        use rmcp::ServiceExt;
        use rmcp::model::GetPromptRequestParams;

        let connected = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(thread_goal::ThreadGoalState::default()));
        let (backend_event_tx, _backend_event_rx) = mpsc::channel(8);
        let server = NoriClientServer::spawn(NoriClientShared::new(
            Arc::clone(&state),
            backend_event_tx,
            Arc::clone(&connected),
            test_agent_capabilities(),
            true,
            false,
        ))
        .await
        .expect("nori-client server should spawn");

        let transport = authenticated_transport(
            server.url().to_string(),
            server.authorization_header_value.clone(),
        );
        let client = ()
            .serve(transport)
            .await
            .expect("rmcp client should complete the initialize handshake");

        let prompts = client
            .list_all_prompts()
            .await
            .expect("client should list prompts");
        let prompt_names: BTreeSet<&str> =
            prompts.iter().map(|prompt| prompt.name.as_str()).collect();
        assert_eq!(
            prompt_names,
            BTreeSet::from([
                "answer_nori_cli_question",
                "debug_acp_wire_protocol",
                "register_custom_acp_agent",
            ])
        );

        let prompt = client
            .get_prompt(GetPromptRequestParams::new(
                "answer_nori_cli_question".to_string(),
            ))
            .await
            .expect("client should get source Q&A prompt");
        assert_eq!(prompt.messages.len(), 1);
        let Some(content) = prompt.messages[0].content.as_text() else {
            panic!("source Q&A prompt should be text");
        };
        assert!(content.text.contains("nori://context/repo"));
        assert!(content.text.contains("Nori CLI"));

        let prompt = client
            .get_prompt(GetPromptRequestParams::new(
                "debug_acp_wire_protocol".to_string(),
            ))
            .await
            .expect("client should get ACP wire debug prompt");
        let Some(content) = prompt.messages[0].content.as_text() else {
            panic!("ACP wire debug prompt should be text");
        };
        assert!(content.text.contains("nori://help/acp-wire-logs"));
        assert!(
            content
                .text
                .contains("timestamp-ordered request/response timeline")
        );
        assert!(content.text.contains("first divergent protocol boundary"));

        client.cancel().await.expect("client should shut down");
    }

    #[tokio::test]
    async fn nori_tv_appears_when_offered_and_once_linked() {
        use rmcp::ServiceExt;

        let home = tempfile::tempdir().expect("tempdir");
        let spawn = |offered| {
            let shared = NoriClientShared {
                nori_tv: Some(NoriTv {
                    link: Arc::new(nori_tv::TvLink::new(home.path()).expect("link")),
                    offered,
                }),
                ..NoriClientShared::default()
            };
            NoriClientServer::spawn(shared)
        };
        let advertised = |server: &NoriClientServer, mut servers: Vec<acp::McpServer>| {
            server.advertise(&mut servers);
            serde_json::to_value(servers).expect("json")
        };

        for offered in [false, true] {
            let server = spawn(offered).await.expect("server");
            let transport = authenticated_transport(
                server.url().to_string(),
                server.authorization_header_value.clone(),
            );
            let client = ().serve(transport).await.expect("client");
            let tools = client.list_all_tools().await.expect("tools");
            assert_eq!(
                tools.iter().any(|tool| tool.name == "link_nori_tv"),
                offered
            );
            client.cancel().await.expect("client should shut down");
        }

        let server = spawn(true).await.expect("server");
        let unlinked = advertised(&server, Vec::new());
        assert_eq!(unlinked.as_array().expect("servers").len(), 1);

        std::fs::write(
            home.path().join("nori-tv-link.json"),
            json!({
                "connector_id": "connector",
                "access_token": "pca_secret",
                "refresh_token": "pcr_secret",
                "access_expires_at": "2030-01-01T00:00:00Z",
            })
            .to_string(),
        )
        .expect("write link");
        let linked = advertised(&server, Vec::new());
        assert_eq!(linked[1]["name"], "nori-tv");
        assert_eq!(
            linked[1]["url"],
            server.url().replace("/mcp", "/nori-tv").as_str()
        );
        assert_eq!(linked[1]["headers"], linked[0]["headers"]);
        assert!(!linked.to_string().contains("secret"));

        let own = acp::McpServer::Http(acp::McpServerHttp::new("nori-tv", "https://own.example"));
        let configured = advertised(&server, vec![own]);
        assert_eq!(configured.as_array().expect("servers").len(), 2);
        assert_eq!(configured[0]["url"], "https://own.example");
    }
}
