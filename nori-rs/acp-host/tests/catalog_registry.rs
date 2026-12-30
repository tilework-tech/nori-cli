//! The agent catalog: what the official registry adds, how its IDs meet
//! Nori's own, and what is left when the network is not there. The registry
//! and its server are synthetic.
#![allow(clippy::expect_used)]

use std::time::Duration;

use nori_acp_host::catalog::CatalogAgent;
use nori_acp_host::catalog::CatalogStore;
use nori_acp_host::catalog::Sources;
use nori_acp_host::catalog::featured;
use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;
use wiremock::Mock;
use wiremock::MockServer;
use wiremock::ResponseTemplate;
use wiremock::matchers::path;

const TIMEOUT: Duration = Duration::from_secs(5);

struct Fixture {
    server: MockServer,
    home: TempDir,
}

impl Fixture {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            home: TempDir::new().expect("home"),
        }
    }

    fn store(&self) -> CatalogStore {
        CatalogStore::new(
            self.home.path().join("acp-agents/registry.json"),
            Sources {
                registry: format!("{}/registry.json", self.server.uri())
                    .parse()
                    .expect("url"),
                unreal_release: Some(
                    format!("{}/releases/latest", self.server.uri())
                        .parse()
                        .expect("url"),
                ),
            },
        )
    }

    async fn publish(&self, file: &str, response: ResponseTemplate) {
        Mock::given(path(format!("/{file}")))
            .respond_with(response)
            .mount(&self.server)
            .await;
    }

    async fn publish_registry(&self, agents: Vec<Value>) {
        self.publish(
            "registry.json",
            ResponseTemplate::new(200)
                .set_body_json(json!({"version": "1.0.0", "agents": agents, "extensions": []})),
        )
        .await;
    }
}

fn entry(id: &str, name: &str, version: &str) -> Value {
    json!({
        "id": id, "name": name, "version": version, "description": format!("{name} agent"),
        "authors": ["Tree Works"], "license": "MIT",
        "icon": "https://example.com/icon.svg",
        "distribution": {"npx": {"package": format!("@trees/{id}@{version}"), "args": ["acp"]}},
    })
}

fn ids(store: &CatalogStore) -> Vec<String> {
    store
        .agents()
        .iter()
        .map(|agent| agent.id.clone())
        .collect()
}

fn find(store: &CatalogStore, id: &str) -> CatalogAgent {
    store
        .agents()
        .iter()
        .find(|agent| agent.id == id)
        .unwrap_or_else(|| panic!("{id} is in the catalog"))
        .as_ref()
        .clone()
}

fn featured_ids() -> Vec<String> {
    featured().iter().map(|agent| agent.id.clone()).collect()
}

#[tokio::test]
async fn before_any_download_the_catalog_is_the_featured_agents() {
    let fixture = Fixture::new().await;

    assert_eq!(ids(&fixture.store()), featured_ids());
    assert_eq!(fixture.store().fetched_at(), None);
}

/// Several registry entries are agents Nori has under another ID, and the
/// registry's `gemini` is not the agent Nori calls `gemini`.
#[tokio::test]
async fn registry_entries_meet_nori_ids_by_what_the_agent_is() {
    let fixture = Fixture::new().await;
    fixture
        .publish_registry(vec![
            entry("antigravity-acp", "Google Antigravity", "1.6.2"),
            entry("birch", "Birch", "0.4.0"),
            entry("claude-acp", "Claude Agent", "1.0.0"),
            entry("codex-acp", "Codex", "1.0.0"),
            entry("cursor", "Cursor", "2026.12.23"),
            entry("gemini", "Gemini CLI", "0.74.1"),
            entry("grok-build", "Grok Build", "1.0.0"),
            entry("kimi", "Kimi CLI (Legacy)", "1.52.0"),
            entry("kimi-code", "Kimi Code", "99.0.0"),
            entry("opencode", "OpenCode", "2.0.0"),
            entry("opencode-v2", "OpenCode (legacy ID)", "2.0.0"),
            entry("pi-acp", "pi ACP", "0.0.36"),
        ])
        .await;
    let store = fixture.store();

    store.refresh(TIMEOUT).await.expect("refreshes");

    let mut expected = featured_ids();
    expected.extend(["birch".into(), "gemini-cli".into(), "kimi".into()]);
    assert_eq!(ids(&store), expected);
    assert_eq!(find(&store, "gemini-cli").name, "Gemini CLI");
    assert_eq!(find(&store, "kimi").name, "Kimi CLI (Legacy)");
    assert!(store.fetched_at().is_some());
}

