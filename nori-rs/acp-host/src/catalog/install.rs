//! Downloading a catalog agent before its first start.
//!
//! An archive is kept per version in
//! `<agents_dir>/<id>/<version>-<hash of address and checksum>/`, with the
//! unpacked files under `files/` and what was installed in `install.json`.
//! The folder is prepared under a temporary name and renamed into place, so a
//! folder with its final name is always complete. npm and PyPI packages stay
//! in the caches of `npx` and `uvx`.

use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::Context;
use anyhow::Result;
use futures::StreamExt;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;
use tokio::io::AsyncWriteExt;
use url::Url;

use super::BinaryTarget;
use super::CatalogAgent;
use super::archive;
use super::resolve::CatalogLaunch;
use super::resolve::Host;
use super::resolve::package_name;
use super::stand_in;
use super::stand_in::StandIn;

/// Longest wait for a connection, and for more data on one.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
/// Several times the largest agent today.
const MAX_DOWNLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// A package runner reports no progress, so only its whole run is bounded.
const PACKAGE_TIMEOUT: Duration = Duration::from_secs(600);
/// Unfinished downloads older than this belong to no running process.
const ABANDONED_AFTER: Duration = Duration::from_secs(24 * 60 * 60);
const PARTIAL_PREFIX: &str = ".partial-";
pub(super) const RECORD: &str = "install.json";
pub(super) const FILES: &str = "files";

/// A download a launch still needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Install {
    /// The agent's name and version, for messages.
    label: String,
    notice: String,
    pub(super) source: InstallSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum InstallSource {
    Archive {
        url: String,
        sha256: Option<String>,
        cmd: PathBuf,
        /// All downloaded versions of this agent.
        agent_dir: PathBuf,
        /// This version's folder in `agent_dir`.
        folder: String,
        version: String,
    },
    /// `last_good` is a file that names the last package downloaded. A pinned
    /// release has none, because no other release may stand in for it.
    Npx {
        npx: String,
        spec: String,
        last_good: Option<PathBuf>,
    },
    Uvx {
        uvx: String,
        spec: String,
        last_good: Option<PathBuf>,
    },
}

/// `install.json`: what a version folder holds.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Record {
    pub(super) version: String,
    archive: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    pub(super) cmd: PathBuf,
}

/// The published checksum does not match the download. Running an older
/// version instead would hide that.
#[derive(Debug)]
struct ChecksumMismatch;

impl std::fmt::Display for ChecksumMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the download does not match its published checksum, so it was not installed")
    }
}

impl std::error::Error for ChecksumMismatch {}

impl Install {
    pub(super) fn archive(
        agent: &CatalogAgent,
        target: &BinaryTarget,
        host: &Host,
    ) -> Result<Self> {
        let url = archive::checked_url(&target.archive)?;
        let mut hasher = Sha256::new();
        hasher.update(target.archive.as_bytes());
        hasher.update([0]);
        hasher.update(target.sha256.as_deref().unwrap_or_default().as_bytes());
        hasher.update([0]);
        hasher.update(target.cmd.as_bytes());
        // Any of these can be corrected without a new version.
        let hash = hex(&hasher.finalize()[..4]);
        let label = format!("{} {}", agent.name, agent.version);
        let unchecked = if target.sha256.is_none() {
            " (upstream publishes no checksum)"
        } else {
            ""
        };
        Ok(Self {
            notice: format!("Downloading {label} from {}{unchecked}…", source_name(&url)),
            label,
            source: InstallSource::Archive {
                url: target.archive.clone(),
                sha256: target.sha256.clone(),
                cmd: archive::program_path(&target.cmd)?,
                agent_dir: host.agents_dir.join(&agent.id),
                folder: format!("{}-{hash}", agent.version),
                version: agent.version.clone(),
            },
        })
    }

    pub(super) fn npx(
        agent: &CatalogAgent,
        version: &str,
        npx: String,
        spec: String,
        last_good: Option<PathBuf>,
    ) -> Self {
        let label = format!("{} {version}", agent.name);
        Self {
            notice: format!("Downloading {label} from npm ({})…", package_name(&spec)),
            label,
            source: InstallSource::Npx {
                npx,
                spec,
                last_good,
            },
        }
    }

    pub(super) fn uvx(
        agent: &CatalogAgent,
        version: &str,
        uvx: String,
        spec: String,
        last_good: Option<PathBuf>,
    ) -> Self {
        let label = format!("{} {version}", agent.name);
        Self {
            notice: format!("Downloading {label} from PyPI ({})…", package_name(&spec)),
            label,
            source: InstallSource::Uvx {
                uvx,
                spec,
                last_good,
            },
        }
    }

