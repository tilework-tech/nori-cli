//! ACP agent registry
//!
//! Provides configuration for ACP agents (subprocess command and args)
//! with embedded provider info to avoid circular dependencies with core.
//!
//! ## Agent Names
//! - `claude-code` - Anthropic's Claude Code CLI agent
//! - `codex` - OpenAI's Codex CLI agent
//! - `gemini` - Google Antigravity
//! - `grok-build` - xAI Grok Build
//! - `opencode` - OpenCode with its configured providers
//! - `cursor` - Cursor Agent
//! - `hermes` - Nous Research Hermes Agent
//! - `pi` - Earendil's Pi, through OpenMA's ACP adapter
//!
//! Agents described by registry metadata (`crate::catalog`), such as Goose,
//! follow the built-in and custom agents.
//!
//! ## Provider Names
//! - `anthropic` - Anthropic
//! - `openai` - OpenAI
//! - `google` - Google
//! - `xai` - xAI
//! - `cursor` - Cursor
//! - `nous-research` - Nous Research
//! - `earendil` - Earendil

use anyhow::Context;
use anyhow::Result;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;
use std::sync::RwLock;
use std::time::Duration;

use nori_config::AgentConfigToml;

pub use crate::adapter_launch::set_adapter_launch_overrides;
use crate::catalog::CatalogAgent;
use nori_config::ResolvedDistribution;

/// Default idle timeout for ACP streaming (5 minutes)
const DEFAULT_STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(300);

fn codex_config_with_native_goals_disabled(config: Option<&str>) -> Result<String> {
    let mut config = match config {
        Some(config) => serde_json::from_str::<serde_json::Value>(config)
            .context("CODEX_CONFIG must be valid JSON")?,
        None => serde_json::json!({}),
    };
    let config = config
        .as_object_mut()
        .context("CODEX_CONFIG must contain a JSON object")?;
    let features = config
        .entry("features")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .context("CODEX_CONFIG features must contain a JSON object")?;
    features.insert("goals".to_string(), false.into());

    serde_json::to_string(config).context("failed to serialize CODEX_CONFIG")
}

/// Merge a `model` key into a `CODEX_CONFIG` JSON object, preserving any other
/// keys already present (e.g. the goals-disabled flag).
fn codex_config_with_model(config: Option<&str>, model: &str) -> Result<String> {
    let mut value = match config {
        Some(config) => serde_json::from_str::<serde_json::Value>(config)
            .context("CODEX_CONFIG must be valid JSON")?,
        None => serde_json::json!({}),
    };
    value
        .as_object_mut()
        .context("CODEX_CONFIG must contain a JSON object")?
        .insert("model".to_string(), model.into());
    serde_json::to_string(&value).context("failed to serialize CODEX_CONFIG")
}

/// How a chosen model id is delivered to an agent subprocess at spawn time.
///
/// Runtime model changes go over the live ACP `session/set_config_option` RPC,
/// but adapters reject models outside their advertised catalog. To run such a
/// model, nori forces it through the agent's own out-of-band channel at spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelInjection {
    /// Set an environment variable to the model id.
    Env { var: String },
    /// Append a CLI flag followed by the model id.
    Arg { flag: String },
    /// Merge the model id into the `CODEX_CONFIG` JSON object.
    CodexConfig,
    /// No known channel; the model can only be set via the live ACP RPC.
    None,
}

impl ModelInjection {
    /// Resolve a custom agent's declared model-override config into a strategy.
    /// `env` wins if both `env` and `arg` are set.
    fn from_override(over: &nori_config::ModelOverrideToml) -> Self {
        if let Some(var) = &over.env {
            ModelInjection::Env { var: var.clone() }
        } else if let Some(flag) = &over.arg {
            ModelInjection::Arg { flag: flag.clone() }
        } else {
            ModelInjection::None
        }
    }
}

// =============================================================================
// Core Enums
// =============================================================================

/// A model that an agent's ACP adapter does not advertise but that generally
/// works when forced via spawn-time model injection. Surfaced under the model
/// picker's "Other" section and deduplicated against the advertised catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OtherModel {
    /// The model id forced through the agent's injection channel.
    pub id: &'static str,
    /// Friendly label shown in the picker.
    pub label: &'static str,
}

/// ACP agent identifier
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentKind {
    /// Anthropic's Claude Code CLI
    ClaudeCode,
    /// OpenAI's Codex CLI
    Codex,
    /// Google Antigravity, retaining its original Gemini identifier.
    Gemini,
    /// xAI Grok Build.
    GrokBuild,
    /// OpenCode with its native provider configuration.
    OpenCode,
    /// Cursor CLI in ACP mode.
    Cursor,
    /// Nous Research Hermes Agent.
    Hermes,
    /// Earendil's Pi coding agent, through OpenMA's ACP adapter.
    Pi,
}

impl AgentKind {
    /// Get the slug (string identifier) for this agent
    pub fn slug(&self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "claude-code",
            AgentKind::Codex => "codex",
            AgentKind::Gemini => "gemini",
            AgentKind::GrokBuild => "grok-build",
            AgentKind::OpenCode => "opencode",
            AgentKind::Cursor => "cursor",
            AgentKind::Hermes => "hermes",
            AgentKind::Pi => "pi",
        }
    }

    /// Get the display name for this agent
    pub fn display_name(&self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "Claude Code",
            AgentKind::Codex => "Codex",
            AgentKind::Gemini => "Antigravity",
            AgentKind::GrokBuild => "Grok Build",
            AgentKind::OpenCode => "OpenCode",
            AgentKind::Cursor => "Cursor Agent",
            AgentKind::Hermes => "Hermes Agent",
            AgentKind::Pi => "Pi",
        }
    }

    /// Get the context window size (in tokens) for this agent.
    ///
    /// These are approximate values based on typical model configurations:
    /// - Claude Code: 1M tokens
    /// - Codex: 258K tokens
    /// - Gemini: 1M tokens
    ///
    /// Grok Build and Pi depend on the model chosen at runtime.
    pub fn context_window_size(&self) -> Option<i64> {
        match self {
            AgentKind::ClaudeCode => Some(1_000_000),
            AgentKind::Codex => Some(258_000),
            AgentKind::Gemini => Some(1_000_000),
            AgentKind::GrokBuild
            | AgentKind::OpenCode
            | AgentKind::Cursor
            | AgentKind::Hermes
            | AgentKind::Pi => None,
        }
    }

    /// Get the provider for this agent
    pub fn provider(&self) -> Provider {
        match self {
            AgentKind::ClaudeCode => Provider::Anthropic,
            AgentKind::Codex => Provider::OpenAI,
            AgentKind::Gemini => Provider::Google,
            AgentKind::GrokBuild => Provider::Xai,
            AgentKind::OpenCode => Provider::OpenCode,
            AgentKind::Cursor => Provider::Cursor,
            AgentKind::Hermes => Provider::NousResearch,
            AgentKind::Pi => Provider::Earendil,
        }
    }

    /// Get all agent variants
    pub fn all() -> &'static [AgentKind] {
        &[
            AgentKind::ClaudeCode,
            AgentKind::Codex,
            AgentKind::Gemini,
            AgentKind::GrokBuild,
            AgentKind::OpenCode,
            AgentKind::Cursor,
            AgentKind::Hermes,
            AgentKind::Pi,
        ]
    }

    /// The out-of-band channel this built-in agent uses to receive a forced
    /// model id at spawn time. Agents without an injection channel negotiate models over ACP.
    pub fn model_injection(&self) -> ModelInjection {
        match self {
            AgentKind::ClaudeCode => ModelInjection::Env {
                var: "ANTHROPIC_MODEL".to_string(),
            },
            AgentKind::Gemini
            | AgentKind::GrokBuild
            | AgentKind::OpenCode
            | AgentKind::Hermes
            | AgentKind::Pi => ModelInjection::None,
            AgentKind::Codex => ModelInjection::CodexConfig,
            AgentKind::Cursor => ModelInjection::Arg {
                flag: "--model".to_string(),
            },
        }
    }

    /// Get the base directory for transcript files, relative to home directory.
    ///
    /// Returns the path where this agent stores session transcript files.
    pub fn transcript_base_dir(&self) -> Option<&'static str> {
        match self {
            AgentKind::ClaudeCode => Some(".claude/projects"),
            AgentKind::Codex => Some(".codex/sessions"),
            AgentKind::Gemini
            | AgentKind::GrokBuild
            | AgentKind::OpenCode
            | AgentKind::Cursor
            | AgentKind::Hermes
            | AgentKind::Pi => None,
        }
    }

    /// Get authentication hint for this agent.
    ///
    /// Returns actionable instructions on how to authenticate with this agent's provider.
    pub fn auth_hint(&self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "Run /login for instructions, or set ANTHROPIC_API_KEY.",
            AgentKind::Codex => "Run /login to authenticate, or set OPENAI_API_KEY.",
            AgentKind::Gemini => "Run /login for Antigravity instructions, or set GEMINI_API_KEY.",
            AgentKind::Hermes => {
                "Run `hermes model` in another terminal to configure the provider and its credentials."
            }
            AgentKind::GrokBuild => "Run /login for Grok Build instructions, or set XAI_API_KEY.",
            AgentKind::OpenCode => {
                "Run `opencode auth login` in another terminal or configure a provider in OpenCode."
            }
            AgentKind::Cursor => {
                "Run `agent login` (or `cursor-agent login`) in another terminal, or set CURSOR_API_KEY to a user API key from your Cursor dashboard."
            }
            AgentKind::Pi => {
                "Use Pi's /login for native sign-in, or configure a named API connection."
            }
        }
    }

    /// Parse an agent from a string slug
    pub fn from_slug(slug: &str) -> Option<AgentKind> {
        let normalized = slug.to_lowercase();
        match normalized.as_str() {
            "claude-code" | "claude" | "claude-acp" | "claude-4.5" => Some(AgentKind::ClaudeCode),
            "codex" | "codex-acp" => Some(AgentKind::Codex),
            "gemini" | "gemini-acp" | "gemini-2.5-flash" | "antigravity" | "antigravity-acp"
            | "agy" => Some(AgentKind::Gemini),
            "hermes" | "hermes-agent" => Some(AgentKind::Hermes),
            "grok-build" | "grok" => Some(AgentKind::GrokBuild),
            "opencode" | "opencode-v2" => Some(AgentKind::OpenCode),
            "cursor" | "cursor-agent" => Some(AgentKind::Cursor),
            "pi" | "pi-acp" => Some(AgentKind::Pi),
            _ => None,
        }
    }

    /// Curated models this agent's ACP adapter does not advertise but that
    /// generally work when forced via spawn-time injection. Shown under the
    /// model picker's "Other" section; deduplicated at render time against the
    /// agent's advertised catalog.
    pub fn other_models(self) -> &'static [OtherModel] {
        match self {
            AgentKind::ClaudeCode => &[
                OtherModel {
                    id: "claude-opus-4-8",
                    label: "Opus 4.8",
                },
                OtherModel {
                    id: "claude-opus-4-7",
                    label: "Opus 4.7",
                },
                OtherModel {
                    id: "claude-opus-4-6",
                    label: "Opus 4.6",
                },
                OtherModel {
                    id: "claude-sonnet-4-6",
                    label: "Sonnet 4.6",
                },
            ],
            AgentKind::Codex => &[OtherModel {
                id: "gpt-5.3-codex",
                label: "GPT-5.3-Codex",
            }],
            AgentKind::Gemini
            | AgentKind::GrokBuild
            | AgentKind::OpenCode
            | AgentKind::Cursor
            | AgentKind::Hermes
            | AgentKind::Pi => &[],
        }
    }
}

