//! Type definitions for Nori configuration

use crate::AskForApproval;
use crate::McpServerConfig;
use crate::SandboxMode;
use crate::SandboxPolicy;
use crate::ShellEnvironmentPolicy;
use crate::ShellEnvironmentPolicyToml;
use crate::TrustLevel;
use serde::Deserialize;
use serde::Serialize;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// History persistence policy
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryPersistence {
    /// Save all history entries to disk.
    #[default]
    SaveAll,
    /// Do not write history to disk.
    None,
}

/// Which Chrome profile the `/browser` command launches against.
///
/// Secure-by-default: `Throwaway` shares no cookies, logins, or settings with
/// the user's real Chrome. The other tiers are explicit power-user opt-ins that
/// trade isolation for persistence or real credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserProfileMode {
    /// Fresh throwaway profile per launch, wiped on shutdown. No shared state.
    #[default]
    Throwaway,
    /// Persistent nori-owned profile (`<nori_home>/browser-profile`) reused
    /// across launches. Logins survive, but it stays isolated from real Chrome.
    Persistent,
    /// The user's real default Chrome profile, with all their logins/cookies.
    System,
}

impl BrowserProfileMode {
    /// Human-readable name for display in the TUI picker.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Throwaway => "Throwaway",
            Self::Persistent => "Persistent nori profile",
            Self::System => "Real Chrome profile",
        }
    }

    /// One-line description shown beneath each picker row.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Throwaway => "Fresh profile, no logins or cookies (secure default)",
            Self::Persistent => {
                "Reuses a nori-owned profile; logins persist, isolated from your Chrome"
            }
            Self::System => "Your real Chrome logins & cookies — only use on trusted pages",
        }
    }

    /// TOML string representation for persistence.
    pub fn toml_value(&self) -> &'static str {
        match self {
            Self::Throwaway => "throwaway",
            Self::Persistent => "persistent",
            Self::System => "system",
        }
    }

    /// All variants in order, for building picker UIs.
    pub fn all_variants() -> &'static [BrowserProfileMode] {
        &[Self::Throwaway, Self::Persistent, Self::System]
    }
}

/// Default agent for ACP-only mode
pub const DEFAULT_AGENT: &str = "claude-code";

// ============================================================================
// Agent Configuration (TOML schema)
// ============================================================================

/// A single agent definition from `[[agents]]` in config.toml.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentConfigToml {
    /// Display name shown in the agent picker (e.g. "Claude Code")
    pub name: String,
    /// Machine identifier used as a cmdline arg or in UIs (e.g. "claude-code")
    pub slug: String,
    /// How to invoke this agent
    pub distribution: AgentDistributionToml,
    /// Optional context window size override (in tokens)
    pub context_window_size: Option<i64>,
    /// Optional auth instructions (displayed on auth failures)
    pub auth_hint: Option<String>,
    /// Optional transcript base directory (relative to home)
    pub transcript_base_dir: Option<String>,
    /// Optional declaration of how to force a specific model on this agent at
    /// spawn time. Custom ACP clients advertise only a subset of the models
    /// they can actually run; this tells nori which out-of-band channel carries
    /// the model id so a user-chosen model that the picker rejects can still be
    /// applied by restarting the session. Built-in agents (Claude, Codex,
    /// Gemini) know their own channel and ignore this field.
    #[serde(default)]
    pub model_override: Option<ModelOverrideToml>,
    /// Text shown above the prompt while this agent starts, in place of
    /// `Preparing {name}…`. Beats `[tui] loading_message`.
    #[serde(default)]
    pub loading_message: Option<String>,
}

/// Launch control for one agent's ACP adapter, from `[acp_adapters.<slug>]`.
///
/// `command` replaces the resolved launch command (shell-split). `version`
/// replaces `@latest` on the adapter package launched through npx or bunx.
/// `NORI_ACP_COMMAND_<SLUG>` in the environment wins over both.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct AcpAdapterToml {
    /// Full command line that launches the adapter, e.g. `"/opt/claude-agent-acp"`.
    pub command: Option<String>,
    /// Package version, range, or dist-tag used instead of `latest`.
    pub version: Option<String>,
}

/// Which agents the agent picker lists, from `[agent_picker]`.
///
/// These are changes to the default list, so an agent that a later Nori adds
/// to it appears without an edit here. Agents are named by ID or alias.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct AgentPickerToml {
    /// Agents listed besides the default ones.
    #[serde(default)]
    pub show: Vec<String>,
    /// Default agents left out. Wins over `show`.
    #[serde(default)]
    pub hide: Vec<String>,
}

/// How a custom agent accepts a model id at spawn time. Set exactly one of
/// `env` or `arg`; `env` wins if both are set.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ModelOverrideToml {
    /// Environment variable name to set to the model id (e.g. "ANTHROPIC_MODEL").
    pub env: Option<String>,
    /// CLI flag to append followed by the model id (e.g. "--model").
    pub arg: Option<String>,
}

/// Distribution configuration for an agent.
///
/// Exactly one variant must be set. The field names correspond to the
/// package manager or distribution method.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentDistributionToml {
    /// Local binary execution
    pub local: Option<LocalDistribution>,
    /// Node.js: `npx <package> [args...]`
    pub npx: Option<PackageDistribution>,
    /// Bun: `bunx <package> [args...]`
    pub bunx: Option<PackageDistribution>,
    /// Python: `pipx run <package> [args...]`
    pub pipx: Option<PackageDistribution>,
    /// Python (uv): `uvx <package> [args...]`
    pub uvx: Option<PackageDistribution>,
    // Future: cargo (cargo-binstall / cargo install)
    // Future: binary (platform-specific archive downloads)
}

impl AgentDistributionToml {
    /// Validate that exactly one distribution variant is set.
    fn validate(&self) -> Result<(), String> {
        let count = [
            self.local.is_some(),
            self.npx.is_some(),
            self.bunx.is_some(),
            self.pipx.is_some(),
            self.uvx.is_some(),
        ]
        .iter()
        .filter(|&&b| b)
        .count();

        if count == 0 {
            return Err(
                "Agent distribution must specify exactly one of: local, npx, bunx, pipx, uvx"
                    .to_string(),
            );
        }
        if count > 1 {
            return Err(
                "Agent distribution must specify exactly one of: local, npx, bunx, pipx, uvx (found multiple)"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Validate and resolve into a clean enum variant.
    pub fn resolve(&self) -> Result<ResolvedDistribution, String> {
        self.validate()?;

        if let Some(local) = &self.local {
            local.launch.validate(&local.env)?;
            return Ok(ResolvedDistribution::Local {
                command: local.command.clone(),
                args: local.args.clone(),
                env: local.env.clone(),
                launch: local.launch.clone(),
            });
        }
        if let Some(npx) = &self.npx {
            return Ok(ResolvedDistribution::Npx {
                package: npx.package.clone(),
                args: npx.args.clone(),
            });
        }
        if let Some(bunx) = &self.bunx {
            return Ok(ResolvedDistribution::Bunx {
                package: bunx.package.clone(),
                args: bunx.args.clone(),
            });
        }
        if let Some(pipx) = &self.pipx {
            return Ok(ResolvedDistribution::Pipx {
                package: pipx.package.clone(),
                args: pipx.args.clone(),
            });
        }
        if let Some(uvx) = &self.uvx {
            return Ok(ResolvedDistribution::Uvx {
                package: uvx.package.clone(),
                args: uvx.args.clone(),
            });
        }
        unreachable!("validate() ensures exactly one variant is set")
    }
}

/// A launcher exposes an already prepared directory to the ACP server here.
pub const AGENT_RUNTIME_ENV: &str = "NORI_AGENT_RUNTIME_DIR";

/// Compare variable names as the child process environment does on this platform.
pub fn env_names_equal(left: &str, right: &str) -> bool {
    #[cfg(windows)]
    {
        if left.is_ascii() && right.is_ascii() {
            return left.eq_ignore_ascii_case(right);
        }
        // Command uses Windows' ordinal case comparison for UTF-16 names.
        let mut environment = std::process::Command::new("");
        environment.env(left, "").env(right, "");
        environment.get_envs().count() == 1
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

/// Optional process settings for a locally registered ACP server.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct LocalLaunchOptions {
    /// Prefix argv: the wrapper executable followed by its own arguments.
    pub wrapper: Option<Vec<String>>,
    /// Variables to remove from the inherited child environment.
    #[serde(default)]
    pub env_remove: Vec<String>,
    /// An existing, absolute directory containing files supplied by the caller.
    pub runtime_dir: Option<PathBuf>,
}

impl LocalLaunchOptions {
    fn validate(&self, env: &HashMap<String, String>) -> Result<(), String> {
        if let Some(wrapper) = &self.wrapper
            && (wrapper
                .first()
                .is_none_or(|program| program.trim().is_empty())
                || wrapper.iter().any(|arg| arg.contains('\0')))
        {
            return Err("wrapper needs a nonempty executable and valid arguments".to_string());
        }
        for key in &self.env_remove {
            if key.is_empty() || key.contains(['=', '\0']) {
                return Err("env_remove needs nonempty environment variable names".to_string());
            }
            if env.keys().any(|name| env_names_equal(name, key)) {
                return Err(format!("cannot both set and remove {key}"));
            }
        }
        if let Some(dir) = &self.runtime_dir {
            if env
                .keys()
                .chain(&self.env_remove)
                .any(|key| key.eq_ignore_ascii_case(AGENT_RUNTIME_ENV))
            {
                return Err(format!(
                    "runtime_dir supplies {AGENT_RUNTIME_ENV}; omit it from env and env_remove"
                ));
            }
            if !dir.is_absolute() {
                return Err("runtime_dir must be absolute".to_string());
            }
        }
        Ok(())
    }
}

/// Local binary distribution: direct command execution.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LocalDistribution {
    #[serde(flatten)]
    pub launch: LocalLaunchOptions,
    /// Path to the executable
    pub command: String,
    /// Arguments to pass to the command
    #[serde(default)]
    pub args: Vec<String>,
    /// Environment variables to set
    #[serde(default)]
    pub env: HashMap<String, String>,
}

/// Package manager distribution: `<manager> <package> [args...]`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PackageDistribution {
    /// Package name (e.g. "@google/gemini-cli", "kimi-cli")
    pub package: String,
    /// Extra arguments to pass after the package name
    #[serde(default)]
    pub args: Vec<String>,
}

/// Resolved (validated) distribution — exactly one variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedDistribution {
    /// Local binary: direct command execution
    Local {
        launch: LocalLaunchOptions,
        command: String,
        args: Vec<String>,
        env: HashMap<String, String>,
    },
    /// Node.js: `npx <package> [args...]`
    Npx { package: String, args: Vec<String> },
    /// Bun: `bunx <package> [args...]`
    Bunx { package: String, args: Vec<String> },
    /// Python: `pipx run <package> [args...]`
    Pipx { package: String, args: Vec<String> },
    /// Python (uv): `uvx <package> [args...]`
    Uvx { package: String, args: Vec<String> },
    // Future: Cargo { crate_name: String, version: Option<String>, binary: Option<String> }
    // Future: Binary { url: String, platforms: HashMap<String, BinaryPlatformConfig> }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DedicatedRoots {
    pub binding_id: String,
    pub cwd: PathBuf,
    pub home: PathBuf,
}

/// Whether a rebuilt side session needs the OS read-only launch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SideConfinement {
    /// Start rebuilt side sessions directly without OS read-only confinement.
    #[default]
    None,
    /// Use the OS read-only launch when the machine supports it. Otherwise
    /// start the side without it and report that to the caller.
    Preferred,
    /// Refuse a side session the machine cannot confine.
    Required,
}

