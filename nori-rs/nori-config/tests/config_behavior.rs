use nori_config::AgentAuthPreference;
use nori_config::AgentPickerToml;
use nori_config::AskForApproval;
use nori_config::NoriConfig;
use nori_config::NoriConfigEdits;
use nori_config::NoriConfigOverrides;
use nori_config::SandboxMode;
use nori_config::SandboxPolicy;
use nori_config::ToolOutput;
use nori_config::TrustLevel;
use pretty_assertions::assert_eq;
use tempfile::TempDir;

fn git(repo: &std::path::Path, args: &[&str]) -> std::io::Result<()> {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()?;
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

fn create_git_repository(home: &TempDir) -> std::io::Result<std::path::PathBuf> {
    let repo = home.path().join("repository");
    std::fs::create_dir(&repo)?;
    git(&repo, &["init"])?;
    git(
        &repo,
        &["config", "user.email", "config-tests@nori.invalid"],
    )?;
    git(&repo, &["config", "user.name", "Nori Config Tests"])?;
    std::fs::write(repo.join("README.md"), "test repository\n")?;
    git(&repo, &["add", "README.md"])?;
    git(&repo, &["commit", "-m", "initial"])?;
    Ok(repo)
}

#[test]
fn typed_overrides_win_over_raw_overrides_and_user_config() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        r#"agent = "gemini"
approval_policy = "untrusted"
sandbox_mode = "read-only"
"#,
    )
    .expect("write config");

    let cwd = home.path().join("workspace");
    let extra_root = home.path().join("shared");
    std::fs::create_dir_all(&cwd).expect("create cwd");
    std::fs::create_dir_all(&extra_root).expect("create extra root");
    let expected_extra_root = std::fs::canonicalize(&extra_root).expect("canonicalize extra root");

    let config = NoriConfig::load_from_path_with_overrides(
        &config_path,
        NoriConfigOverrides {
            agent: Some("claude-code".to_string()),
            approval_policy: Some(AskForApproval::OnFailure),
            sandbox_mode: Some(SandboxMode::WorkspaceWrite),
            cwd: Some(cwd),
            additional_writable_roots: vec![extra_root],
            raw_overrides: vec![
                (
                    "agent".to_string(),
                    toml::Value::String("codex".to_string()),
                ),
                (
                    "approval_policy".to_string(),
                    toml::Value::String("never".to_string()),
                ),
            ],
        },
    )
    .expect("load config");

    assert_eq!(config.active_agent, "claude-code");
    assert_eq!(config.approval_policy, AskForApproval::OnFailure);
    let SandboxPolicy::WorkspaceWrite { writable_roots, .. } = config.sandbox_policy else {
        panic!("expected workspace-write sandbox policy");
    };
    assert_eq!(writable_roots, vec![expected_extra_root]);
}

#[test]
fn raw_overrides_win_over_user_config_without_a_typed_override() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(&config_path, "agent = \"gemini\"\n").expect("write config");

    let config = NoriConfig::load_from_path_with_overrides(
        &config_path,
        NoriConfigOverrides {
            raw_overrides: vec![(
                "agent".to_string(),
                toml::Value::String("codex".to_string()),
            )],
            ..NoriConfigOverrides::default()
        },
    )
    .expect("load config");

    assert_eq!(config.active_agent, "codex");
}

#[test]
fn edits_preserve_comments_and_round_trip_through_the_loader() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        r#"# keep this explanation
agent = "gemini"

[tui]
animations = false # and this inline note
"#,
    )
    .expect("write config");

    let project = home.path().join("project");
    std::fs::create_dir_all(&project).expect("create project");

    NoriConfigEdits::new(home.path())
        .set_agent("codex")
        .set_default_model("codex", "gpt-5")
        .set_project_trust_level(&project, TrustLevel::Trusted)
        .apply_blocking()
        .expect("persist edits");

    let contents = std::fs::read_to_string(&config_path).expect("read edited config");
    assert!(contents.contains("# keep this explanation"));
    assert!(contents.contains("animations = false # and this inline note"));

    let config = NoriConfig::load_from_path_with_overrides(
        &config_path,
        NoriConfigOverrides {
            cwd: Some(project),
            ..NoriConfigOverrides::default()
        },
    )
    .expect("reload edited config");

    assert_eq!(config.agent, "codex");
    assert!(!config.animations);
    assert_eq!(
        config.default_models.get("codex").map(String::as_str),
        Some("gpt-5")
    );
    assert_eq!(config.active_project.trust_level, Some(TrustLevel::Trusted));
}