#[tokio::test]
async fn a_featured_agent_follows_the_newer_of_the_registry_and_this_nori() {
    let fixture = Fixture::new().await;
    fixture
        .publish_registry(vec![
            entry("goose", "goose", "999.0.0"),
            entry("kimi-code", "Kimi Code", "0.0.1"),
        ])
        .await;
    let store = fixture.store();
    let bundled_kimi = find(&store, "kimi-code");

    store.refresh(TIMEOUT).await.expect("refreshes");

    assert_eq!(find(&store, "goose").version, "999.0.0");
    assert_eq!(find(&store, "kimi-code"), bundled_kimi);
}

#[tokio::test]
async fn the_last_good_catalog_survives_an_outage_and_a_restart() {
    let fixture = Fixture::new().await;
    fixture
        .publish_registry(vec![entry("birch", "Birch", "0.4.0")])
        .await;
    fixture.store().refresh(TIMEOUT).await.expect("refreshes");
    fixture.server.reset().await;

    let restarted = fixture.store();
    let error = restarted
        .refresh(TIMEOUT)
        .await
        .expect_err("server is down");

    assert!(format!("{error:#}").contains("404"), "{error:#}");
    assert_eq!(find(&restarted, "birch").version, "0.4.0");
}

#[tokio::test]
async fn an_answer_that_is_not_a_v1_registry_does_not_replace_the_catalog() {
    let agents = vec![entry("birch", "Birch", "0.4.0")];
    for bad in [
        ResponseTemplate::new(200).set_body_string("<html>Sign in to the network</html>"),
        ResponseTemplate::new(200).set_body_json(json!({"version": "1.0.0", "agents": []})),
        ResponseTemplate::new(200).set_body_json(json!({"version": "2.0.0", "agents": agents})),
        ResponseTemplate::new(200).set_body_json(json!({"agents": [{"id": "../birch"}]})),
    ] {
        let fixture = Fixture::new().await;
        fixture.publish_registry(agents.clone()).await;
        let store = fixture.store();
        store.refresh(TIMEOUT).await.expect("refreshes");
        fixture.server.reset().await;
        fixture.publish("registry.json", bad).await;

        store.refresh(TIMEOUT).await.expect_err("refused");

        assert_eq!(find(&store, "birch").version, "0.4.0");
    }
}

#[tokio::test]
async fn one_unusable_entry_does_not_hide_the_others() {
    let fixture = Fixture::new().await;
    let mut escaping = entry("cedar", "Cedar", "1.0.0");
    escaping["distribution"] = json!({"binary": {"linux-x86_64": {
        "archive": "https://example.com/cedar.tar.gz", "cmd": "../../cedar"}}});
    fixture
        .publish_registry(vec![
            escaping,
            json!({"id": "elm", "name": "Elm", "version": "1.0.0", "distribution": {"future": {}}}),
            entry("fir", "Fir", "1.9.0-preview.1"),
            entry("birch", "Birch", "0.4.0"),
        ])
        .await;
    let store = fixture.store();

    store.refresh(TIMEOUT).await.expect("refreshes");

    let mut expected = featured_ids();
    expected.push("birch".into());
    assert_eq!(ids(&store), expected);
}

