#![allow(clippy::expect_used)]

use nori_config::NoriConfig;
use nori_config::NoriConfigOverrides;
use pretty_assertions::assert_eq;
use tempfile::TempDir;

const GOOSE_AGENT: &str = r#"
[[agents]]
name = "Goose"
slug = "goose"
distribution = { local = { command = "goose", args = ["acp"] } }
"#;

fn load(contents: &str) -> NoriConfig {
    load_with(contents, Vec::new())
}

fn load_with(contents: &str, raw_overrides: Vec<(String, toml::Value)>) -> NoriConfig {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(&config_path, contents).expect("write config");
    NoriConfig::load_from_path_with_overrides(
        &config_path,
        NoriConfigOverrides {
            raw_overrides,
            ..NoriConfigOverrides::default()
        },
    )
    .expect("load config")
}

#[test]
fn branding_is_on_unless_turned_off() {
    assert!(load("").branding);
    assert!(!load("[tui]\nbranding = false\n").branding);
}

#[test]
fn branding_can_be_turned_off_for_one_launch() {
    let config = load_with(
        "",
        vec![("tui.branding".to_string(), toml::Value::Boolean(false))],
    );

    assert!(!config.branding);
}

#[test]
fn no_loading_message_is_configured_by_default() {
    let config = load(GOOSE_AGENT);

    assert_eq!(config.loading_message_for("goose"), None);
}

#[test]
fn the_global_loading_message_keeps_its_line_breaks() {
    let config = load(&format!(
        "[tui]\nloading_message = \"\"\"\nStarting Goose over ACP…\nFirst launch can take ~30s.\"\"\"\n{GOOSE_AGENT}"
    ));

    assert_eq!(
        config.loading_message_for("goose").as_deref(),
        Some("Starting Goose over ACP…\nFirst launch can take ~30s.")
    );
}

#[test]
fn an_agents_own_loading_message_beats_the_global_one() {
    let config = load(
        r#"
[tui]
loading_message = "Starting agent…"

[[agents]]
name = "Goose"
slug = "goose"
distribution = { local = { command = "goose", args = ["acp"] } }
loading_message = """
Starting Goose over ACP…
Extensions are loading."""
"#,
    );

    assert_eq!(
        config.loading_message_for("goose").as_deref(),
        Some("Starting Goose over ACP…\nExtensions are loading.")
    );
    assert_eq!(
        config.loading_message_for("claude-code").as_deref(),
        Some("Starting agent…")
    );
}

#[test]
fn a_one_launch_loading_message_beats_the_configured_one() {
    let config = load_with(
        "[tui]\nloading_message = \"From the file\"\n",
        vec![(
            "tui.loading_message".to_string(),
            toml::Value::String("From the flag\nSecond line".to_string()),
        )],
    );

    assert_eq!(
        config.loading_message_for("claude-code").as_deref(),
        Some("From the flag\nSecond line")
    );
}

#[test]
fn an_empty_loading_message_falls_back() {
    let config = load(
        r#"
[tui]
loading_message = "Starting agent…"

[[agents]]
name = "Goose"
slug = "goose"
distribution = { local = { command = "goose", args = ["acp"] } }
loading_message = ""
"#,
    );

    assert_eq!(
        config.loading_message_for("goose").as_deref(),
        Some("Starting agent…")
    );
    assert_eq!(
        load("[tui]\nloading_message = \"\"\n").loading_message_for("goose"),
        None
    );
}

#[test]
fn an_agents_own_loading_message_beats_a_one_launch_global_one() {
    let config = load_with(
        r#"
[[agents]]
name = "Goose"
slug = "goose"
distribution = { local = { command = "goose", args = ["acp"] } }
loading_message = "Goose's own message"
"#,
        vec![(
            "tui.loading_message".to_string(),
            toml::Value::String("From the flag".to_string()),
        )],
    );

    assert_eq!(
        config.loading_message_for("goose").as_deref(),
        Some("Goose's own message")
    );
}
