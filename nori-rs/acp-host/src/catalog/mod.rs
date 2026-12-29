//! ACP agents described by registry metadata instead of code.
//!
//! An entry has the shape of the official ACP registry (`FORMAT.md` in
//! `agentclientprotocol/registry`): an ID, a version, and where to get the
//! agent as platform archives, an npm package, or a PyPI package. One launcher
//! handles every entry:
//!
//! 1. [`launch()`] picks the user's own program on `PATH`, else the
//!    distribution that fits this machine. It touches no network.
//! 2. [`make_ready`] downloads what that launch still needs.
//!
//! `featured.json` holds the entries Nori ships with, so they work before any
//! registry has been read.

mod archive;
mod install;
mod local;
mod platform;
mod registered;
mod resolve;
mod stand_in;

use std::collections::BTreeMap;
use std::sync::LazyLock;

use anyhow::Context;
use anyhow::Result;
use serde::Deserialize;
use serde::Serialize;

pub(crate) use install::Install;
pub use install::make_ready;
pub(crate) use install::run as run_install;
pub use platform::target_for;
pub(crate) use registered::agent_config;
pub(crate) use registered::agents;
pub(crate) use registered::id_of_alias;
pub(crate) use registered::registered;
pub use resolve::CatalogLaunch;
pub use resolve::Host;
pub use resolve::launch;

/// One agent, as an ACP registry entry describes it. Fields Nori does not use
/// are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogAgent {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    pub distribution: Distribution,
}

/// Where to get an agent. An entry has at least one form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Distribution {
    /// Archives by platform target, for example `linux-x86_64-musl`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub binary: BTreeMap<String, BinaryTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npx: Option<PackageTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uvx: Option<PackageTarget>,
}

/// An archive (or a bare executable) for one platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinaryTarget {
    pub archive: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The program inside the archive.
    pub cmd: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

/// A package with its version, run by `npx` or `uvx`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageTarget {
    pub package: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl CatalogAgent {
    /// Read one registry entry. Entries come from the network, and their ID,
    /// version and program become file paths, so anything that could leave
    /// the agent's cache folder is an error.
    pub fn from_registry_entry(entry: serde_json::Value) -> Result<Self> {
        let agent: Self = serde_json::from_value(entry).context("not an ACP registry entry")?;
        let id = &agent.id;
        anyhow::ensure!(
            id.starts_with(|c: char| c.is_ascii_lowercase())
                && id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "invalid agent ID {id:?}"
        );
        anyhow::ensure!(
            agent.version.starts_with(|c: char| c.is_ascii_digit())
                && agent
                    .version
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-+_".contains(c)),
            "{id}: invalid version {:?}",
            agent.version
        );
        anyhow::ensure!(
            !agent.name.trim().is_empty() && !agent.name.contains(char::is_control),
            "{id}: invalid name"
        );
        let Distribution { binary, npx, uvx } = &agent.distribution;
        anyhow::ensure!(
            !binary.is_empty() || npx.is_some() || uvx.is_some(),
            "{id}: no distribution"
        );
        for (platform, target) in binary {
            archive::program_path(&target.cmd).with_context(|| format!("{id}: {platform}"))?;
            archive::checked_url(&target.archive).with_context(|| format!("{id}: {platform}"))?;
        }
        for package in [npx, uvx].into_iter().flatten() {
            // A leading dash would be read as an option of the package runner.
            anyhow::ensure!(
                !package.package.starts_with('-')
                    && !package.package.is_empty()
                    && !package.package.contains(char::is_whitespace),
                "{id}: invalid package {:?}",
                package.package
            );
        }
        Ok(agent)
    }
}

/// The agents Nori ships with, whether or not a registry was ever read.
pub fn featured() -> &'static [CatalogAgent] {
    static FEATURED: LazyLock<Vec<CatalogAgent>> = LazyLock::new(|| {
        #[derive(Deserialize)]
        struct Bundled {
            agents: Vec<serde_json::Value>,
        }
        #[expect(
            clippy::expect_used,
            reason = "the bundled file is part of the program and covered by tests"
        )]
        let bundled: Bundled =
            serde_json::from_str(include_str!("featured.json")).expect("bundled agents parse");
        bundled
            .agents
            .into_iter()
            .filter_map(|entry| {
                CatalogAgent::from_registry_entry(entry)
                    .inspect_err(|error| tracing::error!("bundled agent: {error:#}"))
                    .ok()
            })
            .collect()
    });
    &FEATURED
}
