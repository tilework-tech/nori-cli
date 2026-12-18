//! `nori cloud`: pin the TUI's agent adapter to a `nori-handroll cloud-acp`
//! child process.
//!
//! The CLI knows nothing about brokers, auth, or WebSockets — all Sessions
//! concerns live in `nori-handroll`. This module only resolves the handroll
//! binary and builds the registry entry that the TUI spawns like any other
//! local ACP agent.

use std::path::Path;
use std::path::PathBuf;

use nori_config::AgentConfigToml;

/// Registry slug for the pinned cloud agent.
pub const CLOUD_AGENT_SLUG: &str = "nori-cloud";

/// Handroll's cloud transport selector. `acp` uses the broker's `/acp`
/// connection; `legacy` uses the older session facade.
pub const CLOUD_TRANSPORT_ENV: &str = "NORI_CLOUD_TRANSPORT";

/// Official one-liner that installs the stable `nori-handroll` release.
const HANDROLL_INSTALL_COMMAND: &str = "curl -fsSL https://norisessions.com/install.sh | bash";

/// Resolve the `nori-handroll` binary.
///
/// `env_override` (from `NORI_HANDROLL_BIN`) wins when set, and must exist —
/// a dangling override is an error, not a fallback. Otherwise the first
/// `nori-handroll` on `path_var` (the `PATH` value) is used. A binary missing
/// from `PATH` yields an error that carries the stable install command.
pub fn resolve_handroll_bin(
    env_override: Option<std::ffi::OsString>,
    path_var: Option<std::ffi::OsString>,
) -> anyhow::Result<PathBuf> {
    if let Some(override_path) = env_override {
        let override_path = PathBuf::from(override_path);
        if override_path.is_file() {
            return Ok(override_path);
        }
        anyhow::bail!(
            "NORI_HANDROLL_BIN points at {} but no such file exists",
            override_path.display()
        );
    }

    let found = path_var
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("nori-handroll"))
        .find(|candidate| is_executable_file(candidate));
    found.ok_or_else(|| {
        anyhow::anyhow!(
            "nori cloud requires nori-handroll, which was not found on your PATH.\n\
             Install the stable release with:\n\n    {HANDROLL_INSTALL_COMMAND}"
        )
    })
}