#[test]
fn repository_trust_applies_to_nested_directories_and_linked_worktrees() {
    let home = TempDir::new().expect("create config home");
    let repo = create_git_repository(&home).expect("create git repository");
    let nested = repo.join("nested/directory");
    std::fs::create_dir_all(&nested).expect("create nested directory");
    let worktree = home.path().join("linked-worktree");
    git(
        &repo,
        &[
            "worktree",
            "add",
            worktree.to_str().expect("utf-8 worktree path"),
            "-b",
            "config-test-worktree",
        ],
    )
    .expect("create linked worktree");

    let config_path = home.path().join("config.toml");
    NoriConfigEdits::new(home.path())
        .set_project_trust_level(&repo, TrustLevel::Trusted)
        .apply_blocking()
        .expect("persist repository trust");

    for cwd in [nested, worktree] {
        let config = NoriConfig::load_from_path_with_overrides(
            &config_path,
            NoriConfigOverrides {
                cwd: Some(cwd),
                ..NoriConfigOverrides::default()
            },
        )
        .expect("load config");

        assert_eq!(
            config.active_project.trust_level,
            Some(TrustLevel::Trusted),
            "{} should inherit trust from the primary repository",
            config.cwd.display()
        );
    }
}

#[test]
fn legacy_profiles_fail_with_an_actionable_error() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    for legacy_config in [
        "profile = \"focused\"\n",
        "[profiles.focused]\nagent = \"claude-code\"\n",
    ] {
        std::fs::write(&config_path, legacy_config).expect("write legacy config");

        let error = NoriConfig::load_from_path(&config_path).expect_err("profiles are unsupported");
        let message = format!("{error:#}");

        assert!(message.contains("profiles are no longer supported"));
        assert!(message.contains("skillsets"));
    }
}

#[test]
fn legacy_model_key_is_rejected() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(&config_path, "model = \"gemini\"\n").expect("write legacy config");

    let error = NoriConfig::load_from_path(&config_path).expect_err("model is unsupported");
    assert!(format!("{error:#}").contains("use `agent`"));
}

#[test]
fn generic_edits_set_and_clear_nori_owned_paths_without_reformatting() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        r#"# user explanation
[tui]
animations = true
vertical_footer = false # preserve this note
"#,
    )
    .expect("write config");

    NoriConfigEdits::new(home.path())
        .set_path(&["tui", "vertical_footer"], true)
        .set_path(&["acp_proxy", "enabled"], true)
        .clear_path(&["tui", "animations"])
        .apply_blocking()
        .expect("persist generic edits");

    let contents = std::fs::read_to_string(config_path).expect("read edited config");
    assert!(contents.contains("# user explanation"));
    assert!(contents.contains("vertical_footer = true # preserve this note"));
    assert!(contents.contains("[acp_proxy]"));
    assert!(contents.contains("enabled = true"));
    assert!(!contents.contains("animations"));
}

#[test]
fn generic_edits_update_values_inside_inline_tables() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        "tui = { animations = true, vertical_footer = false }\n",
    )
    .expect("write config");

    NoriConfigEdits::new(home.path())
        .set_path(&["tui", "vertical_footer"], true)
        .clear_path(&["tui", "animations"])
        .apply_blocking()
        .expect("persist inline-table edits");

    let config = NoriConfig::load_from_path(&config_path).expect("reload edited config");
    assert!(config.vertical_footer);
    assert!(
        config.animations,
        "cleared animations should use its default"
    );
    let contents = std::fs::read_to_string(config_path).expect("read edited config");
    assert!(!contents.contains("animations"));
}