/// The permission mode a host gives sessions that clients start through ACP
/// `session/new`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostDefaultMode {
    Ask,
    #[default]
    Agent,
    ApproveAll,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HostConfig {
    pub managed: bool,
    /// Unset keeps each folder's own `approval_policy`.
    pub default_mode: Option<HostDefaultMode>,
    pub side_sessions: bool,
    pub side_confinement: SideConfinement,
    pub max_sessions: i32,
    /// Clients the background host serves at once over its WebSocket
    /// endpoints (`/acp` and `/sessions`).
    pub max_clients: i32,
    pub bindings_root: Option<PathBuf>,
    pub dedicated_roots: Option<DedicatedRoots>,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            managed: false,
            default_mode: None,
            side_sessions: false,
            side_confinement: SideConfinement::default(),
            max_sessions: DEFAULT_MAX_SESSIONS,
            max_clients: DEFAULT_MAX_CLIENTS,
            bindings_root: None,
            dedicated_roots: None,
        }
    }
}

/// TOML-deserializable config structure (all fields optional)
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct NoriConfigToml {
    #[serde(default)]
    pub host: HostConfig,
    /// The ACP agent to use (e.g., "claude-code", "codex", "gemini")
    /// This is persisted to track the user's agent preference.
    pub agent: Option<String>,

    /// Sandbox mode for command execution
    pub sandbox_mode: Option<SandboxMode>,

    /// Settings applied when the sandbox uses workspace-write mode.
    pub sandbox_workspace_write: Option<SandboxWorkspaceWrite>,

    /// Approval policy for commands
    pub approval_policy: Option<AskForApproval>,

    /// Environment inherited by sandboxed commands.
    #[serde(default)]
    pub shell_environment_policy: ShellEnvironmentPolicyToml,

    /// History persistence policy
    pub history_persistence: Option<HistoryPersistence>,

    /// Which Chrome profile the `/browser` command launches against.
    pub browser_profile: Option<BrowserProfileMode>,

    /// External notifier command and arguments.
    pub notify: Option<Vec<String>>,

    /// ACP wire proxy logging settings
    #[serde(default)]
    pub acp_proxy: AcpProxyConfigToml,

    /// TUI settings
    #[serde(default)]
    pub tui: TuiConfigToml,

    /// MCP server configurations (optional)
    #[serde(default)]
    pub mcp_servers: HashMap<String, McpServerConfig>,

    /// Session lifecycle hooks
    #[serde(default)]
    pub hooks: HooksConfigToml,

    /// Default model overrides per agent (e.g., claude-code = "haiku")
    #[serde(default)]
    pub default_models: HashMap<String, String>,

    /// Per-agent choice between the agent's own login and a saved API key.
    #[serde(default)]
    pub auth: HashMap<String, crate::AgentAuthPreference>,

    #[serde(
        default,
        deserialize_with = "crate::token_providers::deserialize_entries"
    )]
    pub token_providers: Vec<crate::token_providers::TokenProvider>,
    #[serde(
        default,
        deserialize_with = "crate::token_providers::deserialize_bindings"
    )]
    pub agent_token_providers: HashMap<String, String>,

    /// Custom agent definitions
    #[serde(default)]
    pub agents: Vec<AgentConfigToml>,

    /// Launch overrides for ACP adapters, keyed by agent slug
    #[serde(default)]
    pub acp_adapters: HashMap<String, AcpAdapterToml>,

    /// Which agents the agent picker lists
    #[serde(default)]
    pub agent_picker: AgentPickerToml,

    /// Cloud session settings
    #[serde(default)]
    pub cloud: CloudConfigToml,

    /// Whether to check for Nori updates at startup.
    pub check_for_update_on_startup: Option<bool>,

    /// Disable burst-paste detection in the prompt composer.
    pub disable_paste_burst: Option<bool>,

    /// Nori-owned feature switches.
    #[serde(default)]
    pub features: FeaturesToml,

    /// User acknowledgement state for safety notices.
    #[serde(default)]
    pub notice: Notice,

    /// Per-project trust settings, keyed by project path.
    #[serde(default)]
    pub projects: HashMap<String, ProjectConfig>,
}

/// Workspace-write sandbox settings from `config.toml`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SandboxWorkspaceWrite {
    #[serde(default)]
    pub writable_roots: Vec<PathBuf>,
    #[serde(default)]
    pub network_access: bool,
    #[serde(default)]
    pub exclude_tmpdir_env_var: bool,
    #[serde(default)]
    pub exclude_slash_tmp: bool,
}

/// Feature switches that still affect the Nori runtime.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FeaturesToml {
    pub enable_experimental_windows_sandbox: Option<bool>,
    /// Use the skillsets v2 CLI (list, layer, unlayer) for the skillset
    /// picker and footer instead of the v1 commands.
    pub skillsets_v2: Option<bool>,
}

/// Persisted safety notice acknowledgements.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Notice {
    pub hide_full_access_warning: Option<bool>,
    pub hide_world_writable_warning: Option<bool>,
}

/// TOML settings for cloud session integration.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CloudConfigToml {
    /// Broker URL for cloud sessions (e.g., "https://nori-broker.myorg.fly.dev")
    pub broker_url: Option<String>,
}

/// TOML settings for ACP wire proxy logging.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AcpProxyConfigToml {
    /// Whether to record raw ACP JSON-RPC messages to disk.
    pub enabled: Option<bool>,
}

/// Resolved ACP wire proxy logging settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpProxyConfig {
    /// Whether wire logging is enabled.
    pub enabled: bool,
    /// Directory where per-child JSONL wire logs are written.
    pub log_dir: PathBuf,
}

impl AcpProxyConfig {
    /// Build resolved proxy settings from TOML and the Nori home directory.
    pub fn from_toml(toml: AcpProxyConfigToml, nori_home: &std::path::Path) -> Self {
        Self {
            enabled: toml.enabled.unwrap_or(false),
            log_dir: nori_home.join("acp-wire"),
        }
    }

    /// Disabled proxy settings for tests and direct internal callers.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            log_dir: PathBuf::new(),
        }
    }
}

/// Whether terminal notifications (OSC 9) are enabled or disabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalNotifications {
    Enabled,
    Disabled,
}

/// Whether OS-level desktop notifications are enabled or disabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OsNotifications {
    Enabled,
    Disabled,
}

/// How long after idle before sending a notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NotifyAfterIdle {
    #[default]
    #[serde(rename = "5s")]
    FiveSeconds,
    #[serde(rename = "10s")]
    TenSeconds,
    #[serde(rename = "30s")]
    ThirtySeconds,
    #[serde(rename = "60s")]
    SixtySeconds,
    #[serde(rename = "disabled")]
    Disabled,
}

impl NotifyAfterIdle {
    /// Returns the duration for the idle timeout, or `None` if disabled.
    pub fn as_duration(&self) -> Option<Duration> {
        match self {
            Self::FiveSeconds => Some(Duration::from_secs(5)),
            Self::TenSeconds => Some(Duration::from_secs(10)),
            Self::ThirtySeconds => Some(Duration::from_secs(30)),
            Self::SixtySeconds => Some(Duration::from_secs(60)),
            Self::Disabled => None,
        }
    }

    /// Human-readable name for display in the TUI.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::FiveSeconds => "5 seconds",
            Self::TenSeconds => "10 seconds",
            Self::ThirtySeconds => "30 seconds",
            Self::SixtySeconds => "1 minute",
            Self::Disabled => "Disabled",
        }
    }

    /// TOML string representation for persistence.
    pub fn toml_value(&self) -> &'static str {
        match self {
            Self::FiveSeconds => "5s",
            Self::TenSeconds => "10s",
            Self::ThirtySeconds => "30s",
            Self::SixtySeconds => "60s",
            Self::Disabled => "disabled",
        }
    }

    /// All variants in order, for building picker UIs.
    pub fn all_variants() -> &'static [NotifyAfterIdle] {
        &[
            Self::FiveSeconds,
            Self::TenSeconds,
            Self::ThirtySeconds,
            Self::SixtySeconds,
            Self::Disabled,
        ]
    }
}

// ============================================================================
// Auto Worktree Configuration
// ============================================================================

/// Whether to automatically create a git worktree at session start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoWorktree {
    /// Always create a worktree automatically.
    Automatic,
    /// Ask the user at session start whether to create a worktree.
    Ask,
    /// Never create a worktree automatically.
    #[default]
    Off,
}

impl AutoWorktree {
    /// Human-readable name for display in the TUI.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Ask => "Ask",
            Self::Off => "Off",
        }
    }

    /// TOML string representation for persistence.
    pub fn toml_value(&self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Ask => "ask",
            Self::Off => "off",
        }
    }

    /// All variants in order, for building picker UIs.
    pub fn all_variants() -> &'static [AutoWorktree] {
        &[Self::Automatic, Self::Ask, Self::Off]
    }

    /// Returns true if a worktree should be created (either automatically or
    /// after asking and getting confirmation).
    pub fn is_enabled(&self) -> bool {
        matches!(self, Self::Automatic | Self::Ask)
    }
}

impl Serialize for AutoWorktree {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.toml_value())
    }
}

impl<'de> Deserialize<'de> for AutoWorktree {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct AutoWorktreeVisitor;

        impl<'de> serde::de::Visitor<'de> for AutoWorktreeVisitor {
            type Value = AutoWorktree;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a boolean or one of \"automatic\", \"ask\", \"off\"")
            }

            fn visit_bool<E>(self, value: bool) -> Result<AutoWorktree, E>
            where
                E: serde::de::Error,
            {
                Ok(if value {
                    AutoWorktree::Automatic
                } else {
                    AutoWorktree::Off
                })
            }

            fn visit_str<E>(self, value: &str) -> Result<AutoWorktree, E>
            where
                E: serde::de::Error,
            {
                match value {
                    "automatic" => Ok(AutoWorktree::Automatic),
                    "ask" => Ok(AutoWorktree::Ask),
                    "off" => Ok(AutoWorktree::Off),
                    _ => Err(E::unknown_variant(value, &["automatic", "ask", "off"])),
                }
            }
        }

        deserializer.deserialize_any(AutoWorktreeVisitor)
    }
}

// ============================================================================
// Vim Enter Behavior Configuration
// ============================================================================

/// How the Enter key behaves when vim mode is active.
///
/// This setting doubles as the vim mode on/off switch: `Off` disables vim mode
/// entirely, while the other variants enable vim mode with the chosen Enter
/// key semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VimEnterBehavior {
    /// Enter inserts a newline in INSERT mode, submits in NORMAL mode.
    Newline,
    /// Enter submits in INSERT mode, inserts a newline in NORMAL mode.
    Submit,
    /// Enter submits in both INSERT and NORMAL mode.
    AlwaysSubmit,
    /// Vim mode is disabled.
    #[default]
    Off,
}

impl VimEnterBehavior {
    /// Human-readable name for display in the TUI.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Newline => "Submit in NORMAL",
            Self::Submit => "Submit in INSERT",
            Self::AlwaysSubmit => "Always Submit",
            Self::Off => "Off",
        }
    }

    /// TOML string representation for persistence.
    pub fn toml_value(&self) -> &'static str {
        match self {
            Self::Newline => "newline",
            Self::Submit => "submit",
            Self::AlwaysSubmit => "always_submit",
            Self::Off => "off",
        }
    }

    /// All variants in order, for building picker UIs.
    pub fn all_variants() -> &'static [VimEnterBehavior] {
        &[Self::Newline, Self::Submit, Self::AlwaysSubmit, Self::Off]
    }

    /// Returns true if vim mode is enabled (i.e. not Off).
    pub fn is_enabled(&self) -> bool {
        !matches!(self, Self::Off)
    }
}

impl Serialize for VimEnterBehavior {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.toml_value())
    }
}

impl<'de> Deserialize<'de> for VimEnterBehavior {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct VimEnterBehaviorVisitor;

        impl<'de> serde::de::Visitor<'de> for VimEnterBehaviorVisitor {
            type Value = VimEnterBehavior;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str(
                    "a boolean or one of \"newline\", \"submit\", \"always_submit\", \"off\"",
                )
            }

            fn visit_bool<E>(self, value: bool) -> Result<VimEnterBehavior, E>
            where
                E: serde::de::Error,
            {
                Ok(if value {
                    VimEnterBehavior::Submit
                } else {
                    VimEnterBehavior::Off
                })
            }