/// Unreal Agent is not in the official registry, so its newest release comes
/// from its own repository.
#[tokio::test]
async fn unreal_agent_follows_its_latest_release() {
    let fixture = Fixture::new().await;
    fixture
        .publish_registry(vec![entry("birch", "Birch", "0.4.0")])
        .await;
    let asset = |name: &str, digest: Option<String>| {
        json!({
            "name": name,
            "browser_download_url": format!("https://github.com/tilework-tech/unreal-agent-acp/releases/download/v0.9.0/{name}"),
            "digest": digest,
        })
    };
    let digest = "ab".repeat(32);
    fixture
        .publish(
            "releases/latest",
            ResponseTemplate::new(200).set_body_json(json!({
                "tag_name": "v0.9.0", "prerelease": false, "draft": false,
                "assets": [
                    asset("SHA256SUMS", None),
                    asset("unreal-agent-acp-linux-x86_64.tar.gz", Some(format!("sha256:{digest}"))),
                ],
            })),
        )
        .await;
    let store = fixture.store();

    store.refresh(TIMEOUT).await.expect("refreshes");

    let unreal = find(&store, "unreal-agent");
    assert_eq!(unreal.version, "0.9.0");
    let targets: Vec<(&str, &str, Option<&str>)> = unreal
        .distribution
        .binary
        .iter()
        .map(|(platform, target)| {
            (
                platform.as_str(),
                target.archive.as_str(),
                target.sha256.as_deref(),
            )
        })
        .collect();
    let archive = "https://github.com/tilework-tech/unreal-agent-acp/releases/download/v0.9.0/unreal-agent-acp-linux-x86_64.tar.gz";
    assert_eq!(
        targets,
        vec![
            ("linux-x86_64", archive, Some(digest.as_str())),
            ("linux-x86_64-musl", archive, Some(digest.as_str())),
        ],
        "only the platforms this release has"
    );

    // A later outage of the release page alone keeps what is known.
    fixture.server.reset().await;
    fixture
        .publish_registry(vec![entry("birch", "Birch", "0.5.0")])
        .await;
    store.refresh(TIMEOUT).await.expect("the registry answers");
    assert_eq!(find(&store, "birch").version, "0.5.0");
    assert_eq!(find(&store, "unreal-agent").version, "0.9.0");
}

/// A start has a few seconds for the registry, also while something else is
/// waiting for a registry that hangs.
#[tokio::test]
async fn waiting_for_another_refresh_counts_towards_the_time_limit() {
    let fixture = Fixture::new().await;
    fixture
        .publish(
            "registry.json",
            ResponseTemplate::new(200).set_delay(Duration::from_secs(30)),
        )
        .await;
    let store = fixture.store();
    let patient = store.clone();
    let slow = tokio::spawn(async move { patient.refresh(Duration::from_secs(20)).await });
    while fixture
        .server
        .received_requests()
        .await
        .expect("requests")
        .is_empty()
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let started = std::time::Instant::now();
    store
        .refresh_if_older_than(Duration::from_secs(60), Duration::from_millis(500))
        .await
        .expect_err("the registry hangs");

    assert!(started.elapsed() < Duration::from_secs(5));
    slow.abort();
}

#[tokio::test]
async fn a_catalog_another_start_just_downloaded_is_not_downloaded_again() {
    let fixture = Fixture::new().await;
    fixture
        .publish_registry(vec![entry("birch", "Birch", "0.4.0")])
        .await;
    let store = fixture.store();
    let start = || store.refresh_if_older_than(Duration::from_secs(60), TIMEOUT);

    let (first, second) = tokio::join!(start(), start());

    first.and(second).expect("both have the catalog");
    let asked = fixture.server.received_requests().await.expect("requests");
    let registry_reads = asked
        .iter()
        .filter(|request| request.url.path() == "/registry.json")
        .count();
    assert_eq!(registry_reads, 1);
}
