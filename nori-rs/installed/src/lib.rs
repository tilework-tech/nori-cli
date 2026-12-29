//! Install tracking for nori-cli
//!
//! This crate tracks CLI installation lifecycle state in
//! `$NORI_HOME/.nori-install.json` and provides authenticated product analytics
//! for meaningful agent sessions.
//!
//! # Usage
//!
//! Call `track_launch()` early in the CLI startup:
//!
//! ```ignore
//! use nori_installed::track_launch;
//! use std::path::Path;
//!
//! // Non-blocking, fire-and-forget
//! track_launch(Path::new("/home/user/.nori/cli"));
//! ```

mod analytics;
mod detection;
mod nori_tv;
mod state;

pub use analytics::ANALYTICS_OPT_OUT_ENV;
pub use analytics::AnalyticsReporter;
pub use analytics::SessionMode;
pub use analytics::is_ci_env;
pub use detection::detect_install_source;
pub use detection::generate_client_id;
pub use nori_tv::load_nori_tv_offer;
pub use nori_tv::nori_tv_offered;
pub use state::InstallSource;
pub use state::InstallState;
pub use state::read_install_state;
pub use state::write_install_state;

use chrono::Duration;
use chrono::Utc;
use std::path::Path;
use tracing::debug;
use uuid::Uuid;

const LEGACY_CLIENT_ID: &str = "nori-cli";

/// The current CLI version from Cargo.toml
pub const CLI_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Result of tracking a launch
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchEvent {
    /// First time installation
    AppInstall,
    /// Version was upgraded
    AppUpdate { previous_version: String },
    /// Start of a CLI session
    SessionStart,
    /// User returned after churn
    UserResurrected,
}

/// Track a CLI launch. Call this early in main().
///
/// This function spawns a background task to:
/// 1. Read or create the install state file
/// 2. Determine if this is a first install, upgrade, or normal session
/// 3. Update the state file
///
/// The function returns immediately and never blocks startup.
/// All errors are silently logged at debug level.
pub fn track_launch(nori_home: &Path) {
    let nori_home = nori_home.to_path_buf();
    tokio::spawn(async move {
        if let Err(e) = track_launch_inner(&nori_home).await {
            debug!("Install tracking failed: {e}");
        }
    });
}

/// Internal implementation of launch tracking
async fn track_launch_inner(nori_home: &Path) -> anyhow::Result<Vec<LaunchEvent>> {
    let now = Utc::now();
    let current_version = CLI_VERSION;
    let install_source = detect_install_source();
    let client_id = generate_client_id();

    // Read existing state or treat missing/corrupt file as first install
    let existing_state = read_install_state(nori_home);

    let (events, new_state) = match existing_state {
        None => {
            // First install
            debug!("First install detected, creating install state");
            let state = InstallState::new_first_install(
                client_id,
                current_version.to_string(),
                install_source,
                now,
            );
            (
                vec![LaunchEvent::AppInstall, LaunchEvent::SessionStart],
                state,
            )
        }
        Some(mut state) => {
            if should_rotate_client_id(&state.client_id) {
                state.client_id = generate_client_id();
            }

            let resurrected = is_resurrected(&state, now);
            let mut events = Vec::new();

            if is_version_change(current_version, &state.installed_version) {
                // Version change (upgrade or downgrade)
                let previous = state.installed_version.clone();
                debug!(
                    "Version change detected: {} -> {}",
                    previous, current_version
                );
                state.record_upgrade(current_version.to_string(), install_source, now);
                events.push(LaunchEvent::AppUpdate {
                    previous_version: previous,
                });
            } else {
                // Normal session
                state.record_session(now);
            }

            if resurrected {
                events.push(LaunchEvent::UserResurrected);
            }

            events.push(LaunchEvent::SessionStart);

            (events, state)
        }
    };

    // Write updated state
    write_install_state(nori_home, &new_state).await?;

    debug!("Install tracking complete: {events:?}");

    Ok(events)
}

/// Synchronous version of launch tracking for testing
///
/// This is mainly useful for unit tests where we want to verify
/// the tracking behavior without async runtime complexity.
#[doc(hidden)]
pub fn track_launch_sync(nori_home: &Path) -> anyhow::Result<LaunchEvent> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let events = rt.block_on(track_launch_inner(nori_home))?;
    Ok(events.last().cloned().unwrap_or(LaunchEvent::SessionStart))
}