            fn visit_str<E>(self, value: &str) -> Result<VimEnterBehavior, E>
            where
                E: serde::de::Error,
            {
                match value {
                    "newline" => Ok(VimEnterBehavior::Newline),
                    "submit" => Ok(VimEnterBehavior::Submit),
                    "always_submit" => Ok(VimEnterBehavior::AlwaysSubmit),
                    "off" => Ok(VimEnterBehavior::Off),
                    _ => Err(E::unknown_variant(
                        value,
                        &["newline", "submit", "always_submit", "off"],
                    )),
                }
            }
        }

        deserializer.deserialize_any(VimEnterBehaviorVisitor)
    }
}

// ============================================================================
// Script Timeout Configuration
// ============================================================================

/// A freeform duration string for script execution timeouts (e.g. "30s", "2m").
///
/// Supported suffixes: `s` (seconds), `m` (minutes). The raw string is
/// preserved for display and TOML round-tripping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptTimeout(String, Duration);

impl ScriptTimeout {
    /// Default timeout: 30 seconds.
    const DEFAULT_SECS: u64 = 30;

    /// Parse a duration string like "30s" or "2m".
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Self {
        let duration = Self::parse_duration(s).unwrap_or(Duration::from_secs(Self::DEFAULT_SECS));
        Self(s.to_string(), duration)
    }

    fn parse_duration(s: &str) -> Option<Duration> {
        let s = s.trim();
        if let Some(num) = s.strip_suffix('s') {
            num.parse::<u64>().ok().map(Duration::from_secs)
        } else if let Some(num) = s.strip_suffix('m') {
            num.parse::<u64>().ok().map(|m| Duration::from_secs(m * 60))
        } else {
            s.parse::<u64>().ok().map(Duration::from_secs)
        }
    }

    /// The resolved duration.
    pub fn as_duration(&self) -> Duration {
        self.1
    }

    /// Human-readable name for display in the TUI.
    pub fn display_name(&self) -> &str {
        &self.0
    }

    /// TOML string representation for persistence.
    pub fn toml_value(&self) -> &str {
        &self.0
    }

    /// Common timeout values for building picker UIs.
    pub fn all_common_values() -> Vec<ScriptTimeout> {
        vec![
            ScriptTimeout::from_str("10s"),
            ScriptTimeout::from_str("30s"),
            ScriptTimeout::from_str("1m"),
            ScriptTimeout::from_str("2m"),
            ScriptTimeout::from_str("5m"),
        ]
    }
}

impl Default for ScriptTimeout {
    fn default() -> Self {
        Self("30s".to_string(), Duration::from_secs(Self::DEFAULT_SECS))
    }
}

impl Serialize for ScriptTimeout {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ScriptTimeout {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        Ok(ScriptTimeout::from_str(&s))
    }
}

// ============================================================================
// Hotkey Configuration
// ============================================================================

/// A configurable hotkey action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    /// Open the transcript pager overlay.
    OpenTranscript,
    /// Open an external editor for composing.
    OpenEditor,
    /// Move cursor one character backward.
    MoveBackwardChar,
    /// Move cursor one character forward.
    MoveForwardChar,
    /// Move cursor to beginning of line.
    MoveBeginningOfLine,
    /// Move cursor to end of line.
    MoveEndOfLine,
    /// Move cursor one word backward.
    MoveBackwardWord,
    /// Move cursor one word forward.
    MoveForwardWord,
    /// Delete one character backward.
    DeleteBackwardChar,
    /// Delete one character forward.
    DeleteForwardChar,
    /// Delete one word backward.
    DeleteBackwardWord,
    /// Kill text to end of line.
    KillToEndOfLine,
    /// Kill text to beginning of line.
    KillToBeginningOfLine,
    /// Yank (paste) killed text.
    Yank,
    /// Search prompt history (reverse search).
    HistorySearch,
    /// Toggle the pinned plan drawer between collapsed and expanded.
    TogglePlanDrawer,
    /// Switch between the inline view and the full-screen view.
    ToggleScreen,
    /// Move to the previous session (multi-session only).
    PreviousSession,
    /// Move to the next session (multi-session only).
    NextSession,
    /// Move to the next session waiting on the user (multi-session only).
    NextWaitingSession,
    /// Open the session list (multi-session only).
    OpenSessionList,
    /// Move from a delegated child to its parent session (multi-session only).
    ParentSession,
}

impl HotkeyAction {
    /// Human-readable name for display in the TUI.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::OpenTranscript => "Open Transcript",
            Self::OpenEditor => "Open Editor",
            Self::MoveBackwardChar => "Move Backward Char",
            Self::MoveForwardChar => "Move Forward Char",
            Self::MoveBeginningOfLine => "Move to Line Start",
            Self::MoveEndOfLine => "Move to Line End",
            Self::MoveBackwardWord => "Move Backward Word",
            Self::MoveForwardWord => "Move Forward Word",
            Self::DeleteBackwardChar => "Delete Backward Char",
            Self::DeleteForwardChar => "Delete Forward Char",
            Self::DeleteBackwardWord => "Delete Backward Word",
            Self::KillToEndOfLine => "Kill to Line End",
            Self::KillToBeginningOfLine => "Kill to Line Start",
            Self::Yank => "Yank",
            Self::HistorySearch => "History Search",
            Self::TogglePlanDrawer => "Toggle Plan Drawer",
            Self::ToggleScreen => "Toggle Screen",
            Self::PreviousSession => "Previous Session",
            Self::NextSession => "Next Session",
            Self::NextWaitingSession => "Next Waiting Session",
            Self::OpenSessionList => "Open Session List",
            Self::ParentSession => "Parent Session",
        }
    }

    /// Description for the hotkey picker.
    pub fn description(&self) -> &'static str {
        match self {
            Self::OpenTranscript => "Open the transcript pager (alternate screen)",
            Self::OpenEditor => "Open an external editor to compose a message",
            Self::MoveBackwardChar => "Move cursor one character backward",
            Self::MoveForwardChar => "Move cursor one character forward",
            Self::MoveBeginningOfLine => "Move cursor to beginning of line",
            Self::MoveEndOfLine => "Move cursor to end of line",
            Self::MoveBackwardWord => "Move cursor one word backward",
            Self::MoveForwardWord => "Move cursor one word forward",
            Self::DeleteBackwardChar => "Delete one character backward",
            Self::DeleteForwardChar => "Delete one character forward",
            Self::DeleteBackwardWord => "Delete one word backward",
            Self::KillToEndOfLine => "Kill text to end of line",
            Self::KillToBeginningOfLine => "Kill text to beginning of line",
            Self::Yank => "Yank (paste) killed text",
            Self::HistorySearch => "Search prompt history (reverse search)",
            Self::TogglePlanDrawer => {
                "Toggle the pinned plan drawer between collapsed and expanded"
            }
            Self::ToggleScreen => "Switch between the inline and full-screen views",
            Self::PreviousSession => "Move to the previous session",
            Self::NextSession => "Move to the next session",
            Self::NextWaitingSession => {
                "Move to the next session waiting on you (empty prompt only)"
            }
            Self::OpenSessionList => "Open the list of sessions",
            Self::ParentSession => "Move from a delegated child to its parent session",
        }
    }

    /// The TOML key name for this action under `[tui.hotkeys]`.
    pub fn toml_key(&self) -> &'static str {
        match self {
            Self::OpenTranscript => "open_transcript",
            Self::OpenEditor => "open_editor",
            Self::MoveBackwardChar => "move_backward_char",
            Self::MoveForwardChar => "move_forward_char",
            Self::MoveBeginningOfLine => "move_beginning_of_line",
            Self::MoveEndOfLine => "move_end_of_line",
            Self::MoveBackwardWord => "move_backward_word",
            Self::MoveForwardWord => "move_forward_word",
            Self::DeleteBackwardChar => "delete_backward_char",
            Self::DeleteForwardChar => "delete_forward_char",
            Self::DeleteBackwardWord => "delete_backward_word",
            Self::KillToEndOfLine => "kill_to_end_of_line",
            Self::KillToBeginningOfLine => "kill_to_beginning_of_line",
            Self::Yank => "yank",
            Self::HistorySearch => "history_search",
            Self::TogglePlanDrawer => "toggle_plan_drawer",
            Self::ToggleScreen => "toggle_screen",
            Self::PreviousSession => "previous_session",
            Self::NextSession => "next_session",
            Self::NextWaitingSession => "next_waiting_session",
            Self::OpenSessionList => "open_session_list",
            Self::ParentSession => "parent_session",
        }
    }

    /// The default binding string for this action.
    pub fn default_binding(&self) -> &'static str {
        match self {
            Self::OpenTranscript => "ctrl+t",
            Self::OpenEditor => "ctrl+g",
            Self::MoveBackwardChar => "ctrl+b",
            Self::MoveForwardChar => "ctrl+f",
            Self::MoveBeginningOfLine => "ctrl+a",
            Self::MoveEndOfLine => "ctrl+e",
            Self::MoveBackwardWord => "alt+b",
            Self::MoveForwardWord => "alt+f",
            Self::DeleteBackwardChar => "ctrl+h",
            Self::DeleteForwardChar => "ctrl+d",
            Self::DeleteBackwardWord => "ctrl+w",
            Self::KillToEndOfLine => "ctrl+k",
            Self::KillToBeginningOfLine => "ctrl+u",
            Self::Yank => "ctrl+y",
            Self::HistorySearch => "ctrl+r",
            Self::TogglePlanDrawer => "alt+p",
            Self::ToggleScreen => "ctrl+l",
            Self::PreviousSession => "alt+,",
            Self::NextSession => "alt+.",
            Self::NextWaitingSession => "alt+down",
            Self::OpenSessionList => "alt+s",
            Self::ParentSession => "alt+up",
        }
    }

    /// All hotkey actions, in display order.
    pub fn all_actions() -> &'static [HotkeyAction] {
        &[
            Self::OpenTranscript,
            Self::OpenEditor,
            Self::MoveBackwardChar,
            Self::MoveForwardChar,
            Self::MoveBeginningOfLine,
            Self::MoveEndOfLine,
            Self::MoveBackwardWord,
            Self::MoveForwardWord,
            Self::DeleteBackwardChar,
            Self::DeleteForwardChar,
            Self::DeleteBackwardWord,
            Self::KillToEndOfLine,
            Self::KillToBeginningOfLine,
            Self::Yank,
            Self::HistorySearch,
            Self::TogglePlanDrawer,
            Self::ToggleScreen,
            Self::PreviousSession,
            Self::NextSession,
            Self::NextWaitingSession,
            Self::OpenSessionList,
            Self::ParentSession,
        ]
    }
}

impl fmt::Display for HotkeyAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

/// A hotkey binding represented as a string (e.g. "ctrl+t", "alt+g", "none").
///
/// The string format is: `[modifier+]key` where modifier is `ctrl`, `alt`, or `shift`,
/// and key is a single character, `enter`, `esc`, `f1`-`f12`, etc.
/// The special value `"none"` means the action is unbound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyBinding(Option<String>);

impl HotkeyBinding {
    /// Create a binding from a key string like "ctrl+t".
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Self {
        if s == "none" {
            Self(None)
        } else {
            Self(Some(s.to_lowercase()))
        }
    }

    /// Create an unbound (none) binding.
    pub fn none() -> Self {
        Self(None)
    }

    /// Returns true if this binding is unbound.
    pub fn is_none(&self) -> bool {
        self.0.is_none()
    }

    /// Returns the binding string, or "none" if unbound.
    pub fn as_str(&self) -> &str {
        match &self.0 {
            Some(s) => s,
            None => "none",
        }
    }

    /// Human-readable display string (e.g. "ctrl + t" or "unbound").
    pub fn display_name(&self) -> String {
        match &self.0 {
            Some(s) => s.replace('+', " + "),
            None => "unbound".to_string(),
        }
    }

    /// TOML string for persistence.
    pub fn toml_value(&self) -> String {
        match &self.0 {
            Some(s) => s.clone(),
            None => "none".to_string(),
        }
    }
}

impl Serialize for HotkeyBinding {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.toml_value().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for HotkeyBinding {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        Ok(HotkeyBinding::from_str(&s))
    }
}

