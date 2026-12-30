//! The catalog on disk: the official ACP registry as last downloaded, merged
//! with the entries Nori ships.
//!
//! The file keeps registry entries as published, so a later Nori can read
//! fields this one ignores. It is replaced only by an answer that is a usable
//! registry, so it is always the last good one.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use futures::StreamExt;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use url::Url;

use super::CatalogAgent;
use super::archive;
use super::featured;
use super::identity;

const REGISTRY_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const UNREAL_RELEASE_URL: &str =
    "https://api.github.com/repos/tilework-tech/unreal-agent-acp/releases/latest";
/// Reads the registry from another address, such as a company mirror.
pub const REGISTRY_URL_ENV: &str = "NORI_ACP_REGISTRY_URL";
/// The registry collects new releases every hour.
const FRESH_FOR: Duration = Duration::from_secs(60 * 60);
/// A start waits this long for the registry, then uses the catalog it has.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(4);
/// After a failed attempt, how long starts do not wait for another.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);
/// The registry is about 80 KB.
const MAX_ANSWER_BYTES: usize = 16 * 1024 * 1024;

/// Where the catalog comes from.
#[derive(Debug, Clone)]
pub struct Sources {
    pub registry: Url,
    /// The GitHub API address of Unreal Agent's latest release. The official
    /// registry does not list that agent.
    pub unreal_release: Option<Url>,
}

impl Sources {
    fn from_env() -> Result<Self> {
        match std::env::var(REGISTRY_URL_ENV) {
            Ok(url) if !url.is_empty() => Ok(Self {
                registry: archive::checked_url(&url)
                    .with_context(|| format!("{REGISTRY_URL_ENV} is not usable"))?,
                // Another registry decides alone what it offers.
                unreal_release: None,
            }),
            _ => Ok(Self {
                registry: Url::parse(REGISTRY_URL)?,
                unreal_release: Some(Url::parse(UNREAL_RELEASE_URL)?),
            }),
        }
    }
}

/// The catalog file and the addresses that refresh it.
#[derive(Debug, Clone)]
pub struct CatalogStore {
    file: PathBuf,
    sources: Sources,
}

#[derive(Debug, Serialize, Deserialize)]
struct Saved {
    /// Unix seconds.
    fetched_at: i64,
    /// Entries as published.
    agents: Vec<Value>,
}

/// The file as last read, so that asking for the catalog is cheap.
struct Loaded {
    file: PathBuf,
    /// Change time and size of the file; `None` while it does not exist.
    stamp: Option<(SystemTime, u64)>,
    fetched_at: Option<i64>,
    agents: Vec<Arc<CatalogAgent>>,
}

static LOADED: RwLock<Option<Loaded>> = RwLock::new(None);

impl CatalogStore {
    pub fn new(file: PathBuf, sources: Sources) -> Self {
        Self { file, sources }
    }

    /// The catalog of this Nori home.
    pub fn current() -> Result<Self> {
        Ok(Self::new(catalog_file()?, Sources::from_env()?))
    }

    /// Every agent that needs no code in Nori: the ones Nori ships with first,
    /// then the registry's, each once and under Nori's ID for it.
    pub fn agents(&self) -> Vec<Arc<CatalogAgent>> {
        agents_in(&self.file)
    }

