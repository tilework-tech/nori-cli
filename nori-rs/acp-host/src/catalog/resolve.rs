//! From an agent's metadata to the command that starts it on this machine.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::Result;

use super::CatalogAgent;
use super::PackageTarget;
use super::install::Install;
use super::install::InstallSource;
use super::local;
use crate::adapter_launch::npx_has_cached;

/// The parts of the machine a launch depends on.
#[derive(Debug, Clone)]
pub struct Host {
    /// The `PATH` programs are looked up on.
    pub path: OsString,
    /// This machine's registry target; see [`super::target_for`].
    pub target: Option<String>,
    /// Where downloaded agents are kept.
    pub agents_dir: PathBuf,
    /// npm's cache folder.
    pub npm_cache: Option<PathBuf>,
}

impl Host {
    /// The machine Nori runs on.
    pub fn current() -> Result<Self> {
        Ok(Self {
            path: std::env::var_os("PATH").unwrap_or_default(),
            target: super::target_for(
                std::env::consts::OS,
                std::env::consts::ARCH,
                std::path::Path::new("/"),
            ),
            agents_dir: nori_config::find_nori_home()?.join("acp-agents"),
            npm_cache: crate::adapter_launch::npm_cache_dir(),
        })
    }

    fn find(&self, program: &str) -> Option<String> {
        let cwd = std::env::current_dir().unwrap_or_default();
        which::which_in(program, Some(&self.path), cwd)
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
    }
}

/// How to start a catalog agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogLaunch {
    pub command: String,
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
    /// What to do when the command cannot be found.
    pub install_hint: String,
    /// What to do when the agent is not signed in.
    pub auth_hint: String,
    /// Set when starting the agent downloads it first, with version and source.
    pub download_notice: Option<String>,
    pub(crate) install: Option<Install>,
}

impl CatalogLaunch {
    /// Whether [`super::make_ready`] has work to do before the command runs.
    pub fn needs_download(&self) -> bool {
        self.install.is_some()
    }

    /// The archive this launch downloads, if it does.
    pub fn archive_url(&self) -> Option<&str> {
        match &self.install.as_ref()?.source {
            InstallSource::Archive { url, .. } => Some(url),
            InstallSource::Npx { .. } | InstallSource::Uvx { .. } => None,
        }
    }
}