/// TOML-deserializable hotkey configuration.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HotkeyConfigToml {
    /// Hotkey for opening the transcript pager.
    pub open_transcript: Option<HotkeyBinding>,
    /// Hotkey for opening an external editor.
    pub open_editor: Option<HotkeyBinding>,
    /// Hotkey for moving cursor one character backward.
    pub move_backward_char: Option<HotkeyBinding>,
    /// Hotkey for moving cursor one character forward.
    pub move_forward_char: Option<HotkeyBinding>,
    /// Hotkey for moving cursor to beginning of line.
    pub move_beginning_of_line: Option<HotkeyBinding>,
    /// Hotkey for moving cursor to end of line.
    pub move_end_of_line: Option<HotkeyBinding>,
    /// Hotkey for moving cursor one word backward.
    pub move_backward_word: Option<HotkeyBinding>,
    /// Hotkey for moving cursor one word forward.
    pub move_forward_word: Option<HotkeyBinding>,
    /// Hotkey for deleting one character backward.
    pub delete_backward_char: Option<HotkeyBinding>,
    /// Hotkey for deleting one character forward.
    pub delete_forward_char: Option<HotkeyBinding>,
    /// Hotkey for deleting one word backward.
    pub delete_backward_word: Option<HotkeyBinding>,
    /// Hotkey for killing text to end of line.
    pub kill_to_end_of_line: Option<HotkeyBinding>,
    /// Hotkey for killing text to beginning of line.
    pub kill_to_beginning_of_line: Option<HotkeyBinding>,
    /// Hotkey for yanking (pasting) killed text.
    pub yank: Option<HotkeyBinding>,
    /// Hotkey for searching prompt history (reverse search).
    pub history_search: Option<HotkeyBinding>,
    /// Hotkey for toggling the pinned plan drawer.
    pub toggle_plan_drawer: Option<HotkeyBinding>,
    /// Hotkey for switching between the inline and full-screen views.
    pub toggle_screen: Option<HotkeyBinding>,
    /// Hotkey: move to the previous session.
    pub previous_session: Option<HotkeyBinding>,
    /// Hotkey: move to the next session.
    pub next_session: Option<HotkeyBinding>,
    /// Hotkey: move to the next session waiting on you (empty prompt only).
    pub next_waiting_session: Option<HotkeyBinding>,
    /// Hotkey: open the list of sessions.
    pub open_session_list: Option<HotkeyBinding>,
    /// Hotkey: move from a delegated child to its parent session.
    pub parent_session: Option<HotkeyBinding>,
}

/// Resolved hotkey configuration with defaults applied.
#[derive(Debug, Clone)]
pub struct HotkeyConfig {
    /// Hotkey for opening the transcript pager.
    pub open_transcript: HotkeyBinding,
    /// Hotkey for opening an external editor.
    pub open_editor: HotkeyBinding,
    /// Hotkey for moving cursor one character backward.
    pub move_backward_char: HotkeyBinding,
    /// Hotkey for moving cursor one character forward.
    pub move_forward_char: HotkeyBinding,
    /// Hotkey for moving cursor to beginning of line.
    pub move_beginning_of_line: HotkeyBinding,
    /// Hotkey for moving cursor to end of line.
    pub move_end_of_line: HotkeyBinding,
    /// Hotkey for moving cursor one word backward.
    pub move_backward_word: HotkeyBinding,
    /// Hotkey for moving cursor one word forward.
    pub move_forward_word: HotkeyBinding,
    /// Hotkey for deleting one character backward.
    pub delete_backward_char: HotkeyBinding,
    /// Hotkey for deleting one character forward.
    pub delete_forward_char: HotkeyBinding,
    /// Hotkey for deleting one word backward.
    pub delete_backward_word: HotkeyBinding,
    /// Hotkey for killing text to end of line.
    pub kill_to_end_of_line: HotkeyBinding,
    /// Hotkey for killing text to beginning of line.
    pub kill_to_beginning_of_line: HotkeyBinding,
    /// Hotkey for yanking (pasting) killed text.
    pub yank: HotkeyBinding,
    /// Hotkey for searching prompt history (reverse search).
    pub history_search: HotkeyBinding,
    /// Hotkey for toggling the pinned plan drawer.
    pub toggle_plan_drawer: HotkeyBinding,
    /// Hotkey for switching between the inline and full-screen views.
    pub toggle_screen: HotkeyBinding,
    /// Hotkey: move to the previous session.
    pub previous_session: HotkeyBinding,
    /// Hotkey: move to the next session.
    pub next_session: HotkeyBinding,
    /// Hotkey: move to the next session waiting on you (empty prompt only).
    pub next_waiting_session: HotkeyBinding,
    /// Hotkey: open the list of sessions.
    pub open_session_list: HotkeyBinding,
    /// Hotkey: move from a delegated child to its parent session.
    pub parent_session: HotkeyBinding,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            open_transcript: HotkeyBinding::from_str(
                HotkeyAction::OpenTranscript.default_binding(),
            ),
            open_editor: HotkeyBinding::from_str(HotkeyAction::OpenEditor.default_binding()),
            move_backward_char: HotkeyBinding::from_str(
                HotkeyAction::MoveBackwardChar.default_binding(),
            ),
            move_forward_char: HotkeyBinding::from_str(
                HotkeyAction::MoveForwardChar.default_binding(),
            ),
            move_beginning_of_line: HotkeyBinding::from_str(
                HotkeyAction::MoveBeginningOfLine.default_binding(),
            ),
            move_end_of_line: HotkeyBinding::from_str(
                HotkeyAction::MoveEndOfLine.default_binding(),
            ),
            move_backward_word: HotkeyBinding::from_str(
                HotkeyAction::MoveBackwardWord.default_binding(),
            ),
            move_forward_word: HotkeyBinding::from_str(
                HotkeyAction::MoveForwardWord.default_binding(),
            ),
            delete_backward_char: HotkeyBinding::from_str(
                HotkeyAction::DeleteBackwardChar.default_binding(),
            ),
            delete_forward_char: HotkeyBinding::from_str(
                HotkeyAction::DeleteForwardChar.default_binding(),
            ),
            delete_backward_word: HotkeyBinding::from_str(
                HotkeyAction::DeleteBackwardWord.default_binding(),
            ),
            kill_to_end_of_line: HotkeyBinding::from_str(
                HotkeyAction::KillToEndOfLine.default_binding(),
            ),
            kill_to_beginning_of_line: HotkeyBinding::from_str(
                HotkeyAction::KillToBeginningOfLine.default_binding(),
            ),
            yank: HotkeyBinding::from_str(HotkeyAction::Yank.default_binding()),
            history_search: HotkeyBinding::from_str(HotkeyAction::HistorySearch.default_binding()),
            toggle_plan_drawer: HotkeyBinding::from_str(
                HotkeyAction::TogglePlanDrawer.default_binding(),
            ),
            toggle_screen: HotkeyBinding::from_str(HotkeyAction::ToggleScreen.default_binding()),
            previous_session: HotkeyBinding::from_str(
                HotkeyAction::PreviousSession.default_binding(),
            ),
            next_session: HotkeyBinding::from_str(HotkeyAction::NextSession.default_binding()),
            next_waiting_session: HotkeyBinding::from_str(
                HotkeyAction::NextWaitingSession.default_binding(),
            ),
            open_session_list: HotkeyBinding::from_str(
                HotkeyAction::OpenSessionList.default_binding(),
            ),
            parent_session: HotkeyBinding::from_str(HotkeyAction::ParentSession.default_binding()),
        }
    }
}

impl HotkeyConfig {
    /// Resolve from TOML config, applying defaults for missing values.
    pub fn from_toml(toml: &HotkeyConfigToml) -> Self {
        let defaults = Self::default();
        Self {
            open_transcript: toml
                .open_transcript
                .clone()
                .unwrap_or(defaults.open_transcript),
            open_editor: toml.open_editor.clone().unwrap_or(defaults.open_editor),
            move_backward_char: toml
                .move_backward_char
                .clone()
                .unwrap_or(defaults.move_backward_char),
            move_forward_char: toml
                .move_forward_char
                .clone()
                .unwrap_or(defaults.move_forward_char),
            move_beginning_of_line: toml
                .move_beginning_of_line
                .clone()
                .unwrap_or(defaults.move_beginning_of_line),
            move_end_of_line: toml
                .move_end_of_line
                .clone()
                .unwrap_or(defaults.move_end_of_line),
            move_backward_word: toml
                .move_backward_word
                .clone()
                .unwrap_or(defaults.move_backward_word),
            move_forward_word: toml
                .move_forward_word
                .clone()
                .unwrap_or(defaults.move_forward_word),
            delete_backward_char: toml
                .delete_backward_char
                .clone()
                .unwrap_or(defaults.delete_backward_char),
            delete_forward_char: toml
                .delete_forward_char
                .clone()
                .unwrap_or(defaults.delete_forward_char),
            delete_backward_word: toml
                .delete_backward_word
                .clone()
                .unwrap_or(defaults.delete_backward_word),
            kill_to_end_of_line: toml
                .kill_to_end_of_line
                .clone()
                .unwrap_or(defaults.kill_to_end_of_line),
            kill_to_beginning_of_line: toml
                .kill_to_beginning_of_line
                .clone()
                .unwrap_or(defaults.kill_to_beginning_of_line),
            yank: toml.yank.clone().unwrap_or(defaults.yank),
            history_search: toml
                .history_search
                .clone()
                .unwrap_or(defaults.history_search),
            toggle_plan_drawer: toml
                .toggle_plan_drawer
                .clone()
                .unwrap_or(defaults.toggle_plan_drawer),
            toggle_screen: toml.toggle_screen.clone().unwrap_or(defaults.toggle_screen),
            previous_session: toml
                .previous_session
                .clone()
                .unwrap_or(defaults.previous_session),
            next_session: toml.next_session.clone().unwrap_or(defaults.next_session),
            next_waiting_session: toml
                .next_waiting_session
                .clone()
                .unwrap_or(defaults.next_waiting_session),
            open_session_list: toml
                .open_session_list
                .clone()
                .unwrap_or(defaults.open_session_list),
            parent_session: toml
                .parent_session
                .clone()
                .unwrap_or(defaults.parent_session),
        }
    }

    /// Get the binding for a given action.
    pub fn binding_for(&self, action: HotkeyAction) -> &HotkeyBinding {
        match action {
            HotkeyAction::OpenTranscript => &self.open_transcript,
            HotkeyAction::OpenEditor => &self.open_editor,
            HotkeyAction::MoveBackwardChar => &self.move_backward_char,
            HotkeyAction::MoveForwardChar => &self.move_forward_char,
            HotkeyAction::MoveBeginningOfLine => &self.move_beginning_of_line,
            HotkeyAction::MoveEndOfLine => &self.move_end_of_line,
            HotkeyAction::MoveBackwardWord => &self.move_backward_word,
            HotkeyAction::MoveForwardWord => &self.move_forward_word,
            HotkeyAction::DeleteBackwardChar => &self.delete_backward_char,
            HotkeyAction::DeleteForwardChar => &self.delete_forward_char,
            HotkeyAction::DeleteBackwardWord => &self.delete_backward_word,
            HotkeyAction::KillToEndOfLine => &self.kill_to_end_of_line,
            HotkeyAction::KillToBeginningOfLine => &self.kill_to_beginning_of_line,
            HotkeyAction::Yank => &self.yank,
            HotkeyAction::HistorySearch => &self.history_search,
            HotkeyAction::TogglePlanDrawer => &self.toggle_plan_drawer,
            HotkeyAction::ToggleScreen => &self.toggle_screen,
            HotkeyAction::PreviousSession => &self.previous_session,
            HotkeyAction::NextSession => &self.next_session,
            HotkeyAction::NextWaitingSession => &self.next_waiting_session,
            HotkeyAction::OpenSessionList => &self.open_session_list,
            HotkeyAction::ParentSession => &self.parent_session,
        }
    }

