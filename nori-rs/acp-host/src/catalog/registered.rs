//! Catalog agents as entries of the agent registry (`crate::registry`).

use std::sync::Arc;

use anyhow::Result;

use super::CatalogAgent;
use super::CatalogLaunch;
use super::Host;
use crate::registry::AcpAgentConfig;
use crate::registry::AcpProviderInfo;
use crate::registry::AgentKind;
use crate::registry::ModelInjection;
use crate::registry::RegisteredAgent;

/// Every catalog agent Nori can launch.
pub(crate) fn agents() -> Vec<Arc<CatalogAgent>> {
    static FEATURED: std::sync::LazyLock<Vec<Arc<CatalogAgent>>> =
        std::sync::LazyLock::new(|| super::featured().iter().cloned().map(Arc::new).collect());
    FEATURED.clone()
}

/// The catalog ID behind another name of the same agent.
pub(crate) fn id_of_alias(name: &str) -> Option<&'static str> {
    match name {
        "unreal-agent-acp" => Some("unreal-agent"),
        _ => None,
    }
}

pub(crate) fn registered(entry: Arc<CatalogAgent>) -> RegisteredAgent {
    RegisteredAgent {
        name: entry.name.clone(),
        slug: entry.id.clone(),
        kind: None,
        distribution: None,
        context_window_size: None,
        auth_hint: None,
        transcript_base_dir: None,
        model_injection: ModelInjection::None,
        catalog: Some(entry),
    }
}

/// How to start `entry` on this machine. With `has_command_override` the
/// caller replaces the command, so not finding one is not an error.
pub(crate) fn agent_config(
    entry: &CatalogAgent,
    pin: Option<&str>,
    has_command_override: bool,
) -> Result<AcpAgentConfig> {
    let CatalogLaunch {
        command,
        args,
        env,
        install_hint,
        auth_hint,
        download_notice,
        install,
    } = match super::launch(entry, pin, &Host::current()?) {
        Err(_) if has_command_override => CatalogLaunch {
            command: String::new(),
            args: Vec::new(),
            env: Default::default(),
            install_hint: String::new(),
            auth_hint: String::new(),
            download_notice: None,
            install: None,
        },
        launch => launch?,
    };
    Ok(AcpAgentConfig {
        owned_runtime: None,
        launch: Default::default(),
        token_provider: None,
        agent: AgentKind::ClaudeCode, // Placeholder, as for custom agents.
        builtin_kind: None,
        provider_slug: entry.id.clone(),
        command,
        args,
        // The user's own environment wins over the entry's defaults.
        env: env
            .into_iter()
            .filter(|(name, _)| std::env::var_os(name).is_none())
            .collect(),
        provider_info: AcpProviderInfo {
            name: format!("{} ACP", entry.name),
            ..Default::default()
        },
        auth_hint,
        display_name: entry.name.clone(),
        install_hint,
        model_injection: ModelInjection::None,
        download_notice,
        install,
    })
}