/// An RFC 9562 UUID (versions 1-8), the only shape the analytics ingress
/// accepts as a `client_id`. Older installs stored raw hash bytes.
fn is_valid_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|uuid| {
        uuid.get_variant() == uuid::Variant::RFC4122 && (1..=8).contains(&uuid.get_version_num())
    })
}

fn should_rotate_client_id(value: &str) -> bool {
    value == LEGACY_CLIENT_ID || !is_valid_uuid(value)
}

fn is_version_change(current_version: &str, installed_version: &str) -> bool {
    current_version != installed_version
}

fn is_resurrected(state: &InstallState, now: chrono::DateTime<Utc>) -> bool {
    let diff = now - state.last_launched_at;
    diff > Duration::days(30)
}

/// Read the install state, writing a fresh one (with a new anonymous
/// `client_id`) when none exists yet or its id is not a UUID. `nori exec`
/// never runs launch tracking, so its first session lands here.
pub(crate) fn ensure_install_state(nori_home: &Path) -> Option<InstallState> {
    match read_install_state(nori_home) {
        Some(state) if !should_rotate_client_id(&state.client_id) => Some(state),
        existing => {
            let mut state = existing.unwrap_or_else(new_install_state);
            state.client_id = generate_client_id();
            write_install_state_blocking(nori_home, &state).ok()?;
            Some(state)
        }
    }
}

fn new_install_state() -> InstallState {
    InstallState::new_first_install(
        generate_client_id(),
        CLI_VERSION.to_string(),
        detect_install_source(),
        Utc::now(),
    )
}

/// Turn product analytics off (or back on) durably, creating the install
/// state if launch tracking has not written it yet.
pub fn set_opt_out(nori_home: &Path, opt_out: bool) -> anyhow::Result<()> {
    let mut state = read_install_state(nori_home).unwrap_or_else(new_install_state);
    state.opt_out = opt_out;
    write_install_state_blocking(nori_home, &state)
}