impl fmt::Display for AgentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.slug())
    }
}

/// Model provider identifier
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    /// Anthropic
    Anthropic,
    /// OpenAI
    OpenAI,
    /// Google
    Google,
    /// xAI
    Xai,
    /// The model provider selected in OpenCode.
    OpenCode,
    /// Cursor
    Cursor,
    /// Nous Research
    NousResearch,
    /// Earendil, the maker of Pi
    Earendil,
}

impl Provider {
    /// Get the slug (string identifier) for this provider
    pub fn slug(&self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::OpenAI => "openai",
            Provider::Google => "google",
            Provider::Xai => "xai",
            Provider::OpenCode => "opencode",
            Provider::Cursor => "cursor",
            Provider::NousResearch => "nous-research",
            Provider::Earendil => "earendil",
        }
    }

    /// Get the display name for this provider
    pub fn display_name(&self) -> &'static str {
        match self {
            Provider::Anthropic => "Anthropic",
            Provider::OpenAI => "OpenAI",
            Provider::Google => "Google",
            Provider::Xai => "xAI",
            Provider::OpenCode => "Configured in OpenCode",
            Provider::Cursor => "Cursor",
            Provider::NousResearch => "Nous Research",
            Provider::Earendil => "Earendil",
        }
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.slug())
    }
}

/// Package manager used to install/run the agent
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackageManager {
    /// npm (Node Package Manager)
    Npm,
    /// bun
    Bun,
}

impl PackageManager {
    /// Get the command name for this package manager
    pub fn command(&self) -> &'static str {
        match self {
            PackageManager::Npm => "npx",
            PackageManager::Bun => "bunx",
        }
    }

    /// Get the display name for this package manager
    pub fn display_name(&self) -> &'static str {
        match self {
            PackageManager::Npm => "npm",
            PackageManager::Bun => "bun",
        }
    }
}

impl fmt::Display for PackageManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

// =============================================================================
// Data-driven Registry
// =============================================================================

/// A registered agent entry in the data-driven registry.
///
/// Built-in agents have `kind` set to `Some(AgentKind)` for first-class metadata.
/// Custom agents (from config) have `kind` set to `None`.
#[derive(Debug, Clone)]
pub struct RegisteredAgent {
    /// Display name shown in the agent picker (e.g. "Claude Code")
    pub name: String,
    /// Machine identifier / slug (e.g. "claude-code")
    pub slug: String,
    /// First-class agent kind, if this is a built-in agent
    pub kind: Option<AgentKind>,
    /// How this agent is invoked (None for built-in agents that use auto-detection)
    pub distribution: Option<ResolvedDistribution>,
    /// Context window size override (in tokens)
    pub context_window_size: Option<i64>,
    /// Auth hint displayed on auth failures
    pub auth_hint: Option<String>,
    /// Transcript base directory (relative to home)
    pub transcript_base_dir: Option<String>,
    /// How to force a model on this agent at spawn time (custom agents only;
    /// built-in agents derive this from their `AgentKind`).
    pub model_injection: ModelInjection,
    /// The registry metadata this agent launches from (catalog agents only).
    pub catalog: Option<Arc<CatalogAgent>>,
}

/// Global agent registry. Protected by RwLock so tests can reset it.
static AGENT_REGISTRY: RwLock<Option<Vec<RegisteredAgent>>> = RwLock::new(None);

/// Build the default (built-in) agents.
pub fn build_default_agents() -> Vec<RegisteredAgent> {
    AgentKind::all()
        .iter()
        .map(|kind| RegisteredAgent {
            name: kind.display_name().to_string(),
            slug: kind.slug().to_string(),
            kind: Some(*kind),
            distribution: None, // built-ins use auto-detection
            context_window_size: kind.context_window_size(),
            auth_hint: Some(kind.auth_hint().to_string()),
            transcript_base_dir: kind.transcript_base_dir().map(str::to_owned),
            model_injection: kind.model_injection(),
            catalog: None,
        })
        .collect()
}

/// Build the full registry from built-in defaults + custom agent configs.
///
/// Custom agents with a slug matching a built-in override the built-in entry.
/// Duplicate slugs among custom agents are rejected.
pub fn build_registry(custom_agents: Vec<AgentConfigToml>) -> Result<Vec<RegisteredAgent>> {
    let mut agents = build_default_agents();

    // Check for duplicate slugs among custom agents
    let mut seen_custom_slugs = HashSet::new();
    for custom in &custom_agents {
        if !seen_custom_slugs.insert(custom.slug.clone()) {
            anyhow::bail!(
                "Duplicate custom agent slug: '{}'. Each agent must have a unique slug.",
                custom.slug
            );
        }
    }

    for custom in custom_agents {
        let resolved = custom.distribution.resolve().map_err(|e| {
            anyhow::anyhow!("Invalid distribution for agent '{}': {e}", custom.slug)
        })?;

        let registered = RegisteredAgent {
            name: custom.name,
            slug: custom.slug.clone(),
            kind: None,
            distribution: Some(resolved),
            context_window_size: custom.context_window_size,
            auth_hint: custom.auth_hint,
            transcript_base_dir: custom.transcript_base_dir,
            model_injection: custom
                .model_override
                .as_ref()
                .map(ModelInjection::from_override)
                .unwrap_or(ModelInjection::None),
            catalog: None,
        };

        // Override built-in if slug matches, otherwise append
        if let Some(existing) = agents.iter_mut().find(|a| a.slug == registered.slug) {
            *existing = registered;
        } else {
            agents.push(registered);
        }
    }

    Ok(agents)
}

/// Initialize the global agent registry with custom agents from config.
///
/// This should be called once at startup after loading config.
/// If called multiple times, later calls replace the registry.
pub fn initialize_registry(custom_agents: Vec<AgentConfigToml>) -> Result<()> {
    let agents = build_registry(custom_agents)?;
    let mut registry = AGENT_REGISTRY
        .write()
        .map_err(|e| anyhow::anyhow!("agent registry lock poisoned: {e}"))?;
    *registry = Some(agents);
    Ok(())
}

/// Get the current registry, falling back to defaults if not initialized.
/// Built-in agents come first, then catalog agents, then custom agents. A
/// built-in or custom agent keeps its ID when a catalog agent has the same one.
pub(crate) fn get_registry() -> Vec<RegisteredAgent> {
    let mut agents = match AGENT_REGISTRY.read() {
        Ok(guard) => match &*guard {
            Some(agents) => agents.clone(),
            None => build_default_agents(),
        },
        Err(_) => build_default_agents(),
    };
    let catalog: Vec<RegisteredAgent> = crate::catalog::agents()
        .into_iter()
        .filter(|entry| agents.iter().all(|agent| agent.slug != entry.id))
        .map(crate::catalog::registered)
        .collect();
    let built_in = AgentKind::all().len().min(agents.len());
    agents.splice(built_in..built_in, catalog);
    agents
}

// =============================================================================
// Agent Info (for UI)
// =============================================================================

/// Information about an available ACP agent for display in the picker
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpAgentInfo {
    /// Agent identifier
    pub agent: AgentKind,
    /// Agent name used to select this agent (e.g., "claude-code", "gemini")
    pub agent_name: String,
    /// Display name shown in the picker
    pub display_name: String,
    /// Description of the agent
    pub description: String,
    /// Provider slug for this agent
    pub provider_slug: String,
    /// Whether the agent is currently installed
    pub is_installed: bool,
    /// Package manager used to manage this agent (if installed)
    pub managed_by: Option<PackageManager>,
    /// Whether agent pickers list the agent. Every other agent of the official
    /// registry can still be started by its ID.
    pub in_picker: bool,
}

