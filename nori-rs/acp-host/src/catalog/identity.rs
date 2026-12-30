//! Which agent a registry entry is, in Nori's terms.
//!
//! Nori had IDs for some agents before the registry did, and one of them
//! means something else there: Nori's `gemini` is Antigravity.

use super::CatalogAgent;
use crate::registry::AgentKind;

/// What a registry ID stands for.
enum Identity {
    /// An agent Nori has its own launch code for.
    BuiltIn,
    /// A catalog agent, under this ID.
    Catalog(String),
}

fn identify(registry_id: &str) -> Identity {
    match registry_id {
        "gemini" => Identity::Catalog("gemini-cli".to_owned()),
        "unreal-agent-acp" => Identity::Catalog("unreal-agent".to_owned()),
        id if AgentKind::from_slug(id).is_some() => Identity::BuiltIn,
        id => Identity::Catalog(id.to_owned()),
    }
}

/// `entry` under Nori's ID, or `None` when Nori starts that agent itself.
pub(super) fn adopt(mut entry: CatalogAgent) -> Option<CatalogAgent> {
    match identify(&entry.id) {
        Identity::BuiltIn => None,
        Identity::Catalog(id) => {
            entry.id = id;
            Some(entry)
        }
    }
}

/// The catalog ID behind another name of the same agent.
pub(crate) fn id_of_alias(name: &str) -> Option<&'static str> {
    match name {
        "unreal-agent-acp" => Some("unreal-agent"),
        _ => None,
    }
}