fn write_install_state_blocking(nori_home: &Path, state: &InstallState) -> anyhow::Result<()> {
    let path = state::install_state_path(nori_home);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, format!("{}\n", serde_json::to_string_pretty(state)?))?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use semver::Version;
    use std::fs;
    use tempfile::TempDir;

    fn setup_temp_home() -> TempDir {
        tempfile::tempdir().expect("failed to create temp dir")
    }

    fn track_launch_events(nori_home: &Path) -> Vec<LaunchEvent> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime build failed");
        rt.block_on(track_launch_inner(nori_home))
            .expect("tracking failed")
    }

    #[test]
    fn test_first_install() {
        let temp_home = setup_temp_home();

        let events = track_launch_events(temp_home.path());

        assert_eq!(
            events,
            vec![LaunchEvent::AppInstall, LaunchEvent::SessionStart]
        );

        // Verify state file was created
        let state = read_install_state(temp_home.path()).expect("state should exist");
        assert_eq!(state.installed_version, CLI_VERSION);
        assert!(Uuid::parse_str(&state.client_id).is_ok());
        assert!(!state.opt_out);
    }

    #[test]
    fn test_normal_session() {
        let temp_home = setup_temp_home();

        // First launch
        let event1 = track_launch_events(temp_home.path());
        assert_eq!(
            event1,
            vec![LaunchEvent::AppInstall, LaunchEvent::SessionStart]
        );

        // Second launch - should be a normal session
        let event2 = track_launch_events(temp_home.path());

        assert_eq!(event2, vec![LaunchEvent::SessionStart]);
    }

    #[test]
    fn test_version_upgrade() {
        let temp_home = setup_temp_home();

        // Create a state file with an older version
        let now = Utc::now();
        let old_version = match Version::parse(CLI_VERSION) {
            Ok(mut current) => {
                if current.major > 0 {
                    current.major -= 1;
                    current.minor = 0;
                    current.patch = 0;
                    current.to_string()
                } else if current.minor > 0 {
                    current.minor -= 1;
                    current.patch = 0;
                    current.to_string()
                } else if current.patch > 0 {
                    current.patch -= 1;
                    current.to_string()
                } else {
                    "0.0.0-alpha".to_string()
                }
            }
            Err(_) => "0.0.0".to_string(),
        };
        let old_state = InstallState::new_first_install(
            generate_client_id(),
            old_version.clone(),
            InstallSource::Npm,
            now,
        );

        // Write the old state
        let state_path = temp_home.path().join(".nori-install.json");
        let json = serde_json::to_string_pretty(&old_state).expect("serialize failed");
        fs::write(&state_path, format!("{json}\n")).expect("write failed");

        // Track launch with current version
        let events = track_launch_events(temp_home.path());

        assert_eq!(
            events,
            vec![
                LaunchEvent::AppUpdate {
                    previous_version: old_version,
                },
                LaunchEvent::SessionStart
            ]
        );

        // Verify state was updated
        let state = read_install_state(temp_home.path()).expect("state should exist");
        assert_eq!(state.installed_version, CLI_VERSION);
    }

    #[test]
    fn test_corrupt_file_treated_as_first_install() {
        let temp_home = setup_temp_home();

        // Write corrupt JSON
        let state_path = temp_home.path().join(".nori-install.json");
        fs::write(&state_path, "not valid json {{{").expect("write failed");

        // Should treat as first install
        let events = track_launch_events(temp_home.path());
        assert_eq!(
            events,
            vec![LaunchEvent::AppInstall, LaunchEvent::SessionStart]
        );

        // Verify state was recreated
        let state = read_install_state(temp_home.path()).expect("state should exist");
        assert_eq!(state.installed_version, CLI_VERSION);
    }

    #[test]
    fn test_client_id_persisted() {
        let temp_home = setup_temp_home();

        // First launch
        track_launch_events(temp_home.path());
        let state1 = read_install_state(temp_home.path()).expect("state should exist");

        // Second launch
        track_launch_events(temp_home.path());
        let state2 = read_install_state(temp_home.path()).expect("state should exist");

        // Client ID should remain the same
        assert_eq!(state1.client_id, state2.client_id);
    }

    #[test]
    fn test_first_installed_at_immutable() {
        let temp_home = setup_temp_home();

        // First launch
        track_launch_events(temp_home.path());
        let state1 = read_install_state(temp_home.path()).expect("state should exist");
        let first_installed = state1.first_installed_at;

        // Second launch
        track_launch_events(temp_home.path());
        let state2 = read_install_state(temp_home.path()).expect("state should exist");

        // first_installed_at should not change
        assert_eq!(state2.first_installed_at, first_installed);
    }

    #[test]
    fn test_last_launched_at_updated() {
        let temp_home = setup_temp_home();

        // First launch
        track_launch_events(temp_home.path());
        let state1 = read_install_state(temp_home.path()).expect("state should exist");

        // Small delay to ensure different timestamp
        std::thread::sleep(std::time::Duration::from_millis(10));

        // Second launch
        track_launch_events(temp_home.path());
        let state2 = read_install_state(temp_home.path()).expect("state should exist");

        // last_launched_at should be updated
        assert!(state2.last_launched_at >= state1.last_launched_at);
    }

    #[test]
    fn test_creates_directory_if_missing() {
        let temp_home = setup_temp_home();
        let nested_home = temp_home.path().join("nested").join("dir");

        // Directory doesn't exist yet
        assert!(!nested_home.exists());

        // Track launch should create it
        let events = track_launch_events(&nested_home);
        assert_eq!(
            events,
            vec![LaunchEvent::AppInstall, LaunchEvent::SessionStart]
        );

        // Verify directory and file were created
        assert!(nested_home.exists());
        assert!(read_install_state(&nested_home).is_some());
    }

    #[test]
    fn test_version_downgrade_triggers_app_update() {
        let temp_home = setup_temp_home();

        // Create a state file with a HIGHER version than CLI_VERSION (simulating downgrade)
        let now = Utc::now();
        let future_version = "999.0.0".to_string();
        let old_state = InstallState::new_first_install(
            generate_client_id(),
            future_version.clone(),
            InstallSource::Npm,
            now,
        );

        // Write the state with "future" version
        let state_path = temp_home.path().join(".nori-install.json");
        let json = serde_json::to_string_pretty(&old_state).expect("serialize failed");
        fs::write(&state_path, format!("{json}\n")).expect("write failed");

        // Track launch with current (lower) version - should detect as version change
        let events = track_launch_events(temp_home.path());

        // Should emit AppUpdate event for downgrade, just like upgrade
        assert_eq!(
            events,
            vec![
                LaunchEvent::AppUpdate {
                    previous_version: future_version,
                },
                LaunchEvent::SessionStart
            ]
        );

        // Verify state was updated to current version
        let state = read_install_state(temp_home.path()).expect("state should exist");
        assert_eq!(state.installed_version, CLI_VERSION);
    }

    #[test]
    fn test_migrates_legacy_v1_state() {
        let temp_home = setup_temp_home();

        let legacy_json = r#"{
            "schema_version": 1,
            "client_id": "nori-cli",
            "user_id": "sha256:legacy",
            "first_installed_at": "2025-01-15T10:30:00Z",
            "last_updated_at": "2025-01-20T14:22:00Z",
            "last_launched_at": "2025-01-21T09:00:00Z",
            "installed_version": "0.0.0",
            "install_source": "npm"
        }"#;

        let state_path = temp_home.path().join(".nori-install.json");
        fs::write(&state_path, format!("{legacy_json}\n")).expect("write failed");

        track_launch_events(temp_home.path());

        let state = read_install_state(temp_home.path()).expect("state should exist");
        assert!(Uuid::parse_str(&state.client_id).is_ok());
        assert_ne!(state.client_id, LEGACY_CLIENT_ID);

        let contents = fs::read_to_string(&state_path).expect("read failed");
        assert!(!contents.contains("\"user_id\""));
    }

    #[test]
    fn test_user_resurrection_emits_multiple_events() {
        let temp_home = setup_temp_home();

        // Create state with last_launched_at > 30 days ago
        let now = Utc::now();
        let last_launch = now - Duration::days(45);
        let mut state = InstallState::new_first_install(
            generate_client_id(),
            CLI_VERSION.to_string(),
            InstallSource::Npm,
            last_launch - Duration::days(60), // installed 105 days ago
        );
        state.last_launched_at = last_launch;

        // Write the old state
        let state_path = temp_home.path().join(".nori-install.json");
        let json = serde_json::to_string_pretty(&state).expect("serialize failed");
        fs::write(&state_path, format!("{json}\n")).expect("write failed");

        // Track launch - should emit both UserResurrected and SessionStart
        let events = track_launch_events(temp_home.path());

        assert_eq!(
            events,
            vec![LaunchEvent::UserResurrected, LaunchEvent::SessionStart],
            "User returning after 30+ days should trigger both resurrection and session events"
        );

        // Verify state was updated with current timestamp
        let updated_state = read_install_state(temp_home.path()).expect("state should exist");
        assert!(
            updated_state.last_launched_at > last_launch,
            "last_launched_at should be updated"
        );
    }

    #[test]
    fn test_upgrade_with_resurrection_emits_three_events() {
        let temp_home = setup_temp_home();

        // Create state with old version AND last_launched_at > 30 days ago
        let now = Utc::now();
        let last_launch = now - Duration::days(45);
        let old_version = "0.0.1".to_string();
        let mut state = InstallState::new_first_install(
            generate_client_id(),
            old_version.clone(),
            InstallSource::Npm,
            last_launch - Duration::days(60),
        );
        state.last_launched_at = last_launch;

        let state_path = temp_home.path().join(".nori-install.json");
        let json = serde_json::to_string_pretty(&state).expect("serialize failed");
        fs::write(&state_path, format!("{json}\n")).expect("write failed");

        // Track launch - should emit AppUpdate, UserResurrected, and SessionStart
        let events = track_launch_events(temp_home.path());

        assert_eq!(
            events,
            vec![
                LaunchEvent::AppUpdate {
                    previous_version: old_version,
                },
                LaunchEvent::UserResurrected,
                LaunchEvent::SessionStart
            ],
            "Upgrade after 30+ days should trigger update, resurrection, and session events"
        );
    }
}