impl AcpAgentInfo {
    /// Create agent info from an AgentKind enum
    pub fn from_agent(agent: AgentKind) -> Self {
        let (is_installed, managed_by) = detect_agent_installation(agent);

        Self {
            agent,
            agent_name: agent.slug().to_string(),
            display_name: agent.display_name().to_string(),
            description: agent.provider().display_name().to_string(),
            provider_slug: agent.slug().to_string(),
            is_installed,
            managed_by,
            in_picker: true,
        }
    }
}

// =============================================================================
// Installation Detection
// =============================================================================

// Prefer Cursor’s unambiguous executable if another program also installs `agent`.
fn cursor_command() -> &'static str {
    if which::which("cursor-agent").is_ok() {
        "cursor-agent"
    } else {
        "agent"
    }
}

fn detect_agent_installation(agent: AgentKind) -> (bool, Option<PackageManager>) {
    let binary = match agent {
        AgentKind::ClaudeCode => "claude-agent-acp",
        AgentKind::Codex => "codex-acp",
        AgentKind::Gemini => "agy",
        AgentKind::GrokBuild => "grok",
        AgentKind::OpenCode => "opencode",
        AgentKind::Cursor => cursor_command(),
        AgentKind::Hermes => "hermes",
        AgentKind::Pi => "openma-pi-acp",
    };
    (which::which(binary).is_ok(), None)
}

/// Detect the preferred package manager for launching ACP agents.
///
/// Priority:
/// 1. NORI_MANAGED_BY_BUN env var → use bunx
/// 2. NORI_MANAGED_BY_NPM env var → use npx
/// 3. bunx in PATH → use bunx
/// 4. Default to npx
pub fn detect_preferred_package_manager() -> PackageManager {
    // Check explicit env var overrides first
    if std::env::var("NORI_MANAGED_BY_BUN").is_ok() {
        return PackageManager::Bun;
    }
    if std::env::var("NORI_MANAGED_BY_NPM").is_ok() {
        return PackageManager::Npm;
    }

    if which::which("bunx").is_ok() {
        return PackageManager::Bun;
    }

    // Default to npm
    PackageManager::Npm
}

// =============================================================================
// Agent Config (for spawning)
// =============================================================================

/// Provider information embedded in ACP agent config.
/// This mirrors relevant fields from `ModelProviderInfo` to avoid circular dependencies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpProviderInfo {
    /// Friendly display name (e.g., "Gemini ACP", "Mock ACP")
    pub name: String,
    /// Maximum number of request retries
    pub request_max_retries: u64,
    /// Maximum number of stream reconnection attempts
    pub stream_max_retries: u64,
    /// Idle timeout for streaming responses
    pub stream_idle_timeout: Duration,
}

impl Default for AcpProviderInfo {
    fn default() -> Self {
        Self {
            name: "ACP".to_string(),
            request_max_retries: 1,
            stream_max_retries: 1,
            stream_idle_timeout: DEFAULT_STREAM_IDLE_TIMEOUT,
        }
    }
}

/// Configuration for an ACP agent subprocess
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpAgentConfig {
    /// Retains generated launch inputs across cloned configs and their children.
    pub owned_runtime: Option<std::sync::Arc<crate::launch::OwnedRuntime>>,
    /// Child process options for a locally registered server.
    pub launch: nori_config::LocalLaunchOptions,
    /// Explicit API route containing only a credential reference.
    pub token_provider: Option<crate::token_provider::BoundConnection>,
    /// Agent identifier (placeholder for custom agents)
    pub agent: AgentKind,
    /// Built-in provider using its default launch configuration. Custom commands have no built-in identity.
    pub builtin_kind: Option<AgentKind>,
    /// Provider identifier (e.g., "claude-code", "gemini")
    /// Used to determine when subprocess can be reused vs needs replacement
    pub provider_slug: String,
    /// Command to execute (binary path or command name)
    pub command: String,
    /// Arguments to pass to the command
    pub args: Vec<String>,
    /// Environment variables to set for the subprocess
    pub env: HashMap<String, String>,
    /// Provider information for this ACP agent
    pub provider_info: AcpProviderInfo,
    /// Authentication hint for this agent (displayed on auth failures)
    pub auth_hint: String,
    /// Display name for this agent (avoids going through AgentKind for custom agents)
    pub display_name: String,
    /// Install command hint for error messages (e.g. "npm install -g @pkg" or "ensure /usr/bin/x is in PATH")
    pub install_hint: String,
    /// How to force a model on this agent at spawn time.
    pub model_injection: ModelInjection,
    /// Status line announcing that the launcher is about to download the
    /// adapter package (npx/bunx cache miss). `None` when nothing is fetched.
    pub download_notice: Option<String>,
    /// What a catalog agent still has to download before `command` runs.
    pub(crate) install: Option<crate::catalog::Install>,
}

impl AcpAgentConfig {
    /// Whether this machine can start the agent, counting an agent that Nori
    /// downloads on its first start.
    pub fn can_start(&self) -> bool {
        self.install.is_some() || which::which(&self.command).is_ok()
    }

    /// Download what the agent needs before it starts, telling `notify` first.
    /// Do this before any start timeout: a first download can take minutes.
    pub async fn make_ready(&mut self, notify: &(dyn Fn(String) + Send + Sync)) -> Result<()> {
        let Some(install) = self.install.take() else {
            return Ok(());
        };
        if let Some(stand_in) = crate::catalog::run_install(&install, notify).await? {
            stand_in.apply(&mut self.command, &mut self.args, &mut self.auth_hint);
        }
        self.download_notice = None;
        Ok(())
    }

    /// Force `model` into this agent's spawn configuration via its out-of-band
    /// channel (env var, CLI flag, or `CODEX_CONFIG` merge). A no-op for agents
    /// with no known channel, so callers may apply it unconditionally.
    pub fn inject_model(&mut self, model: &str) -> Result<()> {
        match &self.model_injection {
            ModelInjection::Env { var } => {
                self.env.insert(var.clone(), model.to_string());
            }
            ModelInjection::Arg { flag } => {
                if !self.args.iter().any(|arg| arg == flag) {
                    self.args.push(flag.clone());
                    self.args.push(model.to_string());
                }
            }
            ModelInjection::CodexConfig => {
                let current = self.env.get("CODEX_CONFIG").cloned();
                let merged = codex_config_with_model(current.as_deref(), model)?;
                self.env.insert("CODEX_CONFIG".to_string(), merged);
            }
            ModelInjection::None => {}
        }
        Ok(())
    }

    /// Whether this agent has a spawn-time channel to force a model.
    pub fn supports_model_injection(&self) -> bool {
        !matches!(self.model_injection, ModelInjection::None)
    }

    /// Context window size for this agent, if known.
    pub fn context_window_size(&self) -> Option<i64> {
        // Check registry first (may have custom override)
        let registry = get_registry();
        registry
            .iter()
            .find(|a| a.slug == self.provider_slug)
            .and_then(|a| a.context_window_size)
    }

    /// Transcript base directory for this agent, if known.
    pub fn transcript_base_dir(&self) -> Option<String> {
        let registry = get_registry();
        registry
            .iter()
            .find(|a| a.slug == self.provider_slug)
            .and_then(|a| a.transcript_base_dir.clone())
    }
}

/// The agents an agent picker lists: the ones shown there, and `current`.
pub fn list_picker_agents(current: &str) -> Vec<AcpAgentInfo> {
    let current = resolve_agent_slug(current);
    list_available_agents()
        .into_iter()
        .filter(|agent| agent.in_picker || agent.agent_name == current)
        .collect()
}

/// Every ACP agent this Nori can start, whether or not pickers list it.
pub fn list_available_agents() -> Vec<AcpAgentInfo> {
    let mut agents = Vec::new();

    // Mock agents are only available in debug builds (for testing)
    #[cfg(debug_assertions)]
    {
        agents.push(AcpAgentInfo {
            agent: AgentKind::ClaudeCode, // Dummy, not really used
            agent_name: "mock-model".to_string(),
            display_name: "Mock ACP".to_string(),
            description: "Mock agent for testing".to_string(),
            provider_slug: "mock-acp".to_string(),
            is_installed: true,
            managed_by: None,
            in_picker: true,
        });
        agents.push(AcpAgentInfo {
            agent: AgentKind::ClaudeCode, // Dummy, not really used
            agent_name: "mock-model-alt".to_string(),
            display_name: "Mock ACP Alt".to_string(),
            description: "Alternate mock agent for testing".to_string(),
            provider_slug: "mock-acp-alt".to_string(),
            is_installed: true,
            managed_by: None,
            in_picker: true,
        });
    }

    // Include all agents from the registry (built-in + custom)
    let registry = get_registry();
    let selection = crate::agent_picker::selection(|name| registered_slug(name, &registry));
    for registered in registry {
        if let Some(kind) = registered.kind {
            // Built-in agent: use existing detection logic
            agents.push(AcpAgentInfo {
                in_picker: selection.shows(kind.slug(), true),
                ..AcpAgentInfo::from_agent(kind)
            });
        } else {
            // Custom agent: always shown, installation detection not applicable
            agents.push(AcpAgentInfo {
                agent: AgentKind::ClaudeCode, // Placeholder for custom agents
                agent_name: registered.slug.clone(),
                display_name: registered.name.clone(),
                in_picker: selection.shows(
                    &registered.slug,
                    crate::agent_picker::is_shown_by_default(&registered),
                ),
                description: registered
                    .catalog
                    .and_then(|entry| entry.authors.first().cloned())
                    .unwrap_or_else(|| registered.slug.clone()),
                provider_slug: registered.slug,
                is_installed: true,
                managed_by: None,
            });
        }
    }

    agents
}