/// Whether `path` is a file the current user could execute (matches `which`
/// semantics on Unix; plain existence elsewhere).
fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Build the `[[agents]]`-equivalent registry entry for the cloud agent:
/// the resolved handroll binary running `cloud-acp`, with the CLI's
/// configured broker URL (if any) translated to `NORI_BROKER_URL`. With
/// `onboard`, the child acquires the org's onboarding session instead of
/// claiming a fresh one.
///
/// The child uses the ACP transport unless `transport_selected` says the
/// user already set `NORI_CLOUD_TRANSPORT`; the child inherits that value
/// unchanged, so `legacy` stays available as a rollback.
pub fn cloud_agent_config(
    handroll_bin: &Path,
    broker_url: Option<&str>,
    onboard: bool,
    transport_selected: bool,
) -> AgentConfigToml {
    let mut env = std::collections::HashMap::new();
    if let Some(url) = broker_url {
        env.insert("NORI_BROKER_URL".to_string(), url.to_string());
    }
    if !transport_selected {
        env.insert(CLOUD_TRANSPORT_ENV.to_string(), "acp".to_string());
    }
    let mut args = vec!["cloud-acp".to_string()];
    if onboard {
        args.push("--onboard".to_string());
    }
    AgentConfigToml {
        name: "Nori Cloud".to_string(),
        slug: CLOUD_AGENT_SLUG.to_string(),
        distribution: nori_config::AgentDistributionToml {
            local: Some(nori_config::LocalDistribution {
                launch: Default::default(),
                command: handroll_bin.to_string_lossy().into_owned(),
                args,
                env,
            }),
            ..Default::default()
        },
        context_window_size: None,
        auth_hint: Some("run: nori-handroll login".to_string()),
        transcript_base_dir: None,
        model_override: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn executable_in(dir: &Path, name: &str) -> PathBuf {
        let bin = dir.join(name);
        std::fs::write(&bin, "#!/bin/sh\nexit 0\n").expect("write fake binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))
                .expect("chmod fake binary");
        }
        bin
    }

    #[test]
    fn env_override_wins_over_path() {
        let override_dir = tempfile::tempdir().expect("tempdir");
        let path_dir = tempfile::tempdir().expect("tempdir");
        let override_bin = executable_in(override_dir.path(), "custom-handroll");
        executable_in(path_dir.path(), "nori-handroll");

        let resolved = resolve_handroll_bin(
            Some(override_bin.clone().into_os_string()),
            Some(path_dir.path().as_os_str().to_os_string()),
        )
        .expect("override should resolve");

        assert_eq!(resolved, override_bin);
    }

    #[test]
    fn dangling_env_override_is_an_error_not_a_fallback() {
        let path_dir = tempfile::tempdir().expect("tempdir");
        executable_in(path_dir.path(), "nori-handroll");

        let err = resolve_handroll_bin(
            Some("/nonexistent/nori-handroll".into()),
            Some(path_dir.path().as_os_str().to_os_string()),
        )
        .expect_err("dangling override must fail loudly");

        let message = err.to_string();
        assert!(
            message.contains("NORI_HANDROLL_BIN") && message.contains("/nonexistent/nori-handroll"),
            "error should name the env override and its path, got: {message}"
        );
        assert!(
            !message.contains("install.sh"),
            "an explicit override is a path problem, not a missing install, got: {message}"
        );
    }

    #[test]
    fn finds_handroll_on_path() {
        let other_dir = tempfile::tempdir().expect("tempdir");
        let path_dir = tempfile::tempdir().expect("tempdir");
        let bin = executable_in(path_dir.path(), "nori-handroll");

        let path_var =
            std::env::join_paths([other_dir.path(), path_dir.path()]).expect("join paths");
        let resolved =
            resolve_handroll_bin(None, Some(path_var)).expect("PATH lookup should resolve");

        assert_eq!(resolved, bin);
    }

    #[test]
    fn missing_binary_yields_actionable_install_error() {
        let empty_dir = tempfile::tempdir().expect("tempdir");

        let err = resolve_handroll_bin(None, Some(empty_dir.path().as_os_str().to_os_string()))
            .expect_err("missing binary must fail before the TUI starts");

        let message = err.to_string();
        assert!(
            message.contains("nori-handroll"),
            "error must name the missing binary, got: {message}"
        );
        assert!(
            message
                .lines()
                .any(|line| line.trim() == "curl -fsSL https://norisessions.com/install.sh | bash"),
            "error must give the stable Handroll install command on its own line, got: {message}"
        );
    }

    #[test]
    fn cloud_agent_pins_handroll_cloud_acp() {
        let config = cloud_agent_config(Path::new("/opt/bin/nori-handroll"), None, false, false);

        assert_eq!(config.slug, CLOUD_AGENT_SLUG);
        let resolved = config
            .distribution
            .resolve()
            .expect("distribution must be valid");
        match resolved {
            nori_config::ResolvedDistribution::Local {
                command, args, env, ..
            } => {
                assert_eq!(command, "/opt/bin/nori-handroll");
                assert_eq!(args, vec!["cloud-acp".to_string()]);
                assert!(
                    !env.contains_key("NORI_BROKER_URL"),
                    "no broker URL configured means no NORI_BROKER_URL override"
                );
            }
            other => panic!("cloud agent must use a local distribution, got: {other:?}"),
        }
        assert!(
            config
                .auth_hint
                .as_deref()
                .is_some_and(|hint| hint.contains("nori-handroll login")),
            "auth failures must point at `nori-handroll login`, got: {:?}",
            config.auth_hint
        );
    }

    #[test]
    fn onboard_appends_the_cloud_acp_onboard_flag() {
        let config = cloud_agent_config(Path::new("/opt/bin/nori-handroll"), None, true, false);
        let resolved = config
            .distribution
            .resolve()
            .expect("distribution must be valid");
        match resolved {
            nori_config::ResolvedDistribution::Local { args, .. } => {
                assert_eq!(
                    args,
                    vec!["cloud-acp".to_string(), "--onboard".to_string()],
                    "[cloud --onboard] handroll must acquire the onboarding session"
                );
            }
            other => panic!("cloud agent must use a local distribution, got: {other:?}"),
        }
    }

    #[test]
    fn cloud_agent_translates_broker_url_to_env() {
        let config = cloud_agent_config(
            Path::new("/opt/bin/nori-handroll"),
            Some("http://broker.test:19400"),
            false,
            false,
        );

        let resolved = config
            .distribution
            .resolve()
            .expect("distribution must be valid");
        match resolved {
            nori_config::ResolvedDistribution::Local { env, .. } => {
                assert_eq!(
                    env.get("NORI_BROKER_URL").map(String::as_str),
                    Some("http://broker.test:19400"),
                    "[cloud] broker_url must reach the child as NORI_BROKER_URL"
                );
            }
            other => panic!("cloud agent must use a local distribution, got: {other:?}"),
        }
    }

    fn local_env(config: AgentConfigToml) -> std::collections::HashMap<String, String> {
        match config
            .distribution
            .resolve()
            .expect("distribution must be valid")
        {
            nori_config::ResolvedDistribution::Local { env, .. } => env,
            other => panic!("cloud agent must use a local distribution, got: {other:?}"),
        }
    }

    #[test]
    fn unset_transport_selects_acp_without_forwarding_mcp() {
        for onboard in [false, true] {
            let env = local_env(cloud_agent_config(
                Path::new("/opt/bin/nori-handroll"),
                None,
                onboard,
                false,
            ));

            assert_eq!(
                env.get("NORI_CLOUD_TRANSPORT").map(String::as_str),
                Some("acp"),
                "[cloud] plain nori cloud must use the broker's ACP transport"
            );
            assert!(
                !env.contains_key("NORI_CLOUD_FORWARD_MCP"),
                "MCP forwarding must stay opt-in, got: {env:?}"
            );
        }
    }

    #[test]
    fn user_selected_transport_reaches_handroll_unchanged() {
        let env = local_env(cloud_agent_config(
            Path::new("/opt/bin/nori-handroll"),
            None,
            false,
            true,
        ));

        assert!(
            !env.contains_key("NORI_CLOUD_TRANSPORT"),
            "an explicit NORI_CLOUD_TRANSPORT (legacy or acp) must be inherited, not replaced, got: {env:?}"
        );
    }
}