    /// The program an archive install provides.
    pub(super) fn program(&self) -> PathBuf {
        match &self.source {
            InstallSource::Archive {
                agent_dir,
                folder,
                cmd,
                ..
            } => agent_dir.join(folder).join(FILES).join(cmd),
            InstallSource::Npx { npx, .. } => PathBuf::from(npx),
            InstallSource::Uvx { uvx, .. } => PathBuf::from(uvx),
        }
    }

    /// Whether the archive is already unpacked.
    pub(super) fn is_done(&self) -> bool {
        matches!(self.source, InstallSource::Archive { .. }) && self.program().is_file()
    }

    /// The notice a download will show, unless only `uvx` can tell whether
    /// there is anything to download.
    pub(super) fn expected_notice(&self) -> Option<String> {
        match self.source {
            InstallSource::Archive { .. } | InstallSource::Npx { .. } => Some(self.notice.clone()),
            InstallSource::Uvx { .. } => None,
        }
    }
}

/// Download what `launch` still needs, telling `notify` before anything is
/// fetched. When an update cannot be downloaded, the launch starts the last
/// version that was.
pub async fn make_ready(
    launch: &mut CatalogLaunch,
    notify: &(dyn Fn(String) + Send + Sync),
) -> Result<()> {
    if let Some(install) = launch.install.take()
        && let Some(stand_in) = run(&install, notify).await?
    {
        stand_in.apply(&mut launch.command, &mut launch.args, &mut launch.auth_hint);
    }
    launch.download_notice = None;
    Ok(())
}

/// Run `install`. Returns what to start instead when an older version stands in
/// for an update that could not be downloaded.
pub(crate) async fn run(
    install: &Install,
    notify: &(dyn Fn(String) + Send + Sync),
) -> Result<Option<StandIn>> {
    let stand_in_program = |path: PathBuf| StandIn::Program {
        wanted: install.program().to_string_lossy().into_owned(),
        program: path.to_string_lossy().into_owned(),
    };
    match &install.source {
        InstallSource::Archive {
            url,
            agent_dir,
            folder,
            version,
            ..
        } => {
            if install.is_done() {
                return Ok(None);
            }
            let previous = stand_in::previous_install(agent_dir, folder);
            let target = agent_dir.join(folder);
            if let Some((_, path)) = &previous
                && stand_in::failed_lately(&target)
            {
                return Ok(Some(stand_in_program(path.clone())));
            }
            notify(install.notice.clone());
            let error = match install_archive(install).await {
                Ok(()) => return Ok(None),
                Err(error) => {
                    error.context(format!("Could not download {} from {url}", install.label))
                }
            };
            match previous {
                Some((record, path)) if error.downcast_ref::<ChecksumMismatch>().is_none() => {
                    tracing::warn!("{error:#}");
                    stand_in::remember_failure(target);
                    notify(format!(
                        "Could not download version {version}; starting {}, which is already downloaded.",
                        record.version
                    ));
                    Ok(Some(stand_in_program(path)))
                }
                _ => Err(error),
            }
        }
        InstallSource::Npx {
            npx,
            spec,
            last_good,
        } => {
            if let Some(stand_in) = stand_in::recent_package(last_good.as_deref(), spec) {
                return Ok(Some(stand_in));
            }
            notify(install.notice.clone());
            // Fills the cache folder `npx <spec>` uses, without starting the agent.
            let args = [
                "--yes",
                "--prefer-offline",
                &format!("--package={spec}"),
                "--",
                "node",
                "-e",
                "0",
            ]
            .map(str::to_owned);
            let fetched = fetch_package(npx, &args)
                .await
                .with_context(|| format!("Could not download {} with npx", install.label));
            stand_in::package_or_last_good(fetched, last_good.as_deref(), spec, notify)
        }
        InstallSource::Uvx {
            uvx,
            spec,
            last_good,
        } => {
            let fetch = ["--from", spec, "python", "-c", ""].map(str::to_owned);
            let cached: Vec<String> = std::iter::once("--offline".to_owned())
                .chain(fetch.iter().cloned())
                .collect();
            if fetch_package(uvx, &cached).await.is_ok() {
                return stand_in::package_or_last_good(Ok(()), last_good.as_deref(), spec, notify);
            }
            if let Some(stand_in) = stand_in::recent_package(last_good.as_deref(), spec) {
                return Ok(Some(stand_in));
            }
            notify(install.notice.clone());
            let fetched = fetch_package(uvx, &fetch)
                .await
                .with_context(|| format!("Could not download {} with uvx", install.label));
            stand_in::package_or_last_good(fetched, last_good.as_deref(), spec, notify)
        }
    }
}