#[cfg(unix)]
#[test]
fn edits_preserve_private_permissions_and_create_private_config_files() {
    use std::os::unix::fs::PermissionsExt;

    let existing_home = TempDir::new().expect("create existing config home");
    let existing_path = existing_home.path().join("config.toml");
    std::fs::write(&existing_path, "agent = \"gemini\"\n").expect("write existing config");
    std::fs::set_permissions(&existing_path, std::fs::Permissions::from_mode(0o600))
        .expect("make existing config private");

    NoriConfigEdits::new(existing_home.path())
        .set_agent("claude-code")
        .apply_blocking()
        .expect("edit existing config");

    let existing_mode = std::fs::metadata(existing_path)
        .expect("stat existing config")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(existing_mode, 0o600);

    let new_home = TempDir::new().expect("create new config home");
    let new_path = new_home.path().join("config.toml");
    NoriConfigEdits::new(new_home.path())
        .set_agent("claude-code")
        .apply_blocking()
        .expect("create config");

    let new_mode = std::fs::metadata(new_path)
        .expect("stat new config")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(new_mode, 0o600);
}

#[test]
fn workspace_write_settings_survive_resolution_and_raw_overrides() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    let writable_root = home.path().join("shared");
    std::fs::create_dir(&writable_root).expect("create writable root");
    std::fs::write(
        &config_path,
        format!(
            r#"sandbox_mode = "workspace-write"

[sandbox_workspace_write]
writable_roots = [{}]
network_access = false
exclude_tmpdir_env_var = true
exclude_slash_tmp = true
"#,
            toml::Value::String(writable_root.to_string_lossy().into_owned())
        ),
    )
    .expect("write config");

    let config = NoriConfig::load_from_path_with_overrides(
        &config_path,
        NoriConfigOverrides {
            raw_overrides: vec![(
                "sandbox_workspace_write.network_access".to_string(),
                toml::Value::Boolean(true),
            )],
            ..NoriConfigOverrides::default()
        },
    )
    .expect("load config");

    assert_eq!(
        config.sandbox_policy,
        SandboxPolicy::WorkspaceWrite {
            writable_roots: vec![writable_root],
            network_access: true,
            exclude_tmpdir_env_var: true,
            exclude_slash_tmp: true,
        }
    );
}

#[test]
fn resolved_config_uses_protocol_mcp_types_and_keeps_the_notifier_command() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        r#"notify = ["notify-send", "Nori"]

[mcp_servers.files]
command = "npx"
args = ["@modelcontextprotocol/server-filesystem", "."]
"#,
    )
    .expect("write config");

    let config = NoriConfig::load_from_path(&config_path).expect("load config");
    let server: &nori_config::McpServerConfig = config
        .mcp_servers
        .get("files")
        .expect("resolved MCP server");

    assert!(matches!(
        server.transport,
        nori_config::McpServerTransportConfig::Stdio { .. }
    ));
    assert_eq!(
        config.notify,
        Some(vec!["notify-send".to_string(), "Nori".to_string()])
    );
}

#[test]
fn replacing_mcp_servers_round_trips_canonical_protocol_config() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        r#"# keep user comments
agent = "claude-code"

[mcp_servers.old]
command = "old-server"
"#,
    )
    .expect("write config");

    let mut servers = std::collections::BTreeMap::new();
    servers.insert(
        "docs".to_string(),
        nori_config::McpServerConfig {
            transport: nori_config::McpServerTransportConfig::StreamableHttp {
                url: "https://docs.example.test/mcp".to_string(),
                bearer_token_env_var: Some("DOCS_TOKEN".to_string()),
                http_headers: None,
                env_http_headers: None,
                client_id: None,
                client_secret_env_var: None,
            },
            enabled: true,
            startup_timeout_sec: Some(std::time::Duration::from_secs(12)),
            tool_timeout_sec: None,
            enabled_tools: Some(vec!["search".to_string()]),
            disabled_tools: None,
        },
    );

    NoriConfigEdits::new(home.path())
        .replace_mcp_servers(&servers)
        .apply_blocking()
        .expect("persist MCP servers");

    let contents = std::fs::read_to_string(&config_path).expect("read edited config");
    assert!(contents.contains("# keep user comments"));
    let config = NoriConfig::load_from_path(&config_path).expect("reload config");
    assert!(!config.mcp_servers.contains_key("old"));
    assert_eq!(
        config.mcp_servers.get("docs"),
        servers.get("docs"),
        "canonical MCP config should survive persistence"
    );
}

