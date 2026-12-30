//! Which agents pickers list, and the longer list the user chooses them from.
//!
//! The selection only shortens or extends what a picker shows. It never decides
//! what can run: a hidden agent still starts by its ID, and its sessions keep
//! running and can be resumed.

use std::collections::HashSet;
use std::sync::PoisonError;
use std::sync::RwLock;

use nori_config::AgentPickerToml;

use crate::registry::RegisteredAgent;

/// `[agent_picker]`, as last loaded or saved.
static SELECTION: RwLock<AgentPickerToml> = RwLock::new(AgentPickerToml {
    show: Vec::new(),
    hide: Vec::new(),
});

/// Use `selection` for every agent picker of this process from now on.
pub fn set_agent_picker(selection: AgentPickerToml) {
    *SELECTION.write().unwrap_or_else(PoisonError::into_inner) = selection;
}

/// The selection with its names resolved to agent IDs.
pub(crate) struct Selection {
    show: HashSet<String>,
    hide: HashSet<String>,
}

impl Selection {
    pub(crate) fn shows(&self, slug: &str, by_default: bool) -> bool {
        !self.hide.contains(slug) && (by_default || self.show.contains(slug))
    }
}

pub(crate) fn selection(resolve: impl Fn(&str) -> String) -> Selection {
    let selection = SELECTION.read().unwrap_or_else(PoisonError::into_inner);
    let resolved =
        |names: &[String]| -> HashSet<String> { names.iter().map(|name| resolve(name)).collect() };
    Selection {
        show: resolved(&selection.show),
        hide: resolved(&selection.hide),
    }
}

/// Built-in, featured and custom agents are listed unless hidden.
pub(crate) fn is_shown_by_default(agent: &RegisteredAgent) -> bool {
    agent
        .catalog
        .as_ref()
        .is_none_or(|entry| crate::catalog::is_featured(&entry.id))
}

/// Where Nori knows an agent from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentOrigin {
    /// Nori ships with it.
    Nori,
    /// An `[[agents]]` entry.
    Custom,
    /// The ACP agent registry.
    Registry,
}

/// One agent the user can put in the agent picker or take out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentListing {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub origin: AgentOrigin,
    /// The version a first start would download.
    pub version: Option<String>,
    /// In a word or two, what starting the agent takes on this machine.
    pub status: &'static str,
    /// Whether pickers list it now.
    pub shown: bool,
    pub shown_by_default: bool,
}

/// Every agent that can be put in the picker: Nori's own, the user's, then the
/// rest of the registry by name. Each agent is listed once.
pub fn agent_listings() -> Vec<AgentListing> {
    let shown: HashSet<String> = crate::registry::list_available_agents()
        .into_iter()
        .filter(|agent| agent.in_picker)
        .map(|agent| agent.agent_name)
        .collect();
    let host = crate::catalog::Host::current().ok();
    let mut listings: Vec<AgentListing> = crate::registry::get_registry()
        .into_iter()
        .map(|agent| {
            let shown_by_default = is_shown_by_default(&agent);
            let (origin, description, version) = match (&agent.kind, &agent.catalog) {
                (Some(kind), _) => (
                    AgentOrigin::Nori,
                    kind.provider().display_name().to_owned(),
                    None,
                ),
                (None, None) => (AgentOrigin::Custom, String::new(), None),
                (None, Some(entry)) => (
                    if shown_by_default {
                        AgentOrigin::Nori
                    } else {
                        AgentOrigin::Registry
                    },
                    entry.description.clone(),
                    Some(entry.version.clone()),
                ),
            };
            AgentListing {
                status: status(&agent, host.as_ref()),
                shown: shown.contains(&agent.slug),
                slug: agent.slug,
                name: agent.name,
                description,
                origin,
                version,
                shown_by_default,
            }
        })
        .collect();
    listings.sort_by_cached_key(|listing| match listing.origin {
        AgentOrigin::Nori => (0, String::new()),
        AgentOrigin::Custom => (1, String::new()),
        AgentOrigin::Registry => (2, listing.name.to_lowercase()),
    });
    listings
}

fn status(agent: &RegisteredAgent, host: Option<&crate::catalog::Host>) -> &'static str {
    let config = match (&agent.catalog, host) {
        // Most rows are catalog agents. Asking for each by its ID would look
        // through the whole registry every time.
        (Some(entry), Some(host)) if !crate::adapter_launch::is_overridden(&agent.slug) => {
            crate::catalog::agent_config_on(entry, None, false, host)
        }
        _ => crate::registry::get_agent_config(&agent.slug),
    };
    let Ok(config) = config else {
        return "not available";
    };
    let program = std::path::Path::new(&config.command)
        .file_stem()
        .and_then(std::ffi::OsStr::to_str);
    match program {
        Some("npx" | "bunx") => "npm",
        Some("uvx" | "pipx") => "PyPI",
        _ if config.install.is_some() => "download",
        _ if config.can_start() => "installed",
        _ => "not installed",
    }
}

/// The selection that makes pickers list exactly the `checked` agents of
/// `listings`. `current` keeps its say about agents that are not in `listings`,
/// such as one this machine's copy of the registry does not have.
pub fn selection_of(
    listings: &[AgentListing],
    checked: &[String],
    current: &AgentPickerToml,
) -> AgentPickerToml {
    let is_listed = |name: &String| {
        let slug = crate::registry::resolve_agent_slug(name);
        listings.iter().any(|listing| listing.slug == slug)
    };
    let unlisted = |names: &[String]| -> Vec<String> {
        names
            .iter()
            .filter(|name| !is_listed(name))
            .cloned()
            .collect()
    };
    let mut selection = AgentPickerToml {
        show: unlisted(&current.show),
        hide: unlisted(&current.hide),
    };
    for listing in listings {
        match (listing.shown_by_default, checked.contains(&listing.slug)) {
            (true, false) => selection.hide.push(listing.slug.clone()),
            (false, true) => selection.show.push(listing.slug.clone()),
            (true, true) | (false, false) => {}
        }
    }
    selection.show.sort();
    selection.hide.sort();
    selection
}

/// Read the registry again when `[agent_picker]` lists an agent this machine
/// has not heard of, for example after the configuration was copied here.
pub async fn fetch_unknown_picker_agents() {
    let known: HashSet<String> = crate::registry::list_available_agents()
        .into_iter()
        .map(|agent| agent.agent_name)
        .collect();
    let selection = selection(crate::registry::resolve_agent_slug);
    if !selection.show.is_subset(&known) {
        crate::catalog::refresh_before_launch(None).await;
    }
}