/// Resolve aliases after checking configured slugs, which may deliberately shadow an alias.
pub fn resolve_agent_slug(name: &str) -> String {
    registered_slug(name, &get_registry())
}

fn registered_slug(name: &str, registry: &[RegisteredAgent]) -> String {
    let normalized = name.to_lowercase();
    if registry.iter().any(|entry| entry.slug == normalized) {
        return normalized;
    }
    AgentKind::from_slug(&normalized)
        .map(|kind| kind.slug().to_owned())
        .or_else(|| crate::catalog::id_of_alias(&normalized).map(str::to_owned))
        .unwrap_or(normalized)
}

/// Resolve the launch identity and its saved model with the same registry.
pub fn resolve_agent_selection(
    requested: &str,
    defaults: &HashMap<String, String>,
) -> (String, Option<String>) {
    let registry = get_registry();
    let agent = registered_slug(requested, &registry);
    let model = defaults
        .get(&agent)
        .or_else(|| {
            // Older clients wrote the spelling used to launch the agent. When several
            // old spellings disagree, choose consistently, regardless of the current spelling.
            defaults
                .iter()
                .filter(|(key, _)| registered_slug(key, &registry) == agent)
                .min_by_key(|(key, _)| *key)
                .map(|(_, model)| model)
        })
        .cloned();
    (agent, model)
}

/// Get ACP agent configuration for a given agent name
///
/// # Arguments
/// * `agent_name` - The agent identifier (e.g., "claude-code", "gemini")
///   Names are normalized to lowercase for case-insensitive matching.
///
/// # Returns
/// Configuration with provider_slug, command and args to spawn the agent subprocess
///
/// # Errors
/// Returns error if agent_name is not recognized
pub fn get_agent_config(agent_name: &str) -> Result<AcpAgentConfig> {
    get_agent_launch_config(agent_name, None)
}

/// Whether an agent with the ID `slug` can be started. Reads the agent registry
/// again before saying no, because it may list agents this machine has not heard
/// of.
pub async fn knows_agent(slug: &str) -> bool {
    let is_known = || {
        list_available_agents()
            .iter()
            .any(|known| known.agent_name == slug)
    };
    if !is_known() {
        crate::catalog::refresh_before_launch(None).await;
    }
    is_known()
}

/// Get `agent` ready to start: look for its latest version, then download what
/// this machine lacks, telling `notify` first. Do this before any start
/// timeout. An agent that stays unknown is left for the launch to report.
pub async fn make_agent_ready(agent: &str, notify: &(dyn Fn(String) + Send + Sync)) -> Result<()> {
    let slug = resolve_agent_slug(agent);
    let is_overridden = crate::adapter_launch::command_override(&slug)?.is_some()
        || crate::adapter_launch::version_pin(&slug).is_some();
    let entry = get_registry()
        .into_iter()
        .find(|registered| registered.slug == slug)
        .and_then(|registered| registered.catalog);
    match entry {
        Some(entry) if !is_overridden => {
            crate::catalog::refresh_before_launch(Some(&entry)).await;
        }
        Some(_) => {}
        None => {
            knows_agent(&slug).await;
        }
    }
    match get_agent_config(&slug) {
        Ok(mut config) => config.make_ready(notify).await,
        Err(_) => Ok(()),
    }
}

/// Resolve the command and an optional named API connection together.
pub fn get_agent_launch_config(
    agent_name: &str,
    binding: Option<&nori_config::token_providers::TokenProvider>,
) -> Result<AcpAgentConfig> {
    let mut config = agent_command(agent_name, binding.is_none())?;
    let Some(binding) = binding else {
        return Ok(config);
    };
    use nori_config::token_providers::Protocol;
    binding.validate()?;
    let mut binding = binding.clone();
    binding.protocol = binding.protocol_for(&config.provider_slug)?;
    let child_key = match config.builtin_kind {
        Some(AgentKind::Codex) => {
            anyhow::ensure!(
                binding.protocol == Protocol::OpenaiResponses,
                "Codex requires openai-responses"
            );
            crate::token_launch::configure_codex(&mut config, &binding);
            crate::token_launch::CHILD_KEY.to_owned()
        }
        Some(AgentKind::Pi) => binding.env_key.clone(),
        _ => anyhow::bail!("this agent has no named token provider launch adapter"),
    };
    Ok(AcpAgentConfig {
        auth_hint: format!("Check the credential referenced by {}.", binding.env_key),
        token_provider: Some(crate::token_provider::BoundConnection {
            connection: binding,
            child_key,
        }),
        ..config
    })
}

/// Resolve the launch command, then apply `NORI_ACP_COMMAND_<SLUG>` /
/// `[acp_adapters]` overrides (see `crate::adapter_launch`).
fn agent_command(agent_name: &str, use_native_config: bool) -> Result<AcpAgentConfig> {
    let slug = resolve_agent_slug(agent_name);
    let command_override = crate::adapter_launch::command_override(&slug)?;
    let pin = if command_override.is_some() {
        None
    } else {
        crate::adapter_launch::version_pin(&slug)
    };
    let mut config = default_agent_command(
        &slug,
        use_native_config,
        pin.as_deref(),
        command_override.is_some(),
    )?;
    if let Some((command, args)) = command_override {
        config.install_hint = format!("ensure '{command}' is in your PATH");
        config.command = command;
        config.args = args;
        config.download_notice = None;
        config.install = None;
    }
    Ok(config)
}