    /// Set the binding for a given action.
    pub fn set_binding(&mut self, action: HotkeyAction, binding: HotkeyBinding) {
        match action {
            HotkeyAction::OpenTranscript => self.open_transcript = binding,
            HotkeyAction::OpenEditor => self.open_editor = binding,
            HotkeyAction::MoveBackwardChar => self.move_backward_char = binding,
            HotkeyAction::MoveForwardChar => self.move_forward_char = binding,
            HotkeyAction::MoveBeginningOfLine => self.move_beginning_of_line = binding,
            HotkeyAction::MoveEndOfLine => self.move_end_of_line = binding,
            HotkeyAction::MoveBackwardWord => self.move_backward_word = binding,
            HotkeyAction::MoveForwardWord => self.move_forward_word = binding,
            HotkeyAction::DeleteBackwardChar => self.delete_backward_char = binding,
            HotkeyAction::DeleteForwardChar => self.delete_forward_char = binding,
            HotkeyAction::DeleteBackwardWord => self.delete_backward_word = binding,
            HotkeyAction::KillToEndOfLine => self.kill_to_end_of_line = binding,
            HotkeyAction::KillToBeginningOfLine => self.kill_to_beginning_of_line = binding,
            HotkeyAction::Yank => self.yank = binding,
            HotkeyAction::HistorySearch => self.history_search = binding,
            HotkeyAction::TogglePlanDrawer => self.toggle_plan_drawer = binding,
            HotkeyAction::ToggleScreen => self.toggle_screen = binding,
            HotkeyAction::PreviousSession => self.previous_session = binding,
            HotkeyAction::NextSession => self.next_session = binding,
            HotkeyAction::NextWaitingSession => self.next_waiting_session = binding,
            HotkeyAction::OpenSessionList => self.open_session_list = binding,
            HotkeyAction::ParentSession => self.parent_session = binding,
        }
    }

    /// Return all (action, binding) pairs.
    pub fn all_bindings(&self) -> Vec<(HotkeyAction, &HotkeyBinding)> {
        vec![
            (HotkeyAction::OpenTranscript, &self.open_transcript),
            (HotkeyAction::OpenEditor, &self.open_editor),
            (HotkeyAction::MoveBackwardChar, &self.move_backward_char),
            (HotkeyAction::MoveForwardChar, &self.move_forward_char),
            (
                HotkeyAction::MoveBeginningOfLine,
                &self.move_beginning_of_line,
            ),
            (HotkeyAction::MoveEndOfLine, &self.move_end_of_line),
            (HotkeyAction::MoveBackwardWord, &self.move_backward_word),
            (HotkeyAction::MoveForwardWord, &self.move_forward_word),
            (HotkeyAction::DeleteBackwardChar, &self.delete_backward_char),
            (HotkeyAction::DeleteForwardChar, &self.delete_forward_char),
            (HotkeyAction::DeleteBackwardWord, &self.delete_backward_word),
            (HotkeyAction::KillToEndOfLine, &self.kill_to_end_of_line),
            (
                HotkeyAction::KillToBeginningOfLine,
                &self.kill_to_beginning_of_line,
            ),
            (HotkeyAction::Yank, &self.yank),
            (HotkeyAction::HistorySearch, &self.history_search),
            (HotkeyAction::TogglePlanDrawer, &self.toggle_plan_drawer),
            (HotkeyAction::ToggleScreen, &self.toggle_screen),
            (HotkeyAction::PreviousSession, &self.previous_session),
            (HotkeyAction::NextSession, &self.next_session),
            (HotkeyAction::NextWaitingSession, &self.next_waiting_session),
            (HotkeyAction::OpenSessionList, &self.open_session_list),
            (HotkeyAction::ParentSession, &self.parent_session),
        ]
    }
}

// ============================================================================
// Footer Segment Configuration
// ============================================================================

/// Individual footer segments that can be enabled/disabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FooterSegment {
    /// Task summary: "Task: <summary>"
    PromptSummary,
    /// Agent-supplied session title: "Title: Fix login flakes"
    SessionTitle,
    /// Vim mode indicator: "NORMAL" or "INSERT"
    VimMode,
    /// Git branch: "⎇ branch-name"
    GitBranch,
    /// Worktree name: "Worktree: name"
    WorktreeName,
    /// Git stats: "+10 -3"
    GitStats,
    /// Default context window display: "27% / 128k"
    Context,
    /// Percentage of the context window currently used: "27%"
    ContextUsedPercent,
    /// Percentage of the context window still available: "73%"
    ContextRemainingPercent,
    /// Tokens currently used in the context window: "34.0k"
    ContextUsedTokens,
    /// Tokens still available in the context window: "94.0k"
    ContextRemainingTokens,
    /// Maximum context window size: "128k"
    ContextWindowTokens,
    /// Approval mode: "Approvals: Agent"
    ApprovalMode,
    /// Active skillset: "Skillset: name"
    Skillset,
    /// Nori version: "Skillsets v19.1.1"
    NoriVersion,
    /// Token usage: "Tokens: 77K total (32K cached)"
    TokenUsage,
    /// ACP mode indicator: "[ Plan ]"
    ModeIndicator,
    /// Cloud session identity: "☁ nori-fast-kazunoko-aac8". Only rendered when
    /// attached to a cloud-mode session; self-hides otherwise.
    CloudSession,
    /// Keys that work in the composer right now: "/ commands · ? help" on an
    /// empty prompt, "Enter send · Shift+Enter newline" once text is typed.
    ComposerHints,
}

impl FooterSegment {
    /// Human-readable name for display in the TUI.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::PromptSummary => "Task Summary",
            Self::SessionTitle => "Session Title",
            Self::VimMode => "Vim Mode",
            Self::GitBranch => "Git Branch",
            Self::WorktreeName => "Worktree Name",
            Self::GitStats => "Git Stats",
            Self::Context => "Context Window",
            Self::ContextUsedPercent => "Context Used %",
            Self::ContextRemainingPercent => "Context Remaining %",
            Self::ContextUsedTokens => "Context Used Tokens",
            Self::ContextRemainingTokens => "Context Remaining Tokens",
            Self::ContextWindowTokens => "Context Window Tokens",
            Self::ApprovalMode => "Approvals",
            Self::Skillset => "Skillset",
            Self::NoriVersion => "Skillset Version",
            Self::TokenUsage => "Token Usage",
            Self::ModeIndicator => "Mode Indicator",
            Self::CloudSession => "Cloud Session",
            Self::ComposerHints => "Composer Hints",
        }
    }

    /// The TOML key name for this segment under `[tui.footer_segments]`.
    pub fn toml_key(&self) -> &'static str {
        match self {
            Self::PromptSummary => "prompt_summary",
            Self::SessionTitle => "session_title",
            Self::VimMode => "vim_mode",
            Self::GitBranch => "git_branch",
            Self::WorktreeName => "worktree_name",
            Self::GitStats => "git_stats",
            Self::Context => "context",
            Self::ContextUsedPercent => "context_used_percent",
            Self::ContextRemainingPercent => "context_remaining_percent",
            Self::ContextUsedTokens => "context_used_tokens",
            Self::ContextRemainingTokens => "context_remaining_tokens",
            Self::ContextWindowTokens => "context_window_tokens",
            Self::ApprovalMode => "approval_mode",
            Self::Skillset => "skillset",
            Self::NoriVersion => "nori_version",
            Self::TokenUsage => "token_usage",
            Self::ModeIndicator => "mode_indicator",
            Self::CloudSession => "cloud_session",
            Self::ComposerHints => "composer_hints",
        }
    }

    /// All footer segment variants, in display order.
    pub fn all_variants() -> &'static [FooterSegment] {
        &[
            Self::PromptSummary,
            Self::SessionTitle,
            Self::VimMode,
            Self::GitBranch,
            Self::WorktreeName,
            Self::GitStats,
            Self::Context,
            Self::ContextUsedPercent,
            Self::ContextRemainingPercent,
            Self::ContextUsedTokens,
            Self::ContextRemainingTokens,
            Self::ContextWindowTokens,
            Self::ApprovalMode,
            Self::Skillset,
            Self::NoriVersion,
            Self::TokenUsage,
            Self::ModeIndicator,
            Self::CloudSession,
            Self::ComposerHints,
        ]
    }

    /// Default order of footer segments (same as all_variants).
    pub fn default_order() -> &'static [FooterSegment] {
        Self::all_variants()
    }

    fn from_toml_key(key: &str) -> Option<Self> {
        Self::all_variants()
            .iter()
            .copied()
            .find(|segment| segment.toml_key() == key)
    }
}

impl fmt::Display for FooterSegment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

/// TOML-deserializable footer segment configuration.
/// Each field is optional; unspecified fields use `FooterSegmentConfig::default`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FooterSegmentConfigToml {
    /// Enable/disable task summary segment.
    pub prompt_summary: Option<bool>,
    /// Enable/disable agent-supplied session title segment.
    pub session_title: Option<bool>,
    /// Enable/disable vim mode indicator.
    pub vim_mode: Option<bool>,
    /// Enable/disable git branch segment.
    pub git_branch: Option<bool>,
    /// Enable/disable worktree name segment.
    pub worktree_name: Option<bool>,
    /// Enable/disable git stats segment.
    pub git_stats: Option<bool>,
    /// Enable/disable context window segment.
    pub context: Option<bool>,
    /// Enable/disable context used percentage segment.
    pub context_used_percent: Option<bool>,
    /// Enable/disable context remaining percentage segment.
    pub context_remaining_percent: Option<bool>,
    /// Enable/disable context used token segment.
    pub context_used_tokens: Option<bool>,
    /// Enable/disable context remaining token segment.
    pub context_remaining_tokens: Option<bool>,
    /// Enable/disable context window maximum token segment.
    pub context_window_tokens: Option<bool>,
    /// Enable/disable approval mode segment.
    pub approval_mode: Option<bool>,
    /// Enable/disable active skillset segment.
    pub skillset: Option<bool>,
    /// Enable/disable nori version segment.
    pub nori_version: Option<bool>,
    /// Enable/disable token usage segment.
    pub token_usage: Option<bool>,
    /// Enable/disable ACP mode indicator segment.
    pub mode_indicator: Option<bool>,
    /// Enable/disable cloud session identity segment.
    pub cloud_session: Option<bool>,
    /// Enable/disable the composer key hints.
    pub composer_hints: Option<bool>,
}

/// Resolved footer segment configuration with defaults applied.
#[derive(Debug, Clone)]
pub struct FooterSegmentConfig {
    /// Enable/disable task summary segment.
    pub prompt_summary: bool,
    /// Enable/disable agent-supplied session title segment.
    pub session_title: bool,
    /// Enable/disable vim mode indicator.
    pub vim_mode: bool,
    /// Enable/disable git branch segment.
    pub git_branch: bool,
    /// Enable/disable worktree name segment.
    pub worktree_name: bool,
    /// Enable/disable git stats segment.
    pub git_stats: bool,
    /// Enable/disable context window segment.
    pub context: bool,
    /// Enable/disable context used percentage segment.
    pub context_used_percent: bool,
    /// Enable/disable context remaining percentage segment.
    pub context_remaining_percent: bool,
    /// Enable/disable context used token segment.
    pub context_used_tokens: bool,
    /// Enable/disable context remaining token segment.
    pub context_remaining_tokens: bool,
    /// Enable/disable context window maximum token segment.
    pub context_window_tokens: bool,
    /// Enable/disable approval mode segment.
    pub approval_mode: bool,
    /// Enable/disable active skillset segment.
    pub skillset: bool,
    /// Enable/disable nori version segment.
    pub nori_version: bool,
    /// Enable/disable token usage segment.
    pub token_usage: bool,
    /// Enable/disable ACP mode indicator segment.
    pub mode_indicator: bool,
    /// Enable/disable cloud session identity segment.
    pub cloud_session: bool,
    /// Enable/disable the composer key hints.
    pub composer_hints: bool,
}

