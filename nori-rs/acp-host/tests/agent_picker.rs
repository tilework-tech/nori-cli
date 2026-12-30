//! What `[agent_picker]` changes, and what it must never change. The registry
//! copy is synthetic.
#![allow(clippy::expect_used)]

use nori_acp_host::agent_picker::AgentListing;
use nori_acp_host::agent_picker::AgentOrigin;
use nori_acp_host::agent_picker::agent_listings;
use nori_acp_host::agent_picker::selection_of;
use nori_acp_host::agent_picker::set_agent_picker;
use nori_acp_host::registry::get_agent_config;
use nori_acp_host::registry::initialize_registry;
use nori_acp_host::registry::list_available_agents;
use nori_acp_host::registry::list_picker_agents;
use nori_config::AgentPickerToml;
use pretty_assertions::assert_eq;
use serde_json::json;
use serial_test::serial;
use tempfile::TempDir;

/// Run `body` in a home whose registry copy lists Birch, Zelkova and Gemini
/// CLI, with one custom agent, Lab.
fn with_registry(selection: AgentPickerToml, body: impl FnOnce()) {
    let home = TempDir::new().expect("home");
    let entry = |id: &str, name: &str| {
        json!({
            "id": id, "name": name, "version": "1.0.0", "description": format!("{name} agent"),
            "distribution": {"npx": {"package": format!("{id}@1.0.0")}},
        })
    };
    let folder = home.path().join("acp-agents");
    std::fs::create_dir(&folder).expect("folder");
    std::fs::write(
        folder.join("registry.json"),
        json!({"fetched_at": 1_798_500_000, "agents": [
            entry("zelkova", "Zelkova"), entry("birch", "Birch"), entry("gemini", "Gemini CLI"),
        ]})
        .to_string(),
    )
    .expect("registry copy");
    let previous = std::env::var_os("NORI_HOME");
    // SAFETY: every test in this binary is #[serial], so no other thread reads
    // the environment while it changes.
    unsafe { std::env::set_var("NORI_HOME", home.path()) };
    initialize_registry(vec![
        toml::from_str(
            "name = 'Lab'\nslug = 'lab'\ndistribution = { local = { command = '/opt/lab' } }",
        )
        .expect("custom agent"),
    ])
    .expect("registry");
    set_agent_picker(selection);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
    set_agent_picker(AgentPickerToml::default());
    initialize_registry(Vec::new()).expect("reset registry");
    unsafe {
        match previous {
            Some(previous) => std::env::set_var("NORI_HOME", previous),
            None => std::env::remove_var("NORI_HOME"),
        }
    }
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

/// The picker for a session on `current`, without the debug-only mock agents.
fn picker(current: &str) -> Vec<String> {
    list_picker_agents(current)
        .into_iter()
        .map(|agent| agent.agent_name)
        .filter(|name| !name.starts_with("mock-"))
        .collect()
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(ToString::to_string).collect()
}

const DEFAULT: &[&str] = &[
    "claude-code",
    "codex",
    "gemini",
    "grok-build",
    "opencode",
    "cursor",
    "hermes",
    "pi",
    "goose",
    "kimi-code",
    "mistral-vibe",
    "unreal-agent",
    "lab",
];

#[test]
#[serial]
fn by_default_the_picker_lists_built_in_featured_and_custom_agents() {
    with_registry(AgentPickerToml::default(), || {
        assert_eq!(picker("claude-code"), names(DEFAULT));
    });
}

#[test]
#[serial]
fn the_selection_adds_registry_agents_and_hides_any_agent() {
    let selection = AgentPickerToml {
        show: names(&["birch"]),
        // An alias, a featured agent and a custom agent.
        hide: names(&["agy", "goose", "lab"]),
    };
    with_registry(selection, || {
        let mut expected = names(DEFAULT);
        expected.retain(|name| !["gemini", "goose", "lab"].contains(&name.as_str()));
        let position = expected.len();
        expected.insert(position, "birch".into());
        assert_eq!(picker("claude-code"), expected);
    });
}

/// Hiding an agent must not strand the sessions that use it.
#[test]
#[serial]
fn a_hidden_agent_still_starts_and_stays_listed_for_its_own_session() {
    let selection = AgentPickerToml {
        show: Vec::new(),
        hide: names(&["lab"]),
    };
    with_registry(selection, || {
        assert!(!picker("codex").contains(&"lab".to_owned()));
        assert!(picker("lab").contains(&"lab".to_owned()));
        assert_eq!(get_agent_config("lab").expect("starts").command, "/opt/lab");
        assert!(
            list_available_agents()
                .iter()
                .any(|agent| agent.agent_name == "lab")
        );
    });
}

#[test]
#[serial]
fn the_checklist_lists_each_agent_once_with_registry_agents_by_name() {
    with_registry(AgentPickerToml::default(), || {
        let listings = agent_listings();
        let mut expected = names(DEFAULT);
        expected.extend(names(&["birch", "gemini-cli", "zelkova"]));
        assert_eq!(
            listings
                .iter()
                .map(|listing| listing.slug.clone())
                .collect::<Vec<_>>(),
            expected
        );
        let shown: Vec<bool> = listings.iter().map(|listing| listing.shown).collect();
        assert_eq!(shown, [vec![true; DEFAULT.len()], vec![false; 3]].concat());
        assert_eq!(
            listings
                .iter()
                .find(|listing| listing.slug == "birch")
                .map(|listing| (listing.origin, listing.version.as_deref())),
            Some((AgentOrigin::Registry, Some("1.0.0")))
        );
    });
}

#[test]
#[serial]
fn a_saved_selection_lists_exactly_what_was_checked_and_keeps_unknown_agents() {
    with_registry(AgentPickerToml::default(), || {
        let listings: Vec<AgentListing> = agent_listings();
        let current = AgentPickerToml {
            show: names(&["not-in-this-registry"]),
            hide: names(&["hermes"]),
        };
        let checked: Vec<String> = names(DEFAULT)
            .into_iter()
            .filter(|name| name != "pi")
            .chain(names(&["zelkova"]))
            .collect();

        let selection = selection_of(&listings, &checked, &current);

        assert_eq!(
            selection,
            AgentPickerToml {
                show: names(&["not-in-this-registry", "zelkova"]),
                hide: names(&["pi"]),
            }
        );
        set_agent_picker(selection);
        let mut listed = picker("claude-code");
        listed.sort();
        let mut checked = checked;
        checked.sort();
        assert_eq!(listed, checked);
    });
}

/// The registry copy can arrive between opening the checklist and saving it.
#[test]
#[serial]
fn an_agent_that_was_not_offered_keeps_its_place_in_the_selection() {
    with_registry(AgentPickerToml::default(), || {
        let offered: Vec<AgentListing> = agent_listings()
            .into_iter()
            .filter(|listing| listing.origin != AgentOrigin::Registry)
            .collect();
        let current = AgentPickerToml {
            show: names(&["birch"]),
            hide: Vec::new(),
        };

        assert_eq!(selection_of(&offered, &names(DEFAULT), &current), current);
    });
}