async fn install_archive(install: &Install) -> Result<()> {
    let InstallSource::Archive {
        url,
        sha256,
        cmd,
        agent_dir,
        folder,
        version,
    } = install.source.clone()
    else {
        return Ok(());
    };
    std::fs::create_dir_all(&agent_dir)
        .with_context(|| format!("create {}", agent_dir.display()))?;
    remove_abandoned(&agent_dir);
    // Dropped, and so deleted, on every way out except success.
    let partial = tempfile::Builder::new()
        .prefix(PARTIAL_PREFIX)
        .tempdir_in(&agent_dir)
        .with_context(|| format!("create a folder in {}", agent_dir.display()))?;
    let address = archive::checked_url(&url)?;
    let download = partial.path().join("download");
    let digest = fetch(&address, &download).await?;
    if sha256
        .as_ref()
        .is_some_and(|expected| !expected.eq_ignore_ascii_case(&digest))
    {
        return Err(ChecksumMismatch.into());
    }
    tokio::task::spawn_blocking(move || {
        let files = partial.path().join(FILES);
        std::fs::create_dir(&files)?;
        archive::unpack(&download, &address, &files, &cmd)?;
        std::fs::remove_file(&download)?;
        let record = Record {
            version,
            archive: url,
            sha256,
            cmd,
        };
        std::fs::write(
            partial.path().join(RECORD),
            serde_json::to_vec_pretty(&record)?,
        )?;
        let target = agent_dir.join(folder);
        // Another process may have installed the same version first. A folder
        // without its program is damaged and makes way for the new one.
        if target.exists() {
            if target.join(FILES).join(&record.cmd).is_file() {
                return Ok(());
            }
            std::fs::remove_dir_all(&target)
                .with_context(|| format!("replace the damaged {}", target.display()))?;
        }
        match std::fs::rename(partial.path(), &target) {
            Ok(()) => {
                // The folder has moved, so there is nothing left to delete.
                let _ = partial.keep();
                Ok(())
            }
            Err(_) if target.join(FILES).join(&record.cmd).is_file() => Ok(()),
            Err(error) => {
                Err(error).with_context(|| format!("move the download to {}", target.display()))
            }
        }
    })
    .await
    .context("the unpacking task stopped")?
}

/// An HTTP client for `url` and what it redirects to.
pub(super) fn client(url: &Url) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("nori-cli/", env!("CARGO_PKG_VERSION")))
        // Redirects must stay on HTTPS too.
        .https_only(!archive::is_this_machine(url))
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL_TIMEOUT)
        .build()
        .context("prepare the download")
}

/// Save `url` to `file` and return its SHA-256.
async fn fetch(url: &Url, file: &Path) -> Result<String> {
    let response = client(url)?
        .get(url.clone())
        .send()
        .await?
        .error_for_status()?;
    let mut hasher = Sha256::new();
    let mut output = tokio::fs::File::create(file).await?;
    let mut body = response.bytes_stream();
    let mut received = 0;
    while let Some(chunk) = body.next().await {
        let chunk = chunk?;
        received += chunk.len() as u64;
        anyhow::ensure!(
            received <= MAX_DOWNLOAD_BYTES,
            "the download is larger than {MAX_DOWNLOAD_BYTES} bytes"
        );
        hasher.update(&chunk);
        output.write_all(&chunk).await?;
    }
    output.flush().await?;
    Ok(hex(&hasher.finalize()))
}

/// Run a package runner so that it downloads a package and exits.
async fn fetch_package(program: &str, args: &[String]) -> Result<()> {
    let output = tokio::process::Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(PACKAGE_TIMEOUT, output)
        .await
        .with_context(|| format!("no result after {}s", PACKAGE_TIMEOUT.as_secs()))??;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("npm notice"))
        .collect();
    let tail = lines[lines.len().saturating_sub(6)..].join("\n");
    anyhow::bail!("{}: {tail}", output.status)
}

fn remove_abandoned(agent_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(agent_dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let abandoned = entry
            .file_name()
            .to_string_lossy()
            .starts_with(PARTIAL_PREFIX)
            && entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| {
                    modified
                        .elapsed()
                        .is_ok_and(|elapsed| elapsed > ABANDONED_AFTER)
                });
        if abandoned && let Err(error) = std::fs::remove_dir_all(entry.path()) {
            tracing::warn!("could not remove an unfinished download: {error}");
        }
    }
}

/// Where a download comes from, short enough for a status line.
fn source_name(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    let owner_and_repository = url
        .path_segments()
        .filter(|_| host == "github.com")
        .map(|segments| segments.take(2).collect::<Vec<_>>().join("/"));
    match owner_and_repository {
        Some(path) => format!("{host}/{path}"),
        None => host.to_owned(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