impl Default for FooterSegmentConfig {
    fn default() -> Self {
        // Quiet defaults: an idle local shell shows where you are (branch,
        // worktree), how much room is left (context), and which agent mode is
        // active. Everything else is either self-hiding state that only
        // appears when it is true (cloud session, vim mode) or off, because it
        // is static, restates the transcript, or belongs in `/status`:
        // approvals, skillset, skillset version, session title, and cumulative
        // token usage. Each stays one `[tui.footer_segments]` line away.
        Self {
            prompt_summary: false,
            session_title: false,
            vim_mode: true,
            git_branch: true,
            worktree_name: true,
            git_stats: false,
            context: true,
            context_used_percent: false,
            context_remaining_percent: false,
            context_used_tokens: false,
            context_remaining_tokens: false,
            context_window_tokens: false,
            approval_mode: false,
            skillset: false,
            nori_version: false,
            token_usage: false,
            mode_indicator: true,
            cloud_session: true,
            composer_hints: true,
        }
    }
}

impl FooterSegmentConfig {
    /// Resolve from TOML config, applying defaults for missing values.
    pub fn from_toml(toml: &FooterSegmentConfigToml) -> Self {
        let defaults = Self::default();
        Self {
            prompt_summary: toml.prompt_summary.unwrap_or(defaults.prompt_summary),
            session_title: toml.session_title.unwrap_or(defaults.session_title),
            vim_mode: toml.vim_mode.unwrap_or(defaults.vim_mode),
            git_branch: toml.git_branch.unwrap_or(defaults.git_branch),
            worktree_name: toml.worktree_name.unwrap_or(defaults.worktree_name),
            git_stats: toml.git_stats.unwrap_or(defaults.git_stats),
            context: toml.context.unwrap_or(defaults.context),
            context_used_percent: toml
                .context_used_percent
                .unwrap_or(defaults.context_used_percent),
            context_remaining_percent: toml
                .context_remaining_percent
                .unwrap_or(defaults.context_remaining_percent),
            context_used_tokens: toml
                .context_used_tokens
                .unwrap_or(defaults.context_used_tokens),
            context_remaining_tokens: toml
                .context_remaining_tokens
                .unwrap_or(defaults.context_remaining_tokens),
            context_window_tokens: toml
                .context_window_tokens
                .unwrap_or(defaults.context_window_tokens),
            approval_mode: toml.approval_mode.unwrap_or(defaults.approval_mode),
            skillset: toml.skillset.unwrap_or(defaults.skillset),
            nori_version: toml.nori_version.unwrap_or(defaults.nori_version),
            token_usage: toml.token_usage.unwrap_or(defaults.token_usage),
            mode_indicator: toml.mode_indicator.unwrap_or(defaults.mode_indicator),
            cloud_session: toml.cloud_session.unwrap_or(defaults.cloud_session),
            composer_hints: toml.composer_hints.unwrap_or(defaults.composer_hints),
        }
    }

    /// Check if a segment is enabled.
    pub fn is_enabled(&self, segment: FooterSegment) -> bool {
        match segment {
            FooterSegment::PromptSummary => self.prompt_summary,
            FooterSegment::SessionTitle => self.session_title,
            FooterSegment::VimMode => self.vim_mode,
            FooterSegment::GitBranch => self.git_branch,
            FooterSegment::WorktreeName => self.worktree_name,
            FooterSegment::GitStats => self.git_stats,
            FooterSegment::Context => self.context,
            FooterSegment::ContextUsedPercent => self.context_used_percent,
            FooterSegment::ContextRemainingPercent => self.context_remaining_percent,
            FooterSegment::ContextUsedTokens => self.context_used_tokens,
            FooterSegment::ContextRemainingTokens => self.context_remaining_tokens,
            FooterSegment::ContextWindowTokens => self.context_window_tokens,
            FooterSegment::ApprovalMode => self.approval_mode,
            FooterSegment::Skillset => self.skillset,
            FooterSegment::NoriVersion => self.nori_version,
            FooterSegment::TokenUsage => self.token_usage,
            FooterSegment::ModeIndicator => self.mode_indicator,
            FooterSegment::CloudSession => self.cloud_session,
            FooterSegment::ComposerHints => self.composer_hints,
        }
    }

    /// Set whether a segment is enabled.
    pub fn set_enabled(&mut self, segment: FooterSegment, enabled: bool) {
        match segment {
            FooterSegment::PromptSummary => self.prompt_summary = enabled,
            FooterSegment::SessionTitle => self.session_title = enabled,
            FooterSegment::VimMode => self.vim_mode = enabled,
            FooterSegment::GitBranch => self.git_branch = enabled,
            FooterSegment::WorktreeName => self.worktree_name = enabled,
            FooterSegment::GitStats => self.git_stats = enabled,
            FooterSegment::Context => self.context = enabled,
            FooterSegment::ContextUsedPercent => self.context_used_percent = enabled,
            FooterSegment::ContextRemainingPercent => self.context_remaining_percent = enabled,
            FooterSegment::ContextUsedTokens => self.context_used_tokens = enabled,
            FooterSegment::ContextRemainingTokens => self.context_remaining_tokens = enabled,
            FooterSegment::ContextWindowTokens => self.context_window_tokens = enabled,
            FooterSegment::ApprovalMode => self.approval_mode = enabled,
            FooterSegment::Skillset => self.skillset = enabled,
            FooterSegment::NoriVersion => self.nori_version = enabled,
            FooterSegment::TokenUsage => self.token_usage = enabled,
            FooterSegment::ModeIndicator => self.mode_indicator = enabled,
            FooterSegment::CloudSession => self.cloud_session = enabled,
            FooterSegment::ComposerHints => self.composer_hints = enabled,
        }
    }

    /// Return all (segment, enabled) pairs in default order.
    pub fn all_settings(&self) -> Vec<(FooterSegment, bool)> {
        FooterSegment::all_variants()
            .iter()
            .map(|s| (*s, self.is_enabled(*s)))
            .collect()
    }
}

/// A footer layout entry: either one built-in segment or one custom format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FooterLayoutItem {
    Builtin(FooterSegment),
    Custom(FooterFormat),
}

impl From<FooterSegment> for FooterLayoutItem {
    fn from(segment: FooterSegment) -> Self {
        Self::Builtin(segment)
    }
}

impl<'de> Deserialize<'de> for FooterLayoutItem {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct CustomFooterFormat {
            format: String,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum FooterLayoutItemToml {
            Builtin(String),
            Custom(CustomFooterFormat),
        }

        match FooterLayoutItemToml::deserialize(deserializer)? {
            FooterLayoutItemToml::Builtin(key) => FooterSegment::from_toml_key(&key)
                .map(Self::Builtin)
                .ok_or_else(|| serde::de::Error::custom(format!("unknown footer segment `{key}`"))),
            FooterLayoutItemToml::Custom(custom) => FooterFormat::parse(&custom.format)
                .map(Self::Custom)
                .map_err(serde::de::Error::custom),
        }
    }
}

/// A validated custom footer format, compiled when configuration is loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FooterFormat {
    parts: Vec<FooterFormatPart>,
}

impl FooterFormat {
    fn parse(format: &str) -> Result<Self, String> {
        let mut chars = format.chars().peekable();
        let mut parts = Vec::new();
        let mut text = String::new();

        while let Some(ch) = chars.next() {
            match ch {
                '{' if chars.peek() == Some(&'{') => {
                    chars.next();
                    text.push('{');
                }
                '}' if chars.peek() == Some(&'}') => {
                    chars.next();
                    text.push('}');
                }
                '{' => {
                    if !text.is_empty() {
                        parts.push(FooterFormatPart::Text(std::mem::take(&mut text)));
                    }

                    let mut placeholder = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some('{') => {
                                return Err(format!(
                                    "invalid footer format `{format}`: nested `{{` in placeholder"
                                ));
                            }
                            Some(ch) => placeholder.push(ch),
                            None => {
                                return Err(format!(
                                    "invalid footer format `{format}`: missing closing `}}`"
                                ));
                            }
                        }
                    }

                    let Some(segment) = FooterSegment::from_toml_key(&placeholder) else {
                        return Err(format!(
                            "unknown footer segment placeholder `{placeholder}` in `{format}`"
                        ));
                    };
                    parts.push(FooterFormatPart::Segment(segment));
                }
                '}' => {
                    return Err(format!(
                        "invalid footer format `{format}`: unmatched closing `}}`"
                    ));
                }
                _ => text.push(ch),
            }
        }

        if !text.is_empty() {
            parts.push(FooterFormatPart::Text(text));
        }

        Ok(Self { parts })
    }

    pub fn parts(&self) -> &[FooterFormatPart] {
        &self.parts
    }
}

/// One compiled piece of a custom footer format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FooterFormatPart {
    Text(String),
    Segment(FooterSegment),
}

/// TOML-deserializable footer segment placement settings.
///
/// Each field replaces that placement when present. Listed segments are moved
/// out of other default placements so a partial override like
/// `textarea_top_right = ["mode_indicator"]` moves the mode indicator instead
/// of duplicating it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FooterLayoutConfigToml {
    pub footer_left: Option<Vec<FooterLayoutItem>>,
    pub footer_right: Option<Vec<FooterLayoutItem>>,
    pub textarea_top_left: Option<Vec<FooterLayoutItem>>,
    pub textarea_top_right: Option<Vec<FooterLayoutItem>>,
    pub textarea_bottom_left: Option<Vec<FooterLayoutItem>>,
    pub textarea_bottom_right: Option<Vec<FooterLayoutItem>>,
}

/// Resolved footer segment placement configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FooterLayoutConfig {
    pub footer_left: Vec<FooterLayoutItem>,
    pub footer_right: Vec<FooterLayoutItem>,
    pub textarea_top_left: Vec<FooterLayoutItem>,
    pub textarea_top_right: Vec<FooterLayoutItem>,
    pub textarea_bottom_left: Vec<FooterLayoutItem>,
    pub textarea_bottom_right: Vec<FooterLayoutItem>,
}

impl Default for FooterLayoutConfig {
    fn default() -> Self {
        Self {
            // The composer's key hints lead the row, directly under the
            // prompt. Otherwise only self-hiding state lands on the left by
            // default: `CloudSession` renders when attached to a cloud session and
            // `VimMode` when vim mode is on, so an ordinary local shell leaves
            // this group empty. The remaining entries are all disabled in
            // `FooterSegmentConfig::default`; they stay listed so that turning
            // one on through `[tui.footer_segments]` alone still has somewhere
            // to render, without the user also writing a `[tui.footer_layout]`.
            footer_left: vec![
                FooterSegment::ComposerHints.into(),
                FooterSegment::CloudSession.into(),
                FooterSegment::PromptSummary.into(),
                FooterSegment::SessionTitle.into(),
                FooterSegment::VimMode.into(),
                FooterSegment::GitStats.into(),
                FooterSegment::ContextUsedPercent.into(),
                FooterSegment::ContextRemainingPercent.into(),
                FooterSegment::ContextUsedTokens.into(),
                FooterSegment::ContextRemainingTokens.into(),
                FooterSegment::ContextWindowTokens.into(),
                FooterSegment::ApprovalMode.into(),
                FooterSegment::Skillset.into(),
                FooterSegment::NoriVersion.into(),
                FooterSegment::TokenUsage.into(),
            ],
            // Location and headroom, right-aligned under the prompt.
            footer_right: vec![
                FooterSegment::GitBranch.into(),
                FooterSegment::WorktreeName.into(),
                FooterSegment::Context.into(),
            ],
            textarea_top_left: Vec::new(),
            // The agent mode sits on the textarea's top-right corner, above
            // the prompt, so it reads as a property of what you are about to
            // send rather than another metadata chip.
            textarea_top_right: vec![FooterSegment::ModeIndicator.into()],
            textarea_bottom_left: Vec::new(),
            textarea_bottom_right: Vec::new(),
        }
    }
}