    /// When the registry was last downloaded.
    pub fn fetched_at(&self) -> Option<SystemTime> {
        with_loaded(&self.file, |loaded| loaded.fetched_at)
            .and_then(|seconds| u64::try_from(seconds).ok())
            .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds))
    }

    /// Whether the registry was downloaded longer ago than `age`, or never.
    /// A time in the future, from a clock that was wrong, counts as old.
    pub fn is_older_than(&self, age: Duration) -> bool {
        self.fetched_at()
            .and_then(|fetched| fetched.elapsed().ok())
            .is_none_or(|elapsed| elapsed > age)
    }

    /// Download the registry and make it the catalog. On an error the catalog
    /// stays as it was.
    pub async fn refresh(&self, timeout: Duration) -> Result<()> {
        self.refresh_if_older_than(Duration::ZERO, timeout).await
    }

    /// [`Self::refresh`], unless the catalog is newer than `age` by the time it
    /// is this caller's turn. Never takes longer than `timeout`.
    pub async fn refresh_if_older_than(&self, age: Duration, timeout: Duration) -> Result<()> {
        // One download at a time; the file is also shared with other processes,
        // which is safe because it is replaced in one step.
        static REFRESHING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let refresh = async {
            let _refreshing = REFRESHING.lock().await;
            if age == Duration::ZERO || self.is_older_than(age) {
                self.download_catalog(timeout).await?;
            }
            Ok(())
        };
        tokio::time::timeout(timeout, refresh)
            .await
            .with_context(|| format!("no answer after {}s", timeout.as_secs()))?
    }

    async fn download_catalog(&self, timeout: Duration) -> Result<()> {
        let registry = &self.sources.registry;
        let unreal = async {
            let url = self.sources.unreal_release.as_ref()?;
            latest_unreal_release(url, timeout)
                .await
                .inspect_err(|error| tracing::info!("Unreal Agent release: {error:#}"))
                .ok()
        };
        let (agents, unreal) = tokio::join!(download_registry(registry, timeout), unreal);
        let mut agents =
            agents.with_context(|| format!("Could not read the agent registry at {registry}"))?;
        let is_unreal = |entry: &Value| {
            entry["id"]
                .as_str()
                .is_some_and(|id| matches!(id, "unreal-agent" | "unreal-agent-acp"))
        };
        if !agents.iter().any(is_unreal) {
            let known = || read(&self.file)?.agents.into_iter().find(is_unreal);
            agents.extend(unreal.or_else(known));
        }
        let saved = Saved {
            fetched_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs() as i64),
            agents,
        };
        write(&self.file, &saved).with_context(|| format!("save {}", self.file.display()))
    }
}

/// Look for a newer version of `entry`, or for an agent the catalog does not
/// have, before starting it. Failing to is not an error: the catalog on disk
/// works. The user's own program does not depend on the registry.
pub(crate) async fn refresh_before_launch(entry: Option<&CatalogAgent>) {
    static FAILED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let uses_own_program = entry
        .zip(super::Host::current().ok())
        .is_some_and(|(entry, host)| super::local::find(entry, &host.path).is_some());
    let failed_lately = || {
        FAILED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some_and(|failed| failed.elapsed() < RETRY_AFTER)
    };
    if uses_own_program || failed_lately() {
        return;
    }
    let refreshed = async {
        CatalogStore::current()?
            .refresh_if_older_than(FRESH_FOR, LAUNCH_TIMEOUT)
            .await
    };
    if let Err(error) = refreshed.await {
        tracing::info!("using the agent catalog on disk: {error:#}");
        *FAILED.lock().unwrap_or_else(PoisonError::into_inner) = Some(std::time::Instant::now());
    }
}

fn catalog_file() -> Result<PathBuf> {
    Ok(nori_config::find_nori_home()?
        .join("acp-agents")
        .join("registry.json"))
}

/// The catalog agents of this Nori home; see [`CatalogStore::agents`].
pub(crate) fn agents() -> Vec<Arc<CatalogAgent>> {
    agents_in(&catalog_file().unwrap_or_default())
}

fn agents_in(file: &Path) -> Vec<Arc<CatalogAgent>> {
    with_loaded(file, |loaded| loaded.agents.clone())
}

/// Read `file` again only when it changed, also when another process did it.
fn with_loaded<T>(file: &Path, read_from: impl Fn(&Loaded) -> T) -> T {
    let stamp = std::fs::metadata(file)
        .and_then(|metadata| Ok((metadata.modified()?, metadata.len())))
        .ok();
    let is_fresh = |loaded: &&Loaded| loaded.file == file && loaded.stamp == stamp;
    if let Some(loaded) = LOADED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(is_fresh)
    {
        return read_from(loaded);
    }
    let saved = read(file);
    let loaded = Loaded {
        file: file.to_owned(),
        stamp,
        fetched_at: saved.as_ref().map(|saved| saved.fetched_at),
        agents: merge(saved.map(|saved| saved.agents).unwrap_or_default()),
    };
    let value = read_from(&loaded);
    *LOADED.write().unwrap_or_else(PoisonError::into_inner) = Some(loaded);
    value
}