#[test]
fn loader_resolves_active_safety_and_environment_settings() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        r#"approval_policy = "never"
check_for_update_on_startup = false
disable_paste_burst = true

[shell_environment_policy]
inherit = "core"
ignore_default_excludes = true

[notice]
hide_full_access_warning = true
hide_world_writable_warning = false
"#,
    )
    .expect("write config");

    let config = NoriConfig::load_from_path(&config_path).expect("load config");

    assert!(config.has_explicit_approval_or_sandbox_policy);
    assert!(!config.check_for_update_on_startup);
    assert!(config.disable_paste_burst);
    assert_eq!(
        config.shell_environment_policy.inherit,
        nori_config::ShellEnvironmentPolicyInherit::Core
    );
    assert!(config.shell_environment_policy.ignore_default_excludes);
    assert_eq!(config.notices.hide_full_access_warning, Some(true));
    assert_eq!(config.notices.hide_world_writable_warning, Some(false));
}

#[test]
fn safety_and_environment_settings_have_nori_defaults() {
    let config = NoriConfig::default();

    assert!(!config.has_explicit_approval_or_sandbox_policy);
    assert!(!config.forced_auto_mode_downgraded_on_windows);
    assert!(!config.windows_sandbox_enabled);
    assert!(config.check_for_update_on_startup);
    assert!(!config.disable_paste_burst);
    assert_eq!(
        config.shell_environment_policy,
        nori_config::ShellEnvironmentPolicy::default()
    );
    assert_eq!(config.notices, nori_config::Notice::default());
}

#[test]
fn explicit_policy_metadata_includes_sandbox_config_and_typed_overrides() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(&config_path, "sandbox_mode = \"read-only\"\n").expect("write config");

    let from_file = NoriConfig::load_from_path(&config_path).expect("load file config");
    assert!(from_file.has_explicit_approval_or_sandbox_policy);

    std::fs::write(&config_path, "").expect("clear config");
    let from_typed_override = NoriConfig::load_from_path_with_overrides(
        &config_path,
        NoriConfigOverrides {
            approval_policy: Some(AskForApproval::Never),
            ..NoriConfigOverrides::default()
        },
    )
    .expect("load typed override");
    assert!(from_typed_override.has_explicit_approval_or_sandbox_policy);
}

#[test]
fn windows_sandbox_setting_and_availability_resolve_the_runtime_policy() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        r#"[features]
enable_experimental_windows_sandbox = true
"#,
    )
    .expect("write config");
    let mut config = NoriConfig::load_from_path(&config_path).expect("load config");

    assert!(config.windows_sandbox_enabled);
    config.apply_windows_sandbox_availability(false);
    assert!(config.forced_auto_mode_downgraded_on_windows);
    assert_eq!(config.sandbox_policy, SandboxPolicy::ReadOnly);

    let mut available = NoriConfig::load_from_path(&config_path).expect("reload config");
    available.apply_windows_sandbox_availability(true);
    assert!(!available.forced_auto_mode_downgraded_on_windows);
    assert!(matches!(
        available.sandbox_policy,
        SandboxPolicy::WorkspaceWrite { .. }
    ));
}