impl FooterLayoutConfig {
    pub fn from_toml(toml: &FooterLayoutConfigToml) -> Self {
        let mut config = Self::default();

        if let Some(segments) = &toml.footer_left {
            config.remove_segments(segments);
            config.footer_left = segments.clone();
        }
        if let Some(segments) = &toml.footer_right {
            config.remove_segments(segments);
            config.footer_right = segments.clone();
        }
        if let Some(segments) = &toml.textarea_top_left {
            config.remove_segments(segments);
            config.textarea_top_left = segments.clone();
        }
        if let Some(segments) = &toml.textarea_top_right {
            config.remove_segments(segments);
            config.textarea_top_right = segments.clone();
        }
        if let Some(segments) = &toml.textarea_bottom_left {
            config.remove_segments(segments);
            config.textarea_bottom_left = segments.clone();
        }
        if let Some(segments) = &toml.textarea_bottom_right {
            config.remove_segments(segments);
            config.textarea_bottom_right = segments.clone();
        }

        config
    }

    fn remove_segments(&mut self, segments: &[FooterLayoutItem]) {
        self.footer_left
            .retain(|segment| !segments.contains(segment));
        self.footer_right
            .retain(|segment| !segments.contains(segment));
        self.textarea_top_left
            .retain(|segment| !segments.contains(segment));
        self.textarea_top_right
            .retain(|segment| !segments.contains(segment));
        self.textarea_bottom_left
            .retain(|segment| !segments.contains(segment));
        self.textarea_bottom_right
            .retain(|segment| !segments.contains(segment));
    }
}

/// TUI-specific settings (TOML)
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TuiConfigToml {
    /// Enable animations (shimmer effects, spinners)
    pub animations: Option<bool>,

    /// Rebuild inline transcript scrollback when the terminal width changes.
    pub resize_reflow: Option<bool>,

    /// Terminal notification preference (OSC 9 escape sequences)
    pub terminal_notifications: Option<TerminalNotifications>,

    /// OS-level desktop notification preference (notify-rust)
    pub os_notifications: Option<OsNotifications>,

    /// Stack footer segments vertically in the status footer.
    pub vertical_footer: Option<bool>,

    /// How long after idle before sending a notification.
    pub notify_after_idle: Option<NotifyAfterIdle>,

    /// Vim mode and Enter key behavior. Accepts `true`/`false` for backwards
    /// compatibility or one of `"newline"`, `"submit"`, `"off"`.
    pub vim_mode: Option<VimEnterBehavior>,

    /// Configurable hotkey bindings.
    #[serde(default)]
    pub hotkeys: HotkeyConfigToml,

    /// Footer segment visibility settings.
    #[serde(default)]
    pub footer_segments: FooterSegmentConfigToml,

    /// Footer segment placement settings.
    #[serde(default)]
    pub footer_layout: FooterLayoutConfigToml,

    /// Timeout for custom prompt script execution.
    pub script_timeout: Option<ScriptTimeout>,

    /// Number of times to re-run the first prompt in fresh sessions.
    /// `None` or absent means disabled.
    pub loop_count: Option<i32>,

    /// Most sessions that may run at once.
    pub max_sessions: Option<i32>,

    /// Automatically create a git worktree at session start.
    pub auto_worktree: Option<AutoWorktree>,

    /// Enable per-session skillset isolation.
    pub skillset_per_session: Option<bool>,

    /// Terminal file manager for the `/browse` command.
    pub file_manager: Option<FileManager>,

    /// How tool calls render inline (the transcript view is always full).
    pub tool_output: Option<ToolOutput>,

    /// Most lines of command output and generic tool text shown inline.
    /// Head and tail stay; 0 or less shows everything.
    pub tool_output_max_lines: Option<i32>,

    /// Pin plan updates to a drawer in the viewport instead of history cells.
    pub pinned_plan_drawer: Option<bool>,

    /// Show agent thought text as its own history block. When `false`,
    /// thoughts appear only in the working indicator.
    pub thoughts_in_history: Option<bool>,

    /// Report the foreground session's status (idle, working, blocked, done,
    /// error) to the terminal with OSC 7501. On by default; terminals without
    /// support ignore the sequence. Set to `false` to stop the reports.
    pub program_status: Option<bool>,

    /// Put the real approval title in blocked reports instead of the generic
    /// "Approval needed". Titles can contain command text, and terminals may
    /// show them in tab tooltips and desktop notifications.
    pub program_status_approval_titles: Option<bool>,

    /// Show rotating custom messages while the agent is working.
    pub custom_working_messages: Option<bool>,

    /// User-supplied list of working messages. When non-empty and
    /// `custom_working_messages` is enabled, the TUI samples from this list
    /// instead of the builtin whimsical messages.
    pub custom_working_message_list: Option<Vec<String>>,

    /// Show Nori branding on the welcome and goodbye cards. Defaults to `true`.
    pub branding: Option<bool>,

    /// Text shown above the prompt while any agent starts, in place of
    /// `Preparing {name}…`. An agent's own `loading_message` beats it.
    pub loading_message: Option<String>,
}

/// Resolved TUI configuration
#[derive(Debug, Clone)]
pub struct TuiConfig {
    /// Enable animations (shimmer effects, spinners)
    pub animations: bool,

    /// Rebuild inline transcript scrollback when the terminal width changes.
    pub resize_reflow: bool,

    /// Terminal notification preference (OSC 9 escape sequences)
    pub terminal_notifications: TerminalNotifications,

    /// OS-level desktop notification preference (notify-rust)
    pub os_notifications: OsNotifications,

    /// Stack footer segments vertically in the status footer.
    pub vertical_footer: bool,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            animations: true,
            resize_reflow: true,
            terminal_notifications: TerminalNotifications::Enabled,
            os_notifications: OsNotifications::Enabled,
            vertical_footer: false,
        }
    }
}

/// How tool calls render inline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolOutput {
    /// One line per tool call: status dot, command summary, last output line.
    Compact,
    /// Every command in full with its output.
    #[default]
    Full,
}

/// Supported terminal file managers for the `/browse` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileManager {
    /// vifm — chooser flag: `--choose-files <path>`
    Vifm,
    /// ranger — chooser flag: `--choosefile=<path>`
    Ranger,
    /// lf — chooser flag: `-selection-path <path>`
    Lf,
    /// nnn — chooser flag: `-p <path>`
    Nnn,
}

impl FileManager {
    /// Returns the binary name to invoke.
    pub fn command_name(self) -> &'static str {
        match self {
            Self::Vifm => "vifm",
            Self::Ranger => "ranger",
            Self::Lf => "lf",
            Self::Nnn => "nnn",
        }
    }

    /// Returns CLI arguments that put the file manager into chooser mode,
    /// writing the selected file path(s) to `output_path`.
    pub fn chooser_args(self, output_path: &std::path::Path) -> Vec<String> {
        let path = output_path.display().to_string();
        match self {
            Self::Vifm => vec!["--choose-files".to_string(), path],
            Self::Ranger => vec![format!("--choosefile={path}")],
            Self::Lf => vec!["-selection-path".to_string(), path],
            Self::Nnn => vec!["-p".to_string(), path],
        }
    }

    /// Human-friendly name shown in the config picker.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Vifm => "vifm",
            Self::Ranger => "ranger",
            Self::Lf => "lf",
            Self::Nnn => "nnn",
        }
    }
}

impl fmt::Display for FileManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

/// CLI overrides for config values
#[derive(Debug, Clone, Default)]
pub struct NoriConfigOverrides {
    /// Override the agent selection
    pub agent: Option<String>,

    /// Override sandbox mode
    pub sandbox_mode: Option<SandboxMode>,

    /// Override approval policy
    pub approval_policy: Option<AskForApproval>,

    /// Override current working directory
    pub cwd: Option<PathBuf>,

    /// Additional directories writable under the workspace-write sandbox.
    pub additional_writable_roots: Vec<PathBuf>,

    /// Dotted-path TOML overrides from `-c key=value` flags.
    pub raw_overrides: Vec<(String, toml::Value)>,
}

/// Settings saved for one project in `[projects."<path>"]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ProjectConfig {
    pub trust_level: Option<TrustLevel>,
    /// Approval policy for this project; beats the top-level `approval_policy`.
    pub approval_policy: Option<AskForApproval>,
    /// Inline tool output for this project; beats `[tui] tool_output`.
    pub tool_output: Option<ToolOutput>,
    /// Inline line cap for this project; beats `[tui] tool_output_max_lines`.
    pub tool_output_max_lines: Option<i32>,
}

/// Sessions allowed at once when `[tui] max_sessions` is not set.
pub const DEFAULT_MAX_SESSIONS: i32 = 8;

/// Clients a background host serves at once when `[host] max_clients` is
/// not set.
pub const DEFAULT_MAX_CLIENTS: i32 = 16;

/// Resolved configuration with defaults applied
#[derive(Debug, Clone)]
pub struct NoriConfig {
    pub host: HostConfig,
    /// The ACP agent to use (e.g., "claude-code", "codex", "gemini")
    /// Persisted to track user's agent preference across sessions
    pub agent: String,

    /// The active ACP agent slug (CLI override > persisted agent)
    pub active_agent: String,

    /// Sandbox mode for command execution
    pub sandbox_mode: SandboxMode,

    /// Resolved sandbox policy for command execution.
    pub sandbox_policy: SandboxPolicy,

    /// Approval policy for commands
    pub approval_policy: AskForApproval,

    /// Whether approval or sandbox policy was explicitly configured.
    pub has_explicit_approval_or_sandbox_policy: bool,

    /// Whether workspace-write was downgraded because Windows sandboxing is unavailable.
    pub forced_auto_mode_downgraded_on_windows: bool,

    /// Whether the experimental Windows sandbox is enabled in user config.
    pub windows_sandbox_enabled: bool,
    /// Skillset picker and footer use skillsets v2 (`[features] skillsets_v2`).
    pub skillsets_v2: bool,

    /// Environment inherited by sandboxed commands.
    pub shell_environment_policy: ShellEnvironmentPolicy,

    /// Trust settings for the active working directory.
    pub active_project: ProjectConfig,

    /// User acknowledgement state for safety notices.
    pub notices: Notice,

    /// Whether to check for Nori updates at startup.
    pub check_for_update_on_startup: bool,

    /// Disable burst-paste detection in the prompt composer.
    pub disable_paste_burst: bool,

    /// History persistence policy
    pub history_persistence: HistoryPersistence,

    /// Which Chrome profile the `/browser` command launches against.
    pub browser_profile: BrowserProfileMode,

    /// External notifier command and arguments.
    pub notify: Option<Vec<String>>,

    /// ACP wire proxy logging settings.
    pub acp_proxy: AcpProxyConfig,

    /// Enable TUI animations
    pub animations: bool,

    /// Rebuild inline transcript scrollback when the terminal width changes.
    pub resize_reflow: bool,

    /// Terminal notification preference (OSC 9 escape sequences)
    pub terminal_notifications: TerminalNotifications,

    /// OS-level desktop notification preference (notify-rust)
    pub os_notifications: OsNotifications,

    /// Stack footer segments vertically in the status footer.
    pub vertical_footer: bool,

    /// How long after idle before sending a notification.
    pub notify_after_idle: NotifyAfterIdle,

    /// Vim mode and Enter key behavior.
    pub vim_mode: VimEnterBehavior,

    /// Configurable hotkey bindings.
    pub hotkeys: HotkeyConfig,

    /// Timeout for custom prompt script execution.
    pub script_timeout: ScriptTimeout,

    /// Number of times to re-run the first prompt in fresh sessions.
    /// `None` means disabled (default).
    pub loop_count: Option<i32>,

    /// Most sessions that may run at once.
    pub max_sessions: i32,

    /// Automatically create a git worktree at session start.
    pub auto_worktree: AutoWorktree,

    /// Enable per-session skillset isolation.
    pub skillset_per_session: bool,

    /// Terminal file manager for the `/browse` command.
    /// `None` means not configured.
    pub file_manager: Option<FileManager>,

    /// How tool calls render inline (the transcript view is always full).
    pub tool_output: ToolOutput,

    /// `tool_output` came from a `-c` override, which applies to this run only.
    pub tool_output_from_command_line: bool,

    /// Most lines of command and generic tool text shown inline; `None` shows all.
    pub tool_output_max_lines: Option<i32>,

    /// Pin plan updates to a drawer in the viewport instead of history cells.
    pub pinned_plan_drawer: bool,

    /// Show agent thought text as its own history block. When `false`,
    /// thoughts appear only in the working indicator.
    pub thoughts_in_history: bool,