fn read(file: &Path) -> Option<Saved> {
    let bytes = std::fs::read(file).ok()?;
    serde_json::from_slice(&bytes)
        .inspect_err(|error| tracing::warn!("{}: {error}", file.display()))
        .ok()
}

fn write(file: &Path, saved: &Saved) -> Result<()> {
    let folder = file.parent().context("the catalog file has no folder")?;
    std::fs::create_dir_all(folder)?;
    let mut partial = tempfile::NamedTempFile::new_in(folder)?;
    serde_json::to_writer(&mut partial, saved)?;
    partial.persist(file)?;
    Ok(())
}

/// Featured agents, then registry agents by ID. A featured agent takes the
/// registry's entry when that is newer than the one Nori shipped with.
fn merge(entries: Vec<Value>) -> Vec<Arc<CatalogAgent>> {
    let mut published: Vec<CatalogAgent> = Vec::new();
    for entry in entries {
        match CatalogAgent::from_registry_entry(entry) {
            Ok(agent) => {
                if let Some(agent) = identity::adopt(agent)
                    && published.iter().all(|known| known.id != agent.id)
                {
                    published.push(agent);
                }
            }
            Err(error) => tracing::debug!("skipped a registry entry: {error:#}"),
        }
    }
    published.sort_by(|left, right| left.id.cmp(&right.id));
    let mut agents: Vec<Arc<CatalogAgent>> = Vec::new();
    for bundled in featured() {
        let newer = published
            .iter()
            .position(|agent| agent.id == bundled.id)
            .map(|index| published.remove(index))
            .filter(|agent| version(agent) > version(bundled));
        agents.push(Arc::new(newer.unwrap_or_else(|| bundled.clone())));
    }
    agents.extend(published.into_iter().map(Arc::new));
    agents
}

fn version(agent: &CatalogAgent) -> Option<semver::Version> {
    semver::Version::parse(&agent.version).ok()
}

/// The entries of the registry at `url`, once it proved to be a usable v1
/// registry.
async fn download_registry(url: &Url, timeout: Duration) -> Result<Vec<Value>> {
    #[derive(Deserialize)]
    struct Registry {
        version: String,
        agents: Vec<Value>,
    }
    let Registry { version, agents } = serde_json::from_slice(&download(url, timeout).await?)
        .context("the answer is not an ACP registry")?;
    anyhow::ensure!(
        version.split('.').next() == Some("1"),
        "registry format {version} is newer than this Nori reads"
    );
    anyhow::ensure!(
        agents
            .iter()
            .any(|entry| CatalogAgent::from_registry_entry(entry.clone()).is_ok()),
        "the registry lists no agent this Nori can use"
    );
    Ok(agents)
}

/// A registry entry for Unreal Agent's latest release: the bundled entry with
/// that release's version, archives and checksums.
async fn latest_unreal_release(url: &Url, timeout: Duration) -> Result<Value> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
        digest: Option<String>,
    }
    let release: Release = serde_json::from_slice(&download(url, timeout).await?)
        .context("the answer is not a GitHub release")?;
    let mut entry = featured()
        .iter()
        .find(|agent| agent.id == "unreal-agent")
        .context("Unreal Agent is not bundled")?
        .clone();
    entry.version = release.tag_name.trim_start_matches('v').to_owned();
    entry.distribution.binary.retain(|_, target| {
        let name = target.archive.rsplit('/').next().unwrap_or_default();
        let Some(asset) = release.assets.iter().find(|asset| asset.name == name) else {
            return false;
        };
        target.archive.clone_from(&asset.browser_download_url);
        target.sha256 = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .map(str::to_owned);
        true
    });
    let entry = serde_json::to_value(entry)?;
    CatalogAgent::from_registry_entry(entry.clone())?;
    Ok(entry)
}

async fn download(url: &Url, timeout: Duration) -> Result<Vec<u8>> {
    let response = super::install::client(url)?
        .get(url.clone())
        .timeout(timeout)
        .send()
        .await?
        .error_for_status()?;
    let mut body = response.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = body.next().await {
        bytes.extend_from_slice(&chunk?);
        anyhow::ensure!(
            bytes.len() <= MAX_ANSWER_BYTES,
            "the answer is larger than {MAX_ANSWER_BYTES} bytes"
        );
    }
    Ok(bytes)
}