#[test]
fn project_compact_opt_in_is_saved_beside_trust_and_survives_reload() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(&config_path, "# my settings\n[tui]\nanimations = false\n")
        .expect("write config");
    let repo = create_git_repository(&home).expect("create git repository");
    std::fs::create_dir_all(repo.join("nested")).expect("create nested directory");
    let other = home.path().join("other");
    std::fs::create_dir_all(&other).expect("create other project");

    NoriConfigEdits::new(home.path())
        .set_project_trust_level(&repo, TrustLevel::Trusted)
        .set_project_trust_level(&other, TrustLevel::Trusted)
        .apply_blocking()
        .expect("persist trust");
    NoriConfigEdits::new(home.path())
        .set_project_tool_output(&repo, ToolOutput::Compact)
        .apply_blocking()
        .expect("persist tool output");

    let contents = std::fs::read_to_string(&config_path).expect("read edited config");
    assert!(contents.contains("# my settings"), "{contents}");
    let load = |cwd: std::path::PathBuf| {
        NoriConfig::load_from_path_with_overrides(
            &config_path,
            NoriConfigOverrides {
                cwd: Some(cwd),
                ..NoriConfigOverrides::default()
            },
        )
        .expect("load config")
    };

    let opted_in = load(repo.join("nested"));
    assert_eq!(
        (opted_in.active_project.trust_level, opted_in.tool_output),
        (Some(TrustLevel::Trusted), ToolOutput::Compact)
    );
    let untouched = load(other);
    assert_eq!(
        (untouched.active_project.trust_level, untouched.tool_output),
        (Some(TrustLevel::Trusted), ToolOutput::Full)
    );
}

#[test]
fn project_opt_in_keeps_an_inline_project_entry_tidy() {
    let home = TempDir::new().expect("create config home");
    let project = std::fs::canonicalize(home.path()).expect("canonical path");
    let config_path = home.path().join("config.toml");
    let key = format!("{:?}", project.display().to_string());
    std::fs::write(
        &config_path,
        format!("[projects]\n{key} = {{ trust_level = \"trusted\" }}\n"),
    )
    .expect("write config");

    NoriConfigEdits::new(home.path())
        .set_project_tool_output(&project, ToolOutput::Compact)
        .apply_blocking()
        .expect("persist tool output");

    let contents = std::fs::read_to_string(&config_path).expect("read config");
    assert!(
        contents.contains(&format!(
            "{key} = {{ trust_level = \"trusted\", tool_output = \"compact\" }}"
        )),
        "{contents}"
    );
}

#[test]
fn per_agent_auth_preferences_load_and_default_to_the_agents_own_login() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        r#"[auth.claude-code]
prefer_api_key = true
api_billing_confirmed = true

[auth.codex]
api_billing_confirmed = true
"#,
    )
    .expect("write config");

    let config = NoriConfig::load_from_path(&config_path).expect("load config");

    assert_eq!(
        ["claude-code", "codex", "pi"].map(|agent| config.auth_preference(agent)),
        [
            AgentAuthPreference {
                prefer_api_key: true,
                api_billing_confirmed: true
            },
            AgentAuthPreference {
                prefer_api_key: false,
                api_billing_confirmed: true
            },
            AgentAuthPreference::default(),
        ]
    );
}

#[test]
fn unknown_auth_settings_are_rejected() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(&config_path, "[auth.codex]\nprefer_apikey = true\n").expect("write config");

    let error = NoriConfig::load_from_path(&config_path).expect_err("typo must fail");

    assert!(format!("{error:#}").contains("prefer_apikey"), "{error:#}");
}

#[test]
fn skillsets_v2_feature_is_off_unless_enabled() {
    let home = TempDir::new().expect("tempdir");
    let config_path = home.path().join("config.toml");

    std::fs::write(&config_path, "").expect("write empty config");
    let default = NoriConfig::load_from_path(&config_path).expect("load default config");
    assert!(!default.skillsets_v2);

    std::fs::write(&config_path, "[features]\nskillsets_v2 = true\n").expect("write config");
    let enabled = NoriConfig::load_from_path(&config_path).expect("load enabled config");
    assert!(enabled.skillsets_v2);
}

