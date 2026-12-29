//! Nori CLI configuration module
//!
//! Provides a minimal, standalone configuration system for ACP-only mode.
//! Configuration is loaded from `~/.nori/cli/config.toml`.

mod approval_presets;
mod auth;
mod config_types;
mod edits;
mod git_root;
pub mod harness_compat;
mod legacy_pi;
mod loader;
mod policy;
pub mod token_providers;
mod types;

pub use approval_presets::migrate_approval_presets;
pub use auth::AgentAuthPreference;
pub use config_types::EnvironmentVariablePattern;
pub use config_types::McpServerConfig;
pub use config_types::McpServerTransportConfig;
pub use config_types::SandboxMode;
pub use config_types::ShellEnvironmentPolicy;
pub use config_types::ShellEnvironmentPolicyInherit;
pub use config_types::ShellEnvironmentPolicyToml;
pub use config_types::TrustLevel;
pub use edits::NoriConfigEdits;
pub use git_root::resolve_root_git_project_for_trust;
pub use loader::CONFIG_FILE;
pub use loader::NORI_HOME_DIR;
pub use loader::NORI_HOME_ENV;
pub use loader::find_nori_home;
pub use policy::AskForApproval;
pub use policy::SandboxPolicy;
pub use policy::WritableRoot;
pub use types::AGENT_RUNTIME_ENV;
pub use types::AcpAdapterToml;
pub use types::AcpProxyConfig;
pub use types::AcpProxyConfigToml;
pub use types::AgentConfigToml;
pub use types::AgentDistributionToml;
pub use types::AgentPickerToml;
pub use types::AutoWorktree;
pub use types::BrowserProfileMode;
pub use types::CloudConfigToml;
pub use types::DEFAULT_AGENT;
pub use types::DEFAULT_MAX_CLIENTS;
pub use types::DedicatedRoots;
pub use types::FeaturesToml;
pub use types::FileManager;
pub use types::FooterFormat;
pub use types::FooterFormatPart;
pub use types::FooterLayoutConfig;
pub use types::FooterLayoutConfigToml;
pub use types::FooterLayoutItem;
pub use types::FooterSegment;
pub use types::FooterSegmentConfig;
pub use types::FooterSegmentConfigToml;
pub use types::HistoryPersistence;
pub use types::HooksConfigToml;
pub use types::HostConfig;
pub use types::HostDefaultMode;
pub use types::HotkeyAction;
pub use types::HotkeyBinding;
pub use types::HotkeyConfig;
pub use types::HotkeyConfigToml;
pub use types::LocalDistribution;
pub use types::LocalLaunchOptions;
pub use types::ModelOverrideToml;
pub use types::NoriConfig;
pub use types::NoriConfigOverrides;
pub use types::NoriConfigToml;
pub use types::Notice;
pub use types::NotifyAfterIdle;
pub use types::OsNotifications;
pub use types::PackageDistribution;
pub use types::ProjectConfig;
pub use types::ResolvedDistribution;
pub use types::ScriptTimeout;
pub use types::SideConfinement;
pub use types::TerminalNotifications;
pub use types::ToolOutput;
pub use types::TuiConfig;
pub use types::VimEnterBehavior;
pub use types::env_names_equal;
pub use types::resolve_hook_paths;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AskForApproval;
    use serial_test::serial;
    use std::env;
    use tempfile::TempDir;

    #[test]
    #[serial]
    fn test_find_nori_home_uses_env_var() {
        let temp_dir = TempDir::new().unwrap();
        let temp_path = temp_dir.path().to_path_buf();

        // Set the environment variable
        // SAFETY: Test runs serially to avoid concurrent env modifications
        unsafe { env::set_var(NORI_HOME_ENV, &temp_path) };

        let result = find_nori_home();
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), temp_path);

        // Clean up
        // SAFETY: Test runs serially
        unsafe { env::remove_var(NORI_HOME_ENV) };
    }

    #[test]
    #[serial]
    fn test_find_nori_home_uses_home_dir() {
        // Ensure env var is not set
        // SAFETY: Test runs serially
        unsafe { env::remove_var(NORI_HOME_ENV) };

        let result = find_nori_home();
        assert!(result.is_ok());

        let path = result.unwrap();
        assert!(path.ends_with(".nori/cli"));
    }

    #[test]
    fn test_nori_config_default() {
        let config = NoriConfig::default();

        assert_eq!(config.active_agent, "claude-code");
        assert!(config.animations);
        assert_eq!(
            config.terminal_notifications,
            TerminalNotifications::Enabled
        );
        assert_eq!(config.os_notifications, OsNotifications::Enabled);
        assert!(!config.vertical_footer);
        assert_eq!(config.sandbox_mode, crate::SandboxMode::WorkspaceWrite);
        assert_eq!(config.approval_policy, AskForApproval::OnRequest);
    }

    #[test]
    fn test_nori_config_toml_deserialize_empty() {
        let toml_str = "";
        let config: NoriConfigToml = toml::from_str(toml_str).unwrap();

        assert!(config.agent.is_none());
        assert!(config.sandbox_mode.is_none());
        assert!(config.approval_policy.is_none());
        assert!(config.tui.vertical_footer.is_none());
    }

    #[test]
    fn test_nori_config_toml_deserialize_full() {
        let toml_str = r#"
agent = "gemini"
sandbox_mode = "read-only"
approval_policy = "on-failure"

[tui]
animations = false
terminal_notifications = "disabled"
os_notifications = "disabled"
vertical_footer = true
custom_working_messages = false
custom_working_message_list = ["alpha", "beta"]
"#;
        let config: NoriConfigToml = toml::from_str(toml_str).unwrap();

        assert_eq!(config.agent, Some("gemini".to_string()));
        assert_eq!(config.sandbox_mode, Some(crate::SandboxMode::ReadOnly));
        assert_eq!(config.approval_policy, Some(AskForApproval::OnFailure));
        assert_eq!(config.tui.animations, Some(false));
        assert_eq!(
            config.tui.terminal_notifications,
            Some(TerminalNotifications::Disabled)
        );
        assert_eq!(config.tui.os_notifications, Some(OsNotifications::Disabled));
        assert_eq!(config.tui.vertical_footer, Some(true));
        assert_eq!(config.tui.custom_working_messages, Some(false));
        assert_eq!(
            config.tui.custom_working_message_list,
            Some(vec!["alpha".to_string(), "beta".to_string()])
        );
    }

    #[test]
    fn thoughts_appear_in_history_unless_the_tui_opts_out() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(CONFIG_FILE);

        std::fs::write(&config_path, "agent = \"gemini\"\n").unwrap();
        assert!(
            NoriConfig::load_from_path(&config_path)
                .unwrap()
                .thoughts_in_history
        );

        std::fs::write(
            &config_path,
            "agent = \"gemini\"\n\n[tui]\nthoughts_in_history = false\n",
        )
        .unwrap();
        assert!(
            !NoriConfig::load_from_path(&config_path)
                .unwrap()
                .thoughts_in_history
        );
    }

    #[test]
    fn program_status_reports_are_on_until_the_tui_opts_out() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(CONFIG_FILE);
        let load = |contents: &str| {
            std::fs::write(&config_path, contents).unwrap();
            let config = NoriConfig::load_from_path(&config_path).unwrap();
            (config.program_status, config.program_status_approval_titles)
        };

        assert_eq!(load("agent = \"gemini\"\n"), (true, false));
        assert_eq!(
            load("agent = \"gemini\"\n\n[tui]\nprogram_status = false\n"),
            (false, false)
        );
        assert_eq!(
            load("agent = \"gemini\"\n\n[tui]\nprogram_status = true\n"),
            (true, false)
        );
        assert_eq!(
            load("agent = \"gemini\"\n\n[tui]\nprogram_status_approval_titles = true\n"),
            (true, true)
        );
        assert_eq!(
            load(
                "agent = \"gemini\"\n\n[tui]\nprogram_status = false\nprogram_status_approval_titles = true\n"
            ),
            (false, true)
        );
    }

    #[test]
    fn test_nori_config_load_from_path() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(CONFIG_FILE);

        std::fs::write(
            &config_path,
            r#"
agent = "gemini"

[tui]
animations = false
vertical_footer = true
custom_working_messages = false
custom_working_message_list = ["alpha", "beta"]
"#,
        )
        .unwrap();

        let config = NoriConfig::load_from_path(&config_path).unwrap();

        assert_eq!(config.active_agent, "gemini");
        assert!(!config.animations);
        assert_eq!(
            config.terminal_notifications,
            TerminalNotifications::Enabled
        ); // default
        assert_eq!(config.os_notifications, OsNotifications::Enabled); // default
        assert!(config.vertical_footer);
        assert!(!config.custom_working_messages);
        assert_eq!(
            config.custom_working_message_list,
            vec!["alpha".to_string(), "beta".to_string()]
        );
    }

    #[test]
    #[serial]
    fn test_nori_config_overrides_take_precedence() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(CONFIG_FILE);

        std::fs::write(
            &config_path,
            r#"
agent = "gemini"
"#,
        )
        .unwrap();

        // SAFETY: Test runs serially
        unsafe { env::set_var(NORI_HOME_ENV, temp_dir.path()) };

        let overrides = NoriConfigOverrides {
            agent: Some("claude-code".to_string()),
            ..Default::default()
        };

        let config = NoriConfig::load_with_overrides(overrides).unwrap();

        // Override should win
        assert_eq!(config.active_agent, "claude-code");

        // SAFETY: Test runs serially
        unsafe { env::remove_var(NORI_HOME_ENV) };
    }

    #[test]
    #[serial]
    fn test_nori_config_missing_file_uses_defaults() {
        let temp_dir = TempDir::new().unwrap();
        // Don't create a config file

        // SAFETY: Test runs serially
        unsafe { env::set_var(NORI_HOME_ENV, temp_dir.path()) };

        let config = NoriConfig::load().unwrap();

        assert_eq!(config.active_agent, "claude-code");
        assert!(config.animations);
        assert_eq!(
            config.terminal_notifications,
            TerminalNotifications::Enabled
        );
        assert_eq!(config.os_notifications, OsNotifications::Enabled);

        // SAFETY: Test runs serially
        unsafe { env::remove_var(NORI_HOME_ENV) };
    }

    #[test]
    fn test_notification_enums_deserialize() {
        let toml_str = r#"
[tui]
terminal_notifications = "enabled"
os_notifications = "disabled"
"#;
        let config: NoriConfigToml = toml::from_str(toml_str).unwrap();
        assert_eq!(
            config.tui.terminal_notifications,
            Some(TerminalNotifications::Enabled)
        );
        assert_eq!(config.tui.os_notifications, Some(OsNotifications::Disabled));
    }

    #[test]
    fn test_notification_enums_default_when_absent() {
        let toml_str = r#"
[tui]
animations = true
"#;
        let config: NoriConfigToml = toml::from_str(toml_str).unwrap();
        assert_eq!(config.tui.terminal_notifications, None);
        assert_eq!(config.tui.os_notifications, None);
    }

    #[test]
    fn test_notification_config_loaded_with_disabled() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(CONFIG_FILE);

        std::fs::write(
            &config_path,
            r#"
[tui]
terminal_notifications = "disabled"
os_notifications = "disabled"
"#,
        )
        .unwrap();

        let config = NoriConfig::load_from_path(&config_path).unwrap();
        assert_eq!(
            config.terminal_notifications,
            TerminalNotifications::Disabled
        );
        assert_eq!(config.os_notifications, OsNotifications::Disabled);
    }

    #[test]
    fn test_mcp_server_config_deserialize_stdio() {
        let toml_str = r#"
[mcp_servers.my-tool]
command = "my-tool"
args = ["--arg1", "value"]
"#;
        let config: NoriConfigToml = toml::from_str(toml_str).unwrap();

        assert!(config.mcp_servers.contains_key("my-tool"));
        let server = &config.mcp_servers["my-tool"];
        let McpServerTransportConfig::Stdio { command, args, .. } = &server.transport else {
            panic!("expected stdio MCP server");
        };
        assert_eq!(command, "my-tool");
        assert_eq!(args, &["--arg1".to_string(), "value".to_string()]);
    }

    #[test]
    fn test_loop_count_deserializes_from_tui_section() {
        let toml_str = r#"
[tui]
loop_count = 5
"#;
        let config: NoriConfigToml = toml::from_str(toml_str).unwrap();
        assert_eq!(config.tui.loop_count, Some(5));
    }

    #[test]
    fn test_loop_count_defaults_to_none_when_absent() {
        let toml_str = "";
        let config: NoriConfigToml = toml::from_str(toml_str).unwrap();
        assert_eq!(config.tui.loop_count, None);
    }

    #[test]
    fn test_loop_count_resolved_from_config_file() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(CONFIG_FILE);

        std::fs::write(
            &config_path,
            r#"
[tui]
loop_count = 3
"#,
        )
        .unwrap();

        let config = NoriConfig::load_from_path(&config_path).unwrap();
        assert_eq!(config.loop_count, Some(3));
    }

    #[test]
    fn test_loop_count_none_when_not_in_config() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(CONFIG_FILE);

        std::fs::write(&config_path, "").unwrap();

        let config = NoriConfig::load_from_path(&config_path).unwrap();
        assert_eq!(config.loop_count, None);
    }

    #[test]
    fn test_nori_config_default_has_no_loop() {
        let config = NoriConfig::default();
        assert_eq!(config.loop_count, None);
    }

    #[test]
    fn max_sessions_comes_from_the_tui_section_and_defaults_to_eight() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(CONFIG_FILE);
        std::fs::write(&config_path, "[tui]\nmax_sessions = 3\n").unwrap();
        let configured = NoriConfig::load_from_path(&config_path).unwrap();
        std::fs::write(&config_path, "").unwrap();
        let unset = NoriConfig::load_from_path(&config_path).unwrap();
        assert_eq!((configured.max_sessions, unset.max_sessions), (3, 8));
    }
}
