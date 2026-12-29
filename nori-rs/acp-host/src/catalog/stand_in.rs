//! What starts when an update cannot be downloaded: the last version that was.
//!
//! A download that arrived but does not match its checksum is not such a case,
//! and nothing stands in for a release the user pinned.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

use anyhow::Result;

use super::archive;
use super::install::FILES;
use super::install::RECORD;
use super::install::Record;
use super::resolve::package_name;

/// After a failed update, how long the previous version starts without
/// another attempt.
const RETRY_UPDATE_AFTER: Duration = Duration::from_secs(300);

/// Folders whose download failed, and when.
static FAILED_UPDATES: LazyLock<Mutex<HashMap<PathBuf, Instant>>> = LazyLock::new(Mutex::default);

/// What to start instead of an update that could not be downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StandIn {
    Program { wanted: String, program: String },
    Package { wanted: String, spec: String },
}

impl StandIn {
    /// Point a launch at what stands in. The sign-in hint names the program or
    /// the package too.
    pub(crate) fn apply(self, command: &mut String, args: &mut [String], auth_hint: &mut String) {
        match self {
            StandIn::Program { wanted, program } => {
                *auth_hint = auth_hint.replace(&wanted, &program);
                *command = program;
            }
            StandIn::Package { wanted, spec } => {
                *auth_hint = auth_hint.replace(&wanted, &spec);
                for arg in args.iter_mut().filter(|arg| **arg == wanted) {
                    arg.clone_from(&spec);
                }
            }
        }
    }
}

fn failed_updates() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Instant>> {
    FAILED_UPDATES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn remember_failure(target: PathBuf) {
    failed_updates().insert(target, Instant::now());
}

pub(super) fn failed_lately(target: &Path) -> bool {
    failed_updates()
        .get(target)
        .is_some_and(|failed| failed.elapsed() < RETRY_UPDATE_AFTER)
}

/// The last package that was downloaded, when it is another release than `spec`.
fn older_package(last_good: &Path, spec: &str) -> Option<StandIn> {
    let last = std::fs::read_to_string(last_good).ok()?;
    (last != spec && package_name(&last) == package_name(spec)).then(|| StandIn::Package {
        wanted: spec.to_owned(),
        spec: last,
    })
}

/// [`older_package`], when fetching `spec` failed moments ago.
pub(super) fn recent_package(last_good: Option<&Path>, spec: &str) -> Option<StandIn> {
    let last_good = last_good?;
    failed_lately(&last_good.join(spec))
        .then(|| older_package(last_good, spec))
        .flatten()
}

/// Remember `spec` once it is downloaded, or fall back to the package that was
/// remembered before.
pub(super) fn package_or_last_good(
    fetched: Result<()>,
    last_good: Option<&Path>,
    spec: &str,
    notify: &(dyn Fn(String) + Send + Sync),
) -> Result<Option<StandIn>> {
    let Some(last_good) = last_good else {
        return fetched.map(|()| None);
    };
    let Err(error) = fetched else {
        let remembered = last_good
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(last_good, spec));
        if let Err(error) = remembered {
            tracing::warn!("could not write {}: {error}", last_good.display());
        }
        return Ok(None);
    };
    let Some(StandIn::Package { wanted, spec }) = older_package(last_good, spec) else {
        return Err(error);
    };
    tracing::warn!("{error:#}");
    remember_failure(last_good.join(&wanted));
    notify(format!(
        "Could not download {wanted}; starting {spec}, which is already downloaded."
    ));
    Ok(Some(StandIn::Package { wanted, spec }))
}

/// The most recently downloaded complete version other than `except`.
pub(super) fn previous_install(agent_dir: &Path, except: &str) -> Option<(Record, PathBuf)> {
    std::fs::read_dir(agent_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            name != except && !name.to_string_lossy().starts_with('.')
        })
        .filter_map(|entry| {
            let record = std::fs::read(entry.path().join(RECORD)).ok()?;
            let record: Record = serde_json::from_slice(&record).ok()?;
            let cmd = archive::program_path(record.cmd.to_str()?).ok()?;
            let program = entry.path().join(FILES).join(cmd);
            let installed = entry.metadata().ok()?.modified().ok()?;
            program.is_file().then_some((installed, record, program))
        })
        .max_by_key(|(installed, ..)| *installed)
        .map(|(_, record, program)| (record, program))
}