/// How to start `agent` on `host`: the user's own program on `PATH`, else an
/// archive for this platform, else `npx`, else `uvx`. `pin` selects another
/// release of the agent's package and skips the program on `PATH`.
pub fn launch(agent: &CatalogAgent, pin: Option<&str>, host: &Host) -> Result<CatalogLaunch> {
    let CatalogAgent {
        id,
        name,
        version,
        distribution,
        ..
    } = agent;
    let program = local::commands(agent).into_iter().next();
    let install_hint = format!(
        "install {name}{} and add {} to PATH",
        agent
            .website
            .as_ref()
            .or(agent.repository.as_ref())
            .map(|page| format!(" ({page})"))
            .unwrap_or_default(),
        program
            .as_ref()
            .map_or_else(|| "its program".to_owned(), |name| format!("`{name}`"))
    );
    let started = |command: String,
                   args: Vec<String>,
                   env: &std::collections::BTreeMap<String, String>,
                   typed: String,
                   install: Option<Install>| CatalogLaunch {
        command,
        args,
        env: env.clone().into_iter().collect(),
        install_hint: install_hint.clone(),
        auth_hint: auth_hint(agent, &typed),
        download_notice: install.as_ref().and_then(Install::expected_notice),
        install,
    };

    // Every target of an entry takes the same arguments, so a program on PATH
    // also runs where upstream publishes no build.
    let binary = host
        .target
        .as_ref()
        .and_then(|target| distribution.binary.get(target));
    if pin.is_none()
        && let Some(path) = local::find(agent, &host.path)
    {
        let package = distribution.npx.as_ref().or(distribution.uvx.as_ref());
        let (args, env) = match (binary.or(distribution.binary.values().next()), package) {
            (Some(target), _) => (target.args.clone(), target.env.clone()),
            (None, Some(package)) => (package.args.clone(), package.env.clone()),
            (None, None) => Default::default(),
        };
        let typed = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Ok(started(
            path.to_string_lossy().into_owned(),
            args,
            &env,
            typed,
            None,
        ));
    }

    let mut missing = Vec::new();
    if pin.is_some() {
        anyhow::ensure!(
            distribution.npx.is_some() || distribution.uvx.is_some(),
            "acp_adapters.{id}.version is set, but {name} is not launched from a package Nori resolves; remove the version or set acp_adapters.{id}.command"
        );
    } else if let Some(target) = binary {
        let install = Install::archive(agent, target, host)?;
        let command = install.program().to_string_lossy().into_owned();
        let typed = shlex::try_quote(&command)
            .map_or_else(|_| command.clone(), std::borrow::Cow::into_owned);
        let install = (!install.is_done()).then_some(install);
        return Ok(started(
            command,
            target.args.clone(),
            &target.env,
            typed,
            install,
        ));
    } else if !distribution.binary.is_empty() {
        missing.push(match &host.target {
            Some(target) => format!("{name} {version} has no build for {target}"),
            None => format!(
                "{name} {version} has no build for {} on {}",
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        });
    }

    let last_good = |source: &str| {
        pin.is_none().then(|| {
            host.agents_dir
                .join(id)
                .join(format!(".last-{source}-package"))
        })
    };
    if let Some(package) = &distribution.npx {
        if let Some(npx) = host.find("npx") {
            let (spec, version) = pinned(package, pin, version, "@");
            let args = ["--yes", "--prefer-offline", &spec]
                .into_iter()
                .map(str::to_owned)
                .chain(package.args.iter().cloned())
                .collect();
            let install = (!npx_has_cached(host.npm_cache.as_deref(), std::slice::from_ref(&spec)))
                .then(|| {
                    Install::npx(agent, &version, npx.clone(), spec.clone(), last_good("npm"))
                });
            let typed = format!("npx --yes {spec}");
            return Ok(started(npx, args, &package.env, typed, install));
        }
        missing.push(format!(
            "{name} runs with `npx`, which is not on PATH; install Node.js"
        ));
    }
    if let Some(package) = &distribution.uvx {
        if let Some(uvx) = host.find("uvx") {
            let (spec, version) = pinned(package, pin, version, "==");
            // uvx asks the package index again after a few minutes, even for
            // an exact version, and fails when it cannot reach it. The install
            // step has everything downloaded by the time this runs.
            let args = ["--offline", &spec]
                .into_iter()
                .map(str::to_owned)
                .chain(package.args.iter().cloned())
                .collect();
            let install = Install::uvx(
                agent,
                &version,
                uvx.clone(),
                spec.clone(),
                last_good("pypi"),
            );
            let typed = format!("uvx {spec}");
            return Ok(started(uvx, args, &package.env, typed, Some(install)));
        }
        missing.push(format!(
            "{name} runs with `uvx`, which is not on PATH; install uv (https://docs.astral.sh/uv)"
        ));
    }
    anyhow::bail!(
        "{}. You can also {install_hint}, or set `command` under [acp_adapters.{id}]",
        missing.join(". ")
    )
}

/// `package` and its version, moved to the release `pin` when one is set.
/// `separator` stands between a package's name and its version.
fn pinned(
    package: &PackageTarget,
    pin: Option<&str>,
    version: &str,
    separator: &str,
) -> (String, String) {
    let Some(pin) = pin else {
        return (package.package.clone(), version.to_owned());
    };
    let name = package_name(&package.package);
    (format!("{name}{separator}{pin}"), pin.to_owned())
}

/// A package spec without its version: `@scope/name@1.0.0` or `name==1.0.0`.
pub(super) fn package_name(spec: &str) -> &str {
    let scoped = usize::from(spec.starts_with('@'));
    match spec[scoped..].find(['@', '=']) {
        Some(index) => &spec[..scoped + index],
        None => spec,
    }
}

/// How to sign in, using the `program` the user can type here. A downloaded
/// agent is not on `PATH`, so its own instructions would not work as written.
fn auth_hint(agent: &CatalogAgent, program: &str) -> String {
    match agent.id.as_str() {
        "goose" => format!(
            "Run `{program} configure` in another terminal to choose a provider and its credentials."
        ),
        "kimi-code" => format!("Run `{program} login` in another terminal."),
        "mistral-vibe" => {
            format!("Run `{program} --setup` in another terminal, or set MISTRAL_API_KEY.")
        }
        "unreal-agent" => "Set OPENAI_API_KEY and restart Nori, or choose another provider with UNREAL_HARNESS_LLM_PROVIDER: https://github.com/tilework-tech/unreal-agent-acp#providers".to_owned(),
        _ => agent
            .website
            .as_ref()
            .or(agent.repository.as_ref())
            .map(|page| format!("See {page} for how to sign in to {}.", agent.name))
            .unwrap_or_default(),
    }
}