fn default_agent_command(
    normalized: &str,
    use_native_config: bool,
    pin: Option<&str>,
    has_command_override: bool,
) -> Result<AcpAgentConfig> {
    let pin_error = |display: &str| {
        anyhow::anyhow!(
            "acp_adapters.{normalized}.version is set, but {display} is not launched from an npm package Nori resolves; remove the version or set acp_adapters.{normalized}.command"
        )
    };

    // Try mock agents first (only available in debug builds)
    #[cfg(debug_assertions)]
    if let Some(config) = get_mock_agent_config(normalized) {
        return Ok(config);
    }

    // Check the data-driven registry first for custom/overridden agents
    let registry = get_registry();
    if let Some(entry) = registry
        .iter()
        .find(|a| a.slug == normalized)
        .and_then(|registered| registered.catalog.as_deref())
    {
        return crate::catalog::agent_config(entry, pin, has_command_override);
    }
    if let Some(registered) = registry.iter().find(|a| a.slug == normalized)
        && let Some(ref dist) = registered.distribution
    {
        if pin.is_some() {
            return Err(pin_error(&registered.name));
        }
        // Custom distribution: use the resolved distribution directly
        let (command, args, env, launch) = match dist {
            ResolvedDistribution::Local {
                command,
                args,
                env,
                launch,
            } => (command.clone(), args.clone(), env.clone(), launch.clone()),
            ResolvedDistribution::Npx { package, args } => {
                let mut full_args = vec![package.clone()];
                full_args.extend(args.iter().cloned());
                (
                    "npx".to_string(),
                    full_args,
                    HashMap::new(),
                    Default::default(),
                )
            }
            ResolvedDistribution::Bunx { package, args } => {
                let mut full_args = vec![package.clone()];
                full_args.extend(args.iter().cloned());
                (
                    "bunx".to_string(),
                    full_args,
                    HashMap::new(),
                    Default::default(),
                )
            }
            ResolvedDistribution::Pipx { package, args } => {
                let mut full_args = vec!["run".to_string(), package.clone()];
                full_args.extend(args.iter().cloned());
                (
                    "pipx".to_string(),
                    full_args,
                    HashMap::new(),
                    Default::default(),
                )
            }
            ResolvedDistribution::Uvx { package, args } => {
                let mut full_args = vec![package.clone()];
                full_args.extend(args.iter().cloned());
                (
                    "uvx".to_string(),
                    full_args,
                    HashMap::new(),
                    Default::default(),
                )
            }
        };

        let install_hint = match dist {
            ResolvedDistribution::Local { command, .. } => {
                format!("ensure '{command}' is in your PATH")
            }
            ResolvedDistribution::Npx { package, .. } => {
                format!("npm install -g {package}")
            }
            ResolvedDistribution::Bunx { package, .. } => {
                format!("bun add -g {package}")
            }
            ResolvedDistribution::Pipx { package, .. } => {
                format!("pipx install {package}")
            }
            ResolvedDistribution::Uvx { package, .. } => {
                format!("uv tool install {package}")
            }
        };

        return Ok(AcpAgentConfig {
            owned_runtime: None,
            launch,
            token_provider: None,
            agent: registered.kind.unwrap_or(AgentKind::ClaudeCode),
            builtin_kind: None,
            provider_slug: registered.slug.clone(),
            command,
            args,
            env,
            provider_info: AcpProviderInfo {
                name: format!("{} ACP", registered.name),
                ..Default::default()
            },
            auth_hint: registered.auth_hint.clone().unwrap_or_default(),
            display_name: registered.name.clone(),
            install_hint,
            model_injection: registered.model_injection.clone(),
            download_notice: None,
            install: None,
        });
    }

    // Try to parse as a built-in AgentKind (auto-detection path)
    if let Some(agent) = AgentKind::from_slug(normalized) {
        let package = match agent {
            AgentKind::ClaudeCode => Some("@agentclientprotocol/claude-agent-acp"),
            AgentKind::Codex => Some("@agentclientprotocol/codex-acp"),
            AgentKind::GrokBuild => Some("@xai-official/grok"),
            AgentKind::Pi => Some("@openma/pi-acp"),
            AgentKind::Gemini | AgentKind::OpenCode | AgentKind::Cursor | AgentKind::Hermes => None,
        };
        if package.is_none() && pin.is_some() {
            return Err(pin_error(agent.display_name()));
        }
        let mut download_notice = None;
        let (command, args, install_hint) = if agent == AgentKind::GrokBuild
            && pin.is_none()
            && which::which("grok").is_ok()
        {
            (
                "grok",
                vec!["agent".to_owned(), "stdio".to_owned()],
                "install Grok Build (`npm install -g @xai-official/grok`) and add `grok` to PATH"
                    .to_owned(),
            )
        } else if agent == AgentKind::Pi
            && pin.is_none()
            && which::which("openma-pi-acp").is_ok()
            && let Some(local_args) =
                if std::env::var_os("PI_ACP_PI_PACKAGE_DIR").is_some_and(|v| !v.is_empty()) {
                    Some(Vec::new())
                } else {
                    which::which("pi").ok().map(|pi| {
                        vec![
                            "--pi-package-dir".to_owned(),
                            pi.to_string_lossy().into_owned(),
                        ]
                    })
                }
        {
            (
                "openma-pi-acp",
                local_args,
                "install @openma/pi-acp and make `openma-pi-acp` available on PATH".to_owned(),
            )
        } else if let Some(package) = package {
            // Grok relies on npm's native-binary postinstall. OpenMA needs a matching Pi SDK.
            let manager = if matches!(agent, AgentKind::GrokBuild | AgentKind::Pi) {
                PackageManager::Npm
            } else {
                detect_preferred_package_manager()
            };
            let pin = pin.or_else(|| (agent == AgentKind::Pi).then_some("0.1.9"));
            let package = format!("{package}@{}", pin.unwrap_or("latest"));
            let mut args = Vec::new();
            if manager == PackageManager::Npm {
                args.push("--yes".to_owned());
                if pin.is_some() {
                    args.push("--prefer-offline".to_owned());
                }
            }
            if agent == AgentKind::Pi {
                let specs = [package, "@earendil-works/pi-coding-agent@1.11.0".to_owned()];
                download_notice = crate::adapter_launch::download_notice(manager, &specs);
                args.extend(specs.map(|spec| format!("--package={spec}")));
                args.extend([
                    "node".to_owned(),
                    "-e".to_owned(),
                    include_str!("launch/openma.cjs").to_owned(),
                ]);
            } else {
                download_notice =
                    crate::adapter_launch::download_notice(manager, std::slice::from_ref(&package));
                args.push(package);
                if agent == AgentKind::GrokBuild {
                    args.extend(["agent".to_owned(), "stdio".to_owned()]);
                }
            }
            let hint = format!(
                "install {} and make `{}` available on PATH",
                manager.display_name(),
                manager.command()
            );
            (manager.command(), args, hint)
        } else if agent == AgentKind::OpenCode {
            (
                "opencode",
                vec!["acp".to_string()],
                "install OpenCode and add `opencode` to PATH".to_string(),
            )
        } else if agent == AgentKind::Cursor {
            (
                cursor_command(),
                vec!["acp".to_string()],
                "install the Cursor CLI from https://cursor.com/docs/cli/installation and add `agent` or `cursor-agent` to PATH".to_string(),
            )
        } else if agent == AgentKind::Hermes {
            (
                "hermes",
                vec!["acp".to_string()],
                "install Hermes Agent with its ACP extra on PATH and run `hermes acp --check`: https://hermes-agent.nousresearch.com/docs/user-guide/features/acp".to_string(),
            )
        } else {
            (
                "agy",
                vec!["acp".to_string(), "--disable-telemetry".to_string()],
                "install Antigravity from https://antigravity.google/cli and add `agy` to PATH"
                    .to_string(),
            )
        };
        let mut env = HashMap::new();
        if use_native_config && agent == AgentKind::Codex {
            let ambient_config = std::env::var("CODEX_CONFIG").ok();
            env.insert(
                "CODEX_CONFIG".to_string(),
                codex_config_with_native_goals_disabled(ambient_config.as_deref())?,
            );
        }
        if agent == AgentKind::Pi {
            for key in ["PI_ACP_QUIET_STARTUP", "PI_SKIP_VERSION_CHECK"] {
                if std::env::var_os(key).is_none() {
                    env.insert(key.to_string(), "1".to_string());
                }
            }
        }

        return Ok(AcpAgentConfig {
            owned_runtime: None,
            launch: Default::default(),
            token_provider: None,
            agent,
            builtin_kind: Some(agent),
            provider_slug: agent.slug().to_string(),
            command: command.to_string(),
            args,
            env,
            provider_info: AcpProviderInfo {
                name: format!("{} ACP", agent.display_name()),
                ..Default::default()
            },
            auth_hint: agent.auth_hint().to_string(),
            display_name: agent.display_name().to_string(),
            install_hint,
            model_injection: agent.model_injection(),
            download_notice,
            install: None,
        });
    }

    anyhow::bail!("Unknown ACP agent: {normalized}")
}

/// Get the display name for an agent by agent name.
///
/// Returns the human-readable display name if the agent is registered.
/// Falls back to the agent_name itself if not recognized.
pub fn get_agent_display_name(agent_name: &str) -> String {
    let normalized = resolve_agent_slug(agent_name);

    // Mock agents (debug builds only)
    #[cfg(debug_assertions)]
    {
        if normalized == "mock-model" {
            return "Mock ACP".to_string();
        }
        if normalized == "mock-model-alt" {
            return "Mock ACP Alt".to_string();
        }
    }

    // Check the data-driven registry (includes both built-in and custom)
    let registry = get_registry();
    if let Some(registered) = registry.iter().find(|a| a.slug == normalized) {
        return registered.name.clone();
    }

    // Fallback: try AgentKind parsing for legacy aliases
    if let Some(agent) = AgentKind::from_slug(&normalized) {
        return agent.display_name().to_string();
    }

    // Fallback to agent name
    agent_name.to_string()
}

/// Get mock agent configuration (only available in debug builds)
#[cfg(debug_assertions)]
fn get_mock_agent_config(normalized: &str) -> Option<AcpAgentConfig> {
    match normalized {
        "mock-model" => {
            // Resolve path to mock_acp_agent binary.
            //
            // Priority:
            // 1. MOCK_ACP_AGENT_BIN environment variable (set by CI)
            // 2. Relative to current executable (for local development)
            let exe_path = if let Ok(env_path) = std::env::var("MOCK_ACP_AGENT_BIN") {
                tracing::debug!("Mock ACP agent path from MOCK_ACP_AGENT_BIN: {}", env_path);
                std::path::PathBuf::from(env_path)
            } else {
                // Fall back to resolving relative to current executable.
                // This handles both:
                // - Running as `codex` binary: target/{profile}/codex -> target/{profile}/
                // - Running as test binary: target/{profile}/deps/test -> target/{profile}/
                let mock_path = std::env::current_exe()
                    .ok()
                    .and_then(|p| {
                        p.parent().map(|parent| {
                            // Check if we're in a "deps" directory (test binary context)
                            let in_deps_dir = parent
                                .file_name()
                                .map(|name| name == "deps")
                                .unwrap_or(false);

                            if in_deps_dir {
                                parent.parent().map(|p| p.join("mock_acp_agent"))
                            } else {
                                Some(parent.join("mock_acp_agent"))
                            }
                        })
                    })
                    .flatten()
                    .unwrap_or_else(|| std::path::PathBuf::from("mock_acp_agent"));
                tracing::debug!("Mock ACP agent path resolved to: {}", mock_path.display());
                mock_path
            };

            Some(AcpAgentConfig {
                owned_runtime: None,
                launch: Default::default(),
                token_provider: None,
                agent: AgentKind::ClaudeCode, // Dummy
                builtin_kind: None,
                provider_slug: "mock-acp".to_string(),
                command: exe_path.to_string_lossy().to_string(),
                args: vec![],
                env: HashMap::from([(
                    "MOCK_AGENT_MODEL_NAME".to_string(),
                    "mock-model".to_string(),
                )]),
                provider_info: AcpProviderInfo {
                    name: "Mock ACP".to_string(),
                    ..Default::default()
                },
                auth_hint: "Mock agent - no authentication required.".to_string(),
                display_name: "Mock ACP".to_string(),
                install_hint: "Mock agent - no installation required".to_string(),
                model_injection: ModelInjection::Env {
                    var: "MOCK_AGENT_INJECTED_MODEL".to_string(),
                },
                download_notice: None,
                install: None,
            })
        }
        "mock-model-alt" => {
            // Alternate mock model for E2E testing agent switching.
            // Uses the same binary as mock-model but with a different provider_slug
            // to verify that different agent configurations spawn separate subprocesses.
            let exe_path = if let Ok(env_path) = std::env::var("MOCK_ACP_AGENT_BIN") {
                tracing::debug!("Mock ACP agent path from MOCK_ACP_AGENT_BIN: {}", env_path);
                std::path::PathBuf::from(env_path)
            } else {
                let mock_path = std::env::current_exe()
                    .ok()
                    .and_then(|p| {
                        p.parent().map(|parent| {
                            let in_deps_dir = parent
                                .file_name()
                                .map(|name| name == "deps")
                                .unwrap_or(false);

                            if in_deps_dir {
                                parent.parent().map(|p| p.join("mock_acp_agent"))
                            } else {
                                Some(parent.join("mock_acp_agent"))
                            }
                        })
                    })
                    .flatten()
                    .unwrap_or_else(|| std::path::PathBuf::from("mock_acp_agent"));
                tracing::debug!("Mock ACP agent path resolved to: {}", mock_path.display());
                mock_path
            };

            Some(AcpAgentConfig {
                owned_runtime: None,
                launch: Default::default(),
                token_provider: None,
                agent: AgentKind::ClaudeCode, // Dummy
                builtin_kind: None,
                provider_slug: "mock-acp-alt".to_string(),
                command: exe_path.to_string_lossy().to_string(),
                args: vec![],
                env: HashMap::from([(
                    "MOCK_AGENT_MODEL_NAME".to_string(),
                    "mock-model-alt".to_string(),
                )]),
                provider_info: AcpProviderInfo {
                    name: "Mock ACP Alt".to_string(),
                    ..Default::default()
                },
                auth_hint: "Mock agent - no authentication required.".to_string(),
                display_name: "Mock ACP Alt".to_string(),
                install_hint: "Mock agent - no installation required".to_string(),
                model_injection: ModelInjection::Env {
                    var: "MOCK_AGENT_INJECTED_MODEL".to_string(),
                },
                download_notice: None,
                install: None,
            })
        }
        _ => None,
    }
}