    /// Report the foreground session's status to the terminal (OSC 7501).
    pub program_status: bool,

    /// Blocked reports carry the approval title instead of "Approval needed".
    pub program_status_approval_titles: bool,

    /// Show rotating custom messages while the agent is working.
    pub custom_working_messages: bool,

    /// Optional user-supplied list of working messages. When non-empty and
    /// `custom_working_messages` is `true`, the TUI samples from this list
    /// instead of the builtin whimsical messages.
    pub custom_working_message_list: Vec<String>,

    /// Show Nori branding on the welcome and goodbye cards.
    pub branding: bool,

    /// `[tui] loading_message`; read through [`NoriConfig::loading_message_for`].
    pub loading_message: Option<String>,

    /// Footer segment visibility configuration.
    pub footer_segment_config: FooterSegmentConfig,

    /// Footer segment placement configuration.
    pub footer_layout_config: FooterLayoutConfig,

    /// Nori home directory (~/.nori/cli)
    pub nori_home: PathBuf,

    /// Current working directory
    pub cwd: PathBuf,

    /// MCP server configurations
    pub mcp_servers: HashMap<String, McpServerConfig>,

    /// Scripts to run when a session starts.
    pub session_start_hooks: Vec<PathBuf>,

    /// Scripts to run when a session ends.
    pub session_end_hooks: Vec<PathBuf>,

    /// Scripts to run before a user prompt is sent to the agent.
    pub pre_user_prompt_hooks: Vec<PathBuf>,

    /// Scripts to run after a user prompt is sent to the agent.
    pub post_user_prompt_hooks: Vec<PathBuf>,

    /// Scripts to run when a turn first sees a tool call. The agent may already be running it.
    pub pre_tool_call_hooks: Vec<PathBuf>,

    /// Scripts to run when a tool call completes, fails, or is cancelled.
    pub post_tool_call_hooks: Vec<PathBuf>,

    /// Scripts to run when the agent's answer starts streaming.
    pub pre_agent_response_hooks: Vec<PathBuf>,

    /// Scripts to run after the agent finishes its response.
    pub post_agent_response_hooks: Vec<PathBuf>,

    /// Async (fire-and-forget) scripts to run when a session starts.
    pub async_session_start_hooks: Vec<PathBuf>,

    /// Async (fire-and-forget) scripts to run when a session ends.
    pub async_session_end_hooks: Vec<PathBuf>,

    /// Async (fire-and-forget) scripts to run before a user prompt is sent.
    pub async_pre_user_prompt_hooks: Vec<PathBuf>,

    /// Async (fire-and-forget) scripts to run after a user prompt is sent.
    pub async_post_user_prompt_hooks: Vec<PathBuf>,

    /// Async (fire-and-forget) scripts to run when a turn first sees a tool call.
    pub async_pre_tool_call_hooks: Vec<PathBuf>,

    /// Async (fire-and-forget) scripts to run when a tool call completes, fails, or is cancelled.
    pub async_post_tool_call_hooks: Vec<PathBuf>,

    /// Async (fire-and-forget) scripts to run when the agent's answer starts streaming.
    pub async_pre_agent_response_hooks: Vec<PathBuf>,

    /// Async (fire-and-forget) scripts to run after the agent finishes its response.
    pub async_post_agent_response_hooks: Vec<PathBuf>,

    /// Default model overrides per agent (e.g., "claude-code" -> "haiku")
    pub default_models: HashMap<String, String>,

    /// Per-agent `[auth.<agent>]` preferences, keyed by agent slug.
    pub auth: HashMap<String, crate::AgentAuthPreference>,

    /// Named API connections available to a provider picker.
    pub token_providers: Vec<crate::token_providers::TokenProvider>,

    /// Validated API routes by canonical agent slug. Credentials are resolved at spawn.
    pub agent_token_providers: HashMap<String, crate::token_providers::TokenProvider>,

    /// Agent keys explicitly set with `-c default_models.<agent>`, latest first.
    pub default_model_override_keys: Vec<String>,

    /// Custom agent definitions from config
    pub agents: Vec<AgentConfigToml>,

    /// Launch overrides for ACP adapters, keyed by agent slug
    pub acp_adapters: HashMap<String, AcpAdapterToml>,

    /// Which agents the agent picker lists
    pub agent_picker: AgentPickerToml,

    /// Cloud broker URL from config (e.g., "https://nori-broker.myorg.fly.dev")
    pub cloud_broker_url: Option<String>,
}

impl Default for NoriConfig {
    fn default() -> Self {
        Self {
            agent: DEFAULT_AGENT.to_string(),
            active_agent: DEFAULT_AGENT.to_string(),
            sandbox_mode: SandboxMode::WorkspaceWrite,
            sandbox_policy: SandboxPolicy::new_workspace_write_policy(),
            approval_policy: AskForApproval::OnRequest,
            has_explicit_approval_or_sandbox_policy: false,
            forced_auto_mode_downgraded_on_windows: false,
            windows_sandbox_enabled: false,
            skillsets_v2: false,
            shell_environment_policy: ShellEnvironmentPolicy::default(),
            active_project: ProjectConfig::default(),
            notices: Notice::default(),
            check_for_update_on_startup: true,
            disable_paste_burst: false,
            history_persistence: HistoryPersistence::default(),
            browser_profile: BrowserProfileMode::default(),
            notify: None,
            acp_proxy: AcpProxyConfig {
                enabled: false,
                log_dir: PathBuf::from(".nori/cli/acp-wire"),
            },
            animations: true,
            resize_reflow: true,
            terminal_notifications: TerminalNotifications::Enabled,
            os_notifications: OsNotifications::Enabled,
            vertical_footer: false,
            notify_after_idle: NotifyAfterIdle::default(),
            vim_mode: VimEnterBehavior::Off,
            hotkeys: HotkeyConfig::default(),
            script_timeout: ScriptTimeout::default(),
            loop_count: None,
            max_sessions: DEFAULT_MAX_SESSIONS,
            host: HostConfig::default(),
            auto_worktree: AutoWorktree::Off,
            skillset_per_session: false,
            file_manager: None,
            pinned_plan_drawer: false,
            thoughts_in_history: true,
            program_status: true,
            program_status_approval_titles: false,
            tool_output: ToolOutput::default(),
            tool_output_from_command_line: false,
            tool_output_max_lines: None,
            custom_working_messages: true,
            custom_working_message_list: Vec::new(),
            branding: true,
            loading_message: None,
            footer_segment_config: FooterSegmentConfig::default(),
            footer_layout_config: FooterLayoutConfig::default(),
            nori_home: PathBuf::from(".nori/cli"),
            cwd: std::env::current_dir().unwrap_or_default(),
            mcp_servers: HashMap::new(),
            session_start_hooks: Vec::new(),
            session_end_hooks: Vec::new(),
            pre_user_prompt_hooks: Vec::new(),
            post_user_prompt_hooks: Vec::new(),
            pre_tool_call_hooks: Vec::new(),
            post_tool_call_hooks: Vec::new(),
            pre_agent_response_hooks: Vec::new(),
            post_agent_response_hooks: Vec::new(),
            async_session_start_hooks: Vec::new(),
            async_session_end_hooks: Vec::new(),
            async_pre_user_prompt_hooks: Vec::new(),
            async_post_user_prompt_hooks: Vec::new(),
            async_pre_tool_call_hooks: Vec::new(),
            async_post_tool_call_hooks: Vec::new(),
            async_pre_agent_response_hooks: Vec::new(),
            async_post_agent_response_hooks: Vec::new(),
            default_models: HashMap::new(),
            agent_token_providers: HashMap::new(),
            auth: HashMap::new(),
            token_providers: Vec::new(),
            default_model_override_keys: Vec::new(),
            agents: Vec::new(),
            acp_adapters: HashMap::new(),
            agent_picker: AgentPickerToml::default(),
            cloud_broker_url: None,
        }
    }
}

impl NoriConfig {
    /// The text shown while `agent_slug` starts: the agent's own
    /// `loading_message`, else `[tui] loading_message`. Empty values fall
    /// through; `None` means the default `Preparing {name}…`.
    pub fn loading_message_for(&self, agent_slug: &str) -> Option<String> {
        self.agents
            .iter()
            .find(|agent| agent.slug == agent_slug)
            .and_then(|agent| agent.loading_message.as_deref())
            .into_iter()
            .chain(self.loading_message.as_deref())
            .find(|message| !message.is_empty())
            .map(str::to_owned)
    }

    /// Downgrade workspace-write when the Windows sandbox is unavailable.
    pub fn apply_windows_sandbox_availability(&mut self, sandbox_available: bool) {
        let needs_downgrade = !sandbox_available
            && matches!(self.sandbox_policy, SandboxPolicy::WorkspaceWrite { .. });
        self.forced_auto_mode_downgraded_on_windows = needs_downgrade;
        if needs_downgrade {
            self.sandbox_policy = SandboxPolicy::new_read_only_policy();
        }
    }
}

// ============================================================================
// Session Hooks Configuration
// ============================================================================

/// TOML-deserializable hooks configuration.
///
/// Scripts are executed sequentially at session lifecycle boundaries.
/// Each entry is a path to a script file. The interpreter is determined
/// by file extension: `.sh` → bash, `.py` → python3, `.js` → node.
/// Files with no recognized extension are executed directly.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HooksConfigToml {
    /// Scripts to run when a session starts.
    #[serde(default)]
    pub session_start: Option<Vec<String>>,

    /// Scripts to run when a session ends.
    #[serde(default)]
    pub session_end: Option<Vec<String>>,

    /// Scripts to run before a user prompt is sent to the agent.
    #[serde(default)]
    pub pre_user_prompt: Option<Vec<String>>,

    /// Scripts to run after a user prompt is sent to the agent.
    #[serde(default)]
    pub post_user_prompt: Option<Vec<String>>,

    /// Scripts to run when a turn first sees a tool call. The agent may already be running it.
    #[serde(default)]
    pub pre_tool_call: Option<Vec<String>>,

    /// Scripts to run when a tool call completes, fails, or is cancelled.
    #[serde(default)]
    pub post_tool_call: Option<Vec<String>>,

    /// Scripts to run when the agent's answer starts streaming.
    #[serde(default)]
    pub pre_agent_response: Option<Vec<String>>,

    /// Scripts to run after the agent finishes its response.
    #[serde(default)]
    pub post_agent_response: Option<Vec<String>>,

    /// Async (fire-and-forget) scripts to run when a session starts.
    #[serde(default)]
    pub async_session_start: Option<Vec<String>>,

    /// Async (fire-and-forget) scripts to run when a session ends.
    #[serde(default)]
    pub async_session_end: Option<Vec<String>>,

    /// Async (fire-and-forget) scripts to run before a user prompt is sent.
    #[serde(default)]
    pub async_pre_user_prompt: Option<Vec<String>>,

    /// Async (fire-and-forget) scripts to run after a user prompt is sent.
    #[serde(default)]
    pub async_post_user_prompt: Option<Vec<String>>,

    /// Async (fire-and-forget) scripts to run when a turn first sees a tool call.
    #[serde(default)]
    pub async_pre_tool_call: Option<Vec<String>>,

    /// Async (fire-and-forget) scripts to run when a tool call completes, fails, or is cancelled.
    #[serde(default)]
    pub async_post_tool_call: Option<Vec<String>>,

    /// Async (fire-and-forget) scripts to run when the agent's answer starts streaming.
    #[serde(default)]
    pub async_pre_agent_response: Option<Vec<String>>,

    /// Async (fire-and-forget) scripts to run after the agent finishes its response.
    #[serde(default)]
    pub async_post_agent_response: Option<Vec<String>>,
}

/// Expand a leading `~` to the user's home directory.
fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

/// Resolve a list of hook path strings into `PathBuf`s with tilde expansion.
pub fn resolve_hook_paths(paths: Option<Vec<String>>) -> Vec<PathBuf> {
    paths
        .unwrap_or_default()
        .into_iter()
        .map(|s| expand_tilde(&s))
        .collect()
}

#[cfg(test)]
mod tests;