fn approval_policy_in(
    config_path: &std::path::Path,
    cwd: std::path::PathBuf,
    raw_overrides: Vec<(String, toml::Value)>,
) -> anyhow::Result<AskForApproval> {
    let config = NoriConfig::load_from_path_with_overrides(
        config_path,
        NoriConfigOverrides {
            cwd: Some(cwd),
            raw_overrides,
            ..NoriConfigOverrides::default()
        },
    )?;
    Ok(config.approval_policy)
}

#[test]
fn a_project_approval_policy_is_saved_and_applies_only_to_that_project() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(&config_path, "# my settings\n").expect("write config");
    let repo = create_git_repository(&home).expect("create git repository");
    std::fs::create_dir_all(repo.join("nested")).expect("create nested directory");
    let other = home.path().join("other");
    std::fs::create_dir_all(&other).expect("create other project");

    NoriConfigEdits::new(home.path())
        .set_project_trust_level(&repo, TrustLevel::Trusted)
        .set_project_approval_policy(&repo, AskForApproval::Never)
        .set_project_trust_level(&other, TrustLevel::Trusted)
        .apply_blocking()
        .expect("persist project settings");

    let contents = std::fs::read_to_string(&config_path).expect("read edited config");
    assert!(
        contents.contains("approval_policy = \"never\""),
        "{contents}"
    );
    assert_eq!(
        (
            approval_policy_in(&config_path, repo.join("nested"), Vec::new()).expect("load"),
            approval_policy_in(&config_path, other, Vec::new()).expect("load"),
        ),
        (AskForApproval::Never, AskForApproval::OnRequest)
    );
}

#[test]
fn a_project_approval_policy_beats_the_global_one_but_not_the_command_line() {
    let home = TempDir::new().expect("create config home");
    let project = std::fs::canonicalize(home.path()).expect("canonical path");
    let config_path = home.path().join("config.toml");
    std::fs::write(
        &config_path,
        format!(
            "approval_policy = \"untrusted\"\n\n[projects.{:?}]\napproval_policy = \"never\"\n",
            project.display().to_string()
        ),
    )
    .expect("write config");

    let from_command_line = vec![(
        "approval_policy".to_string(),
        toml::Value::String("on-request".to_string()),
    )];
    assert_eq!(
        (
            approval_policy_in(&config_path, project.clone(), Vec::new()).expect("load"),
            approval_policy_in(&config_path, project, from_command_line).expect("load"),
        ),
        (AskForApproval::Never, AskForApproval::OnRequest)
    );
}

#[test]
fn the_agent_picker_selection_is_saved_beside_the_users_own_configuration() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    let original = r#"# my agents
agent = "lab"

[[agents]]
name = "Lab" # in the lab
slug = "lab"
distribution = { local = { command = "/opt/lab" } }
"#;
    std::fs::write(&config_path, original).expect("write config");
    let selection = AgentPickerToml {
        show: vec!["qwen-code".into(), "amp-acp".into()],
        hide: vec!["hermes".into()],
    };

    NoriConfigEdits::new(home.path())
        .set_agent_picker(&selection)
        .apply_blocking()
        .expect("save selection");

    let saved = std::fs::read_to_string(&config_path).expect("read config");
    assert!(saved.starts_with(original), "{saved}");
    let config = NoriConfig::load_from_path(&config_path).expect("load config");
    assert_eq!(config.agent_picker, selection);
    assert_eq!(config.agents.len(), 1);

    NoriConfigEdits::new(home.path())
        .set_agent_picker(&AgentPickerToml::default())
        .apply_blocking()
        .expect("clear selection");
    let config = NoriConfig::load_from_path(&config_path).expect("load config");
    assert_eq!(config.agent_picker, AgentPickerToml::default());
}

#[test]
fn a_misspelled_agent_picker_key_is_an_error() {
    let home = TempDir::new().expect("create config home");
    let config_path = home.path().join("config.toml");
    std::fs::write(&config_path, "[agent_picker]\nhidden = [\"pi\"]\n").expect("write config");

    assert!(NoriConfig::load_from_path(&config_path).is_err());
}