// =============================================================================
// Tests
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use serial_test::serial;

    #[test]
    #[serial]
    fn opencode_uses_its_native_acp_command_and_provider_settings() {
        reset_registry();
        let config = get_agent_config("opencode").expect("OpenCode is built in");
        assert_eq!(config.command, "opencode");
        assert_eq!(config.args, ["acp"]);
        assert!(config.env.is_empty());
        assert_eq!(config.model_injection, ModelInjection::None);
        assert_eq!(config.provider_slug, "opencode");
        assert!(
            list_available_agents().iter().any(|entry| {
                entry.agent_name == "opencode" && entry.display_name == "OpenCode"
            })
        );
    }

    #[test]
    #[serial]
    fn builtin_aliases_use_vendor_update_channels() {
        reset_registry();
        for (alias, slug, package, extra_args) in [
            (
                "claude",
                "claude-code",
                "@agentclientprotocol/claude-agent-acp@latest",
                vec![],
            ),
            (
                "codex-acp",
                "codex",
                "@agentclientprotocol/codex-acp@latest",
                vec![],
            ),
            (
                "grok",
                "grok-build",
                "@xai-official/grok@latest",
                vec!["agent", "stdio"],
            ),
        ] {
            let config = get_agent_config(alias).unwrap();
            assert_eq!(config.provider_slug, slug);
            if slug == "grok-build" && which::which("grok").is_ok() {
                assert_eq!(config.command, "grok");
                assert_eq!(config.args, extra_args);
                continue;
            }
            if slug == "grok-build" {
                assert_eq!(config.command, "npx");
            }
            let mut expected = match config.command.as_str() {
                "npx" => vec!["--yes"],
                "bunx" => vec![],
                command => panic!("expected the configured npm or Bun runner, got {command}"),
            };
            expected.push(package);
            expected.extend(extra_args);
            assert_eq!(config.args, expected);
        }
        let google = get_agent_config("antigravity").unwrap();
        assert_eq!(google.provider_slug, "gemini");
        assert_eq!(google.command, "agy");
        assert_eq!(google.args, ["acp", "--disable-telemetry"]);
        assert!(
            google
                .install_hint
                .contains("https://antigravity.google/cli")
        );
    }

    #[test]
    fn test_agent_slugs() {
        assert_eq!(AgentKind::ClaudeCode.slug(), "claude-code");
        assert_eq!(AgentKind::Codex.slug(), "codex");
        assert_eq!(AgentKind::Gemini.slug(), "gemini");
    }

    #[test]
    fn test_provider_slugs() {
        assert_eq!(Provider::Anthropic.slug(), "anthropic");
        assert_eq!(Provider::OpenAI.slug(), "openai");
        assert_eq!(Provider::Google.slug(), "google");
    }

    #[test]
    fn test_agent_from_slug() {
        // Direct slugs
        assert_eq!(
            AgentKind::from_slug("claude-code"),
            Some(AgentKind::ClaudeCode)
        );
        assert_eq!(AgentKind::from_slug("codex"), Some(AgentKind::Codex));
        assert_eq!(AgentKind::from_slug("gemini"), Some(AgentKind::Gemini));

        // Legacy aliases
        assert_eq!(
            AgentKind::from_slug("claude-acp"),
            Some(AgentKind::ClaudeCode)
        );
        assert_eq!(
            AgentKind::from_slug("claude-4.5"),
            Some(AgentKind::ClaudeCode)
        );
        assert_eq!(AgentKind::from_slug("codex-acp"), Some(AgentKind::Codex));
        assert_eq!(AgentKind::from_slug("gemini-acp"), Some(AgentKind::Gemini));
        assert_eq!(
            AgentKind::from_slug("gemini-2.5-flash"),
            Some(AgentKind::Gemini)
        );

        // Case insensitive
        assert_eq!(
            AgentKind::from_slug("Claude-Code"),
            Some(AgentKind::ClaudeCode)
        );
        assert_eq!(AgentKind::from_slug("CODEX"), Some(AgentKind::Codex));

        // Unknown
        assert_eq!(AgentKind::from_slug("unknown"), None);
    }

    #[test]
    fn test_agent_provider_relationship() {
        assert_eq!(AgentKind::ClaudeCode.provider(), Provider::Anthropic);
        assert_eq!(AgentKind::Codex.provider(), Provider::OpenAI);
        assert_eq!(AgentKind::Gemini.provider(), Provider::Google);
    }

    #[test]
    fn test_package_manager_commands() {
        assert_eq!(PackageManager::Npm.command(), "npx");
        assert_eq!(PackageManager::Bun.command(), "bunx");
    }

    #[test]
    #[cfg(debug_assertions)]
    fn test_get_mock_agent_config() {
        let config = get_agent_config("mock-model").expect("Should return config for mock-model");

        assert_eq!(config.provider_slug, "mock-acp");
        assert!(
            config.command.contains("mock_acp_agent"),
            "Command should contain 'mock_acp_agent', got: {}",
            config.command
        );
        assert_eq!(config.args, Vec::<String>::new());
        assert_eq!(config.provider_info.name, "Mock ACP");
        assert_eq!(config.provider_info.request_max_retries, 1);
        assert_eq!(config.provider_info.stream_max_retries, 1);
    }

    #[test]
    #[cfg(debug_assertions)]
    fn test_get_mock_agent_alt_config() {
        let config =
            get_agent_config("mock-model-alt").expect("Should return config for mock-model-alt");

        assert_eq!(config.provider_slug, "mock-acp-alt");
        assert!(
            config.command.contains("mock_acp_agent"),
            "Command should contain 'mock_acp_agent', got: {}",
            config.command
        );
        assert_eq!(config.args, Vec::<String>::new());
        assert_eq!(config.provider_info.name, "Mock ACP Alt");
    }

    #[test]
    fn test_get_claude_code_config() {
        let config = get_agent_config("claude-code").expect("Should return config for claude-code");

        assert_eq!(config.provider_slug, "claude-code");
        assert_eq!(config.agent, AgentKind::ClaudeCode);
        assert_eq!(config.provider_info.name, "Claude Code ACP");
    }

    #[test]
    fn test_get_codex_config() {
        let config = get_agent_config("codex").expect("Should return config for codex");

        assert_eq!(config.provider_slug, "codex");
        assert_eq!(config.agent, AgentKind::Codex);
        let codex_config = config
            .env
            .get("CODEX_CONFIG")
            .and_then(|config| serde_json::from_str::<serde_json::Value>(config).ok())
            .expect("Codex config should be valid JSON");
        assert_eq!(codex_config["features"]["goals"], false);
        assert_eq!(config.provider_info.name, "Codex ACP");
    }

    #[test]
    fn codex_config_preserves_existing_settings_while_disabling_native_goals() {
        let config = codex_config_with_native_goals_disabled(Some(
            r#"{"model":"gpt-test","features":{"goals":true,"other":true}}"#,
        ))
        .expect("valid CODEX_CONFIG should merge");

        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&config).expect("merged JSON"),
            serde_json::json!({
                "model": "gpt-test",
                "features": {
                    "goals": false,
                    "other": true
                }
            })
        );
    }

    #[test]
    fn codex_config_rejects_invalid_ambient_json() {
        let error = codex_config_with_native_goals_disabled(Some("not-json"))
            .expect_err("invalid CODEX_CONFIG should remain visible");

        assert!(
            error
                .to_string()
                .contains("CODEX_CONFIG must be valid JSON")
        );
    }

    #[test]
    fn claude_injects_model_via_anthropic_model_env() {
        let mut config = get_agent_config("claude-code").expect("claude config");

        config
            .inject_model("claude-opus-4-6")
            .expect("model injection should succeed");

        assert_eq!(
            config.env.get("ANTHROPIC_MODEL").map(String::as_str),
            Some("claude-opus-4-6"),
            "the spawned Claude subprocess must receive the model via ANTHROPIC_MODEL"
        );
    }

    #[test]
    fn native_providers_use_the_advertised_acp_model_options() {
        for name in ["gemini", "grok-build", "opencode"] {
            let config = get_agent_config(name).unwrap();
            assert!(!config.supports_model_injection());
        }
    }

    #[test]
    fn codex_injects_model_into_codex_config_preserving_goals_flag() {
        let mut config = get_agent_config("codex").expect("codex config");

        config
            .inject_model("gpt-5.1-codex")
            .expect("model injection should succeed");

        let codex_config = config
            .env
            .get("CODEX_CONFIG")
            .expect("CODEX_CONFIG should be present for codex");
        let parsed: serde_json::Value =
            serde_json::from_str(codex_config).expect("CODEX_CONFIG should be valid JSON");
        assert_eq!(
            parsed.get("model").and_then(serde_json::Value::as_str),
            Some("gpt-5.1-codex"),
            "the model must be merged into CODEX_CONFIG"
        );
        assert_eq!(
            parsed.pointer("/features/goals"),
            Some(&serde_json::Value::Bool(false)),
            "injecting a model must not clobber the goals-disabled flag"
        );
    }

    #[test]
    #[serial]
    fn custom_agent_env_override_injects_model() {
        reset_registry();
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::LocalDistribution;
        use nori_config::ModelOverrideToml;
        let custom = AgentConfigToml {
            name: "Custom Env".to_string(),
            slug: "custom-env".to_string(),
            distribution: AgentDistributionToml {
                local: Some(LocalDistribution {
                    launch: Default::default(),
                    command: "/usr/bin/agent".to_string(),
                    args: vec!["acp".to_string()],
                    env: std::collections::HashMap::new(),
                }),
                ..Default::default()
            },
            context_window_size: None,
            auth_hint: None,
            transcript_base_dir: None,
            loading_message: None,
            model_override: Some(ModelOverrideToml {
                env: Some("MY_MODEL".to_string()),
                arg: None,
            }),
        };
        initialize_registry(vec![custom]).unwrap();

        let mut config = get_agent_config("custom-env").expect("custom-env config");
        config.inject_model("some-model").expect("inject");

        assert_eq!(
            config.env.get("MY_MODEL").map(String::as_str),
            Some("some-model"),
            "a BYO agent declaring an env override must receive the model there"
        );
        reset_registry();
    }

    #[test]
    #[serial]
    fn custom_agent_arg_override_appends_model_flag() {
        reset_registry();
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::LocalDistribution;
        use nori_config::ModelOverrideToml;
        let custom = AgentConfigToml {
            name: "Custom Arg".to_string(),
            slug: "custom-arg".to_string(),
            distribution: AgentDistributionToml {
                local: Some(LocalDistribution {
                    launch: Default::default(),
                    command: "/usr/bin/agent".to_string(),
                    args: vec!["acp".to_string()],
                    env: std::collections::HashMap::new(),
                }),
                ..Default::default()
            },
            context_window_size: None,
            auth_hint: None,
            transcript_base_dir: None,
            loading_message: None,
            model_override: Some(ModelOverrideToml {
                env: None,
                arg: Some("--model".to_string()),
            }),
        };
        initialize_registry(vec![custom]).unwrap();

        let mut config = get_agent_config("custom-arg").expect("custom-arg config");
        config.inject_model("some-model").expect("inject");

        assert_eq!(
            config.args,
            vec!["acp", "--model", "some-model"],
            "a BYO agent declaring an arg override must receive the model as a CLI flag"
        );
        reset_registry();
    }

    #[test]
    #[serial]
    fn custom_agent_without_override_leaves_spawn_config_unchanged() {
        reset_registry();
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::LocalDistribution;
        let custom = AgentConfigToml {
            name: "Custom None".to_string(),
            slug: "custom-none".to_string(),
            distribution: AgentDistributionToml {
                local: Some(LocalDistribution {
                    launch: Default::default(),
                    command: "/usr/bin/agent".to_string(),
                    args: vec!["acp".to_string()],
                    env: std::collections::HashMap::from([("K".to_string(), "v".to_string())]),
                }),
                ..Default::default()
            },
            context_window_size: None,
            auth_hint: None,
            transcript_base_dir: None,
            loading_message: None,
            model_override: None,
        };
        initialize_registry(vec![custom]).unwrap();

        let mut config = get_agent_config("custom-none").expect("custom-none config");
        let env_before = config.env.clone();
        let args_before = config.args.clone();
        config
            .inject_model("some-model")
            .expect("inject should be a no-op");

        assert_eq!(
            config.env, env_before,
            "an agent with no model channel must not have its env mutated"
        );
        assert_eq!(
            config.args, args_before,
            "an agent with no model channel must not have its args mutated"
        );
        reset_registry();
    }

    #[test]
    fn test_get_gemini_config() {
        let config = get_agent_config("gemini").expect("Should return config for gemini");

        assert_eq!(config.provider_slug, "gemini");
        assert_eq!(config.agent, AgentKind::Gemini);
        assert_eq!(config.provider_info.name, "Antigravity ACP");
    }

    #[test]
    fn test_legacy_model_names() {
        // Claude legacy names
        assert!(get_agent_config("claude-acp").is_ok());
        assert!(get_agent_config("claude-4.5").is_ok());

        // Codex legacy names
        assert!(get_agent_config("codex-acp").is_ok());

        // Gemini legacy names
        assert!(get_agent_config("gemini-acp").is_ok());
        assert!(get_agent_config("gemini-2.5-flash").is_ok());
    }

    #[test]
    fn test_get_unknown_model_returns_error() {
        let result = get_agent_config("unknown-model-xyz");

        assert!(result.is_err());
        let err_msg = result.unwrap_err().to_string();
        assert!(err_msg.contains("unknown-model-xyz"));
    }

    #[test]
    fn test_get_agent_config_normalizes_model_names() {
        // Should work with lowercase model names
        assert!(
            get_agent_config("claude-code").is_ok(),
            "Lowercase 'claude-code' should work"
        );

        // Should work with mixed case (normalized to lowercase)
        let claude_result = get_agent_config("Claude-Code");
        assert!(
            claude_result.is_ok(),
            "Mixed case 'Claude-Code' should work"
        );
        assert_eq!(
            claude_result.unwrap().provider_slug,
            "claude-code",
            "Should resolve to claude-code provider"
        );

        // Should still reject unknown models
        let unknown_result = get_agent_config("unknown-model-xyz");
        assert!(unknown_result.is_err(), "Unknown model should return error");
        let err_msg = unknown_result.unwrap_err().to_string();
        assert!(
            err_msg.contains("unknown-model-xyz"),
            "Error message should contain original input"
        );
    }

    #[test]
    #[serial]
    #[cfg(debug_assertions)]
    fn test_list_available_agents_debug_build() {
        reset_registry();
        let agents = list_available_agents();
        // A registry this machine has downloaded adds more.
        let featured = crate::catalog::featured().len();
        let listed = list_picker_agents("mock-model");
        assert_eq!(listed.len(), AgentKind::all().len() + featured + 2);
        assert!(agents.len() >= listed.len());

        let names: Vec<&str> = agents.iter().map(|a| a.display_name.as_str()).collect();
        assert!(names.contains(&"Mock ACP"), "Should have Mock ACP");
        assert!(names.contains(&"Mock ACP Alt"), "Should have Mock ACP Alt");
        assert!(names.contains(&"Claude Code"), "Should have Claude Code");
        assert!(names.contains(&"Codex"), "Should have Codex");
        assert!(names.contains(&"Antigravity"));
        assert!(names.contains(&"Grok Build"));
    }

    #[test]
    fn test_list_available_agents_contains_production_agents() {
        let agents = list_available_agents();
        let names: Vec<&str> = agents.iter().map(|a| a.display_name.as_str()).collect();

        // Production agents should always be present
        assert!(names.contains(&"Claude Code"), "Should have Claude Code");
        assert!(names.contains(&"Codex"), "Should have Codex");
        assert!(names.contains(&"Antigravity"));
        assert!(names.contains(&"Grok Build"));
    }

    #[test]
    fn test_auth_hint_returns_actionable_instructions() {
        // Claude Code should mention `/login` for instructions
        let claude_hint = AgentKind::ClaudeCode.auth_hint();
        assert!(
            claude_hint.contains("/login"),
            "Claude hint should mention '/login', got: {claude_hint}"
        );

        // Codex should mention `/login` to authenticate
        let codex_hint = AgentKind::Codex.auth_hint();
        assert!(
            codex_hint.contains("/login"),
            "Codex hint should mention '/login', got: {codex_hint}"
        );

        // Gemini should mention `/login` for instructions
        let gemini_hint = AgentKind::Gemini.auth_hint();
        assert!(
            gemini_hint.contains("/login"),
            "Gemini hint should mention '/login', got: {gemini_hint}"
        );
    }

    #[test]
    fn hermes_launches_the_native_acp_server() {
        for name in ["hermes", "hermes-agent"] {
            let config = get_agent_config(name).expect("registered Hermes agent");
            assert_eq!(config.provider_slug, "hermes");
            assert_eq!(config.display_name, "Hermes Agent");
            assert_eq!(config.command, "hermes");
            assert_eq!(config.args, ["acp"]);
            assert_eq!(config.model_injection, ModelInjection::None);
            assert!(config.env.is_empty());
        }
    }

    #[test]
    fn test_agent_transcript_base_dir() {
        // Each agent should return the correct base directory path relative to home
        assert_eq!(
            AgentKind::ClaudeCode.transcript_base_dir(),
            Some(".claude/projects")
        );
        assert_eq!(
            AgentKind::Codex.transcript_base_dir(),
            Some(".codex/sessions")
        );
        assert_eq!(AgentKind::Gemini.transcript_base_dir(), None);
    }

    // ========================================================================
    // Data-driven registry tests
    // ========================================================================

    /// Reset the global registry so tests don't interfere with each other.
    fn reset_registry() {
        let mut registry = AGENT_REGISTRY.write().unwrap();
        *registry = None;
    }

    #[test]
    fn test_build_default_agents_returns_builtins() {
        let agents = build_default_agents();
        assert_eq!(agents.len(), AgentKind::all().len());
        let slugs: Vec<&str> = agents.iter().map(|a| a.slug.as_str()).collect();
        assert!(slugs.contains(&"claude-code"));
        assert!(slugs.contains(&"codex"));
        assert!(slugs.contains(&"gemini"));
        assert!(slugs.contains(&"grok-build"));
        assert!(slugs.contains(&"opencode"));
        assert!(slugs.contains(&"cursor"));
        assert!(slugs.contains(&"hermes"));
        assert!(slugs.contains(&"pi"));
    }

    #[test]
    fn test_build_default_agents_have_correct_names() {
        let agents = build_default_agents();
        let claude = agents.iter().find(|a| a.slug == "claude-code").unwrap();
        assert_eq!(claude.name, "Claude Code");
        let codex = agents.iter().find(|a| a.slug == "codex").unwrap();
        assert_eq!(codex.name, "Codex");
        let gemini = agents.iter().find(|a| a.slug == "gemini").unwrap();
        assert_eq!(gemini.name, "Antigravity");
    }

    #[test]
    fn test_build_default_agents_have_agent_kind() {
        let agents = build_default_agents();
        for agent in &agents {
            assert!(
                agent.kind.is_some(),
                "Built-in agent {} should have AgentKind",
                agent.slug
            );
        }
    }

    #[test]
    fn test_build_registry_with_no_custom_agents() {
        let registry = build_registry(vec![]).unwrap();
        assert_eq!(registry.len(), AgentKind::all().len());
    }

    #[test]
    fn test_build_registry_appends_custom_agent() {
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::PackageDistribution;
        let custom = AgentConfigToml {
            name: "Kimi".to_string(),
            slug: "kimi".to_string(),
            distribution: AgentDistributionToml {
                uvx: Some(PackageDistribution {
                    package: "kimi-cli".to_string(),
                    args: vec!["acp".to_string()],
                }),
                ..Default::default()
            },
            context_window_size: None,
            auth_hint: None,
            transcript_base_dir: None,
            loading_message: None,
            model_override: None,
        };
        let registry = build_registry(vec![custom]).unwrap();
        assert_eq!(registry.len(), AgentKind::all().len() + 1);
        let kimi = registry.iter().find(|a| a.slug == "kimi").unwrap();
        assert_eq!(kimi.name, "Kimi");
        assert!(kimi.kind.is_none());
    }

    #[test]
    fn test_build_registry_custom_overrides_builtin() {
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::LocalDistribution;
        let custom_claude = AgentConfigToml {
            name: "My Claude".to_string(),
            slug: "claude-code".to_string(),
            distribution: AgentDistributionToml {
                local: Some(LocalDistribution {
                    launch: Default::default(),
                    command: "/my/claude".to_string(),
                    args: vec![],
                    env: std::collections::HashMap::new(),
                }),
                ..Default::default()
            },
            context_window_size: Some(300_000),
            auth_hint: Some("Use my auth".to_string()),
            transcript_base_dir: None,
            loading_message: None,
            model_override: None,
        };
        let registry = build_registry(vec![custom_claude]).unwrap();
        // An override keeps the built-in registry size.
        assert_eq!(registry.len(), AgentKind::all().len());
        let claude = registry.iter().find(|a| a.slug == "claude-code").unwrap();
        assert_eq!(claude.name, "My Claude");
        assert_eq!(claude.context_window_size, Some(300_000));
    }

    #[test]
    fn test_build_registry_rejects_duplicate_custom_slugs() {
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::PackageDistribution;
        let agents = vec![
            AgentConfigToml {
                name: "Agent A".to_string(),
                slug: "my-agent".to_string(),
                distribution: AgentDistributionToml {
                    npx: Some(PackageDistribution {
                        package: "pkg-a".to_string(),
                        args: vec![],
                    }),
                    ..Default::default()
                },
                context_window_size: None,
                auth_hint: None,
                transcript_base_dir: None,
                loading_message: None,
                model_override: None,
            },
            AgentConfigToml {
                name: "Agent B".to_string(),
                slug: "my-agent".to_string(),
                distribution: AgentDistributionToml {
                    npx: Some(PackageDistribution {
                        package: "pkg-b".to_string(),
                        args: vec![],
                    }),
                    ..Default::default()
                },
                context_window_size: None,
                auth_hint: None,
                transcript_base_dir: None,
                loading_message: None,
                model_override: None,
            },
        ];
        let result = build_registry(agents);
        assert!(result.is_err());
    }

    #[test]
    #[serial]
    fn test_get_agent_config_resolves_custom_uvx_agent() {
        reset_registry();
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::PackageDistribution;
        let custom = AgentConfigToml {
            name: "Kimi".to_string(),
            slug: "kimi".to_string(),
            distribution: AgentDistributionToml {
                uvx: Some(PackageDistribution {
                    package: "kimi-cli".to_string(),
                    args: vec!["acp".to_string()],
                }),
                ..Default::default()
            },
            context_window_size: None,
            auth_hint: None,
            transcript_base_dir: None,
            loading_message: None,
            model_override: None,
        };
        initialize_registry(vec![custom]).unwrap();
        let config = get_agent_config("kimi").expect("should find kimi");
        assert_eq!(config.command, "uvx");
        assert_eq!(config.args, vec!["kimi-cli", "acp"]);
        assert_eq!(config.provider_slug, "kimi");
        reset_registry();
    }

    #[test]
    #[serial]
    fn test_get_agent_config_resolves_custom_local_agent() {
        reset_registry();
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::LocalDistribution;
        let custom = AgentConfigToml {
            name: "Local Agent".to_string(),
            slug: "local-test".to_string(),
            distribution: AgentDistributionToml {
                local: Some(LocalDistribution {
                    launch: Default::default(),
                    command: "/usr/bin/my-agent".to_string(),
                    args: vec!["--mode".to_string(), "acp".to_string()],
                    env: std::collections::HashMap::from([("KEY".to_string(), "val".to_string())]),
                }),
                ..Default::default()
            },
            context_window_size: None,
            auth_hint: Some("Set KEY env var".to_string()),
            transcript_base_dir: None,
            loading_message: None,
            model_override: None,
        };
        initialize_registry(vec![custom]).unwrap();
        let config = get_agent_config("local-test").expect("should find local-test");
        assert_eq!(config.command, "/usr/bin/my-agent");
        assert_eq!(config.args, vec!["--mode", "acp"]);
        assert_eq!(config.env.get("KEY").unwrap(), "val");
        assert_eq!(config.auth_hint, "Set KEY env var");
        reset_registry();
    }

    #[test]
    #[serial]
    fn test_list_available_agents_includes_custom() {
        reset_registry();
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::PackageDistribution;
        let custom = AgentConfigToml {
            name: "Kimi".to_string(),
            slug: "kimi".to_string(),
            distribution: AgentDistributionToml {
                uvx: Some(PackageDistribution {
                    package: "kimi-cli".to_string(),
                    args: vec![],
                }),
                ..Default::default()
            },
            context_window_size: None,
            auth_hint: None,
            transcript_base_dir: None,
            loading_message: None,
            model_override: None,
        };
        initialize_registry(vec![custom]).unwrap();
        let agents = list_available_agents();
        assert!(
            agents.iter().any(|a| a.display_name.as_str() == "Kimi"),
            "Should contain custom agent Kimi"
        );
        reset_registry();
    }

    #[test]
    #[serial]
    fn test_get_agent_display_name_custom_agent() {
        reset_registry();
        use nori_config::AgentConfigToml;
        use nori_config::AgentDistributionToml;
        use nori_config::PackageDistribution;
        let custom = AgentConfigToml {
            name: "My Custom Agent".to_string(),
            slug: "my-custom".to_string(),
            distribution: AgentDistributionToml {
                npx: Some(PackageDistribution {
                    package: "my-custom-pkg".to_string(),
                    args: vec![],
                }),
                ..Default::default()
            },
            context_window_size: None,
            auth_hint: None,
            transcript_base_dir: None,
            loading_message: None,
            model_override: None,
        };
        initialize_registry(vec![custom]).unwrap();
        assert_eq!(get_agent_display_name("my-custom"), "My Custom Agent");
        reset_registry();
    }

    #[test]
    fn test_claude_code_context_window_is_1m() {
        assert_eq!(AgentKind::ClaudeCode.context_window_size(), Some(1_000_000));
    }

    #[test]
    fn test_agent_config_includes_auth_hint() {
        // Get config for claude-code and verify it has an auth hint with /login
        let config = get_agent_config("claude-code").expect("Should return config");
        assert!(
            !config.auth_hint.is_empty(),
            "Config should have a non-empty auth_hint"
        );
        assert!(
            config.auth_hint.contains("/login"),
            "Claude config auth_hint should mention '/login', got: {}",
            config.auth_hint
        );

        // Get config for codex and verify it has an auth hint with /login
        let config = get_agent_config("codex").expect("Should return config");
        assert!(
            !config.auth_hint.is_empty(),
            "Codex config should have a non-empty auth_hint"
        );
        assert!(
            config.auth_hint.contains("/login"),
            "Codex config auth_hint should mention '/login', got: {}",
            config.auth_hint
        );

        // Get config for gemini and verify it has an auth hint with /login
        let config = get_agent_config("gemini").expect("Should return config");
        assert!(
            !config.auth_hint.is_empty(),
            "Gemini config should have a non-empty auth_hint"
        );
        assert!(
            config.auth_hint.contains("/login"),
            "Gemini config auth_hint should mention '/login', got: {}",
            config.auth_hint
        );
    }
}
