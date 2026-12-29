//! Downloading an agent's archive: what is checked, what is kept, and what
//! still works without a network. Archives and the server are synthetic.
#![cfg(unix)]
#![allow(clippy::expect_used)]

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use nori_acp_host::catalog::CatalogAgent;
use nori_acp_host::catalog::Host;
use nori_acp_host::catalog::launch;
use nori_acp_host::catalog::make_ready;
use pretty_assertions::assert_eq;
use serde_json::json;
use sha2::Digest;
use tempfile::TempDir;
use wiremock::Mock;
use wiremock::MockServer;
use wiremock::ResponseTemplate;
use wiremock::matchers::any;
use wiremock::matchers::path;

const PROGRAM: &[u8] = b"#!/bin/sh\necho ready\n";

fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (name, contents) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(contents.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, name, *contents)
            .expect("append");
    }
    builder.into_inner().expect("tar")
}

fn tar_gz(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&tar(files)).expect("gzip");
    encoder.finish().expect("gzip")
}

fn tar_bz2(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
    encoder.write_all(&tar(files)).expect("bzip2");
    encoder.finish().expect("bzip2")
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, contents) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("zip entry");
        writer.write_all(contents).expect("zip contents");
    }
    writer.finish().expect("zip").into_inner()
}

fn sha256(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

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

    async fn serve(&self, file: &str, body: Vec<u8>) {
        Mock::given(path(format!("/{file}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(&self.server)
            .await;
    }

    async fn go_offline(&self) {
        self.server.reset().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(503))
            .mount(&self.server)
            .await;
    }

    fn host(&self) -> Host {
        Host {
            path: self.home.path().join("empty-bin").into_os_string(),
            target: Some("linux-x86_64".into()),
            agents_dir: self.home.path().join("acp-agents"),
            npm_cache: None,
        }
    }

    fn agent(&self, version: &str, file: &str, cmd: &str, digest: Option<String>) -> CatalogAgent {
        let mut target = json!({
            "archive": format!("{}/{file}", self.server.uri()),
            "cmd": cmd,
            "args": ["acp"],
        });
        if let Some(digest) = digest {
            target["sha256"] = digest.into();
        }
        CatalogAgent::from_registry_entry(json!({
            "id": "maple", "name": "Maple", "version": version, "description": "d",
            "distribution": {"binary": {"linux-x86_64": target}}
        }))
        .expect("valid entry")
    }

    /// Launch `agent` as a session start does; returns the command that would
    /// run and what the user was told.
    async fn start(&self, agent: &CatalogAgent) -> anyhow::Result<(String, Vec<String>)> {
        let told = Mutex::new(Vec::new());
        let mut launch = launch(agent, None, &self.host())?;
        make_ready(&mut launch, &|notice| {
            told.lock().expect("notices").push(notice);
        })
        .await?;
        Ok((launch.command, told.into_inner().expect("notices")))
    }

    /// Everything left in the agent's cache folder.
    fn leftovers(&self) -> Vec<String> {
        std::fs::read_dir(self.home.path().join("acp-agents/maple"))
            .map(|entries| {
                entries
                    .map(|entry| {
                        entry
                            .expect("entry")
                            .file_name()
                            .to_string_lossy()
                            .into_owned()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn run(command: &str) -> String {
    let output = std::process::Command::new(command)
        .output()
        .expect("the downloaded program runs");
    String::from_utf8(output.stdout).expect("utf-8")
}

#[tokio::test]
async fn every_registry_archive_format_becomes_a_program_that_runs() {
    let files: &[(&str, &[u8])] = &[("pkg/maple", PROGRAM), ("pkg/data.txt", b"data")];
    for (file, body, cmd) in [
        ("maple.tar.gz", tar_gz(files), "./pkg/maple"),
        ("maple.tgz", tar_gz(files), "./pkg/maple"),
        ("maple.tar.bz2", tar_bz2(files), "./pkg\\maple"),
        ("maple.tbz2", tar_bz2(files), "pkg/maple"),
        ("maple.zip", zip(files), "./pkg/maple"),
        ("maple-linux", PROGRAM.to_vec(), "./maple"),
    ] {
        let fixture = Fixture::new().await;
        let agent = fixture.agent("1.0.0", file, cmd, Some(sha256(&body).to_uppercase()));
        fixture.serve(file, body).await;

        let (command, _) = fixture.start(&agent).await.expect("installs");

        assert_eq!(run(&command), "ready\n", "{file}");
    }
}

#[tokio::test]
async fn a_downloaded_version_is_reused_without_the_network() {
    let fixture = Fixture::new().await;
    let body = tar_gz(&[("maple", PROGRAM)]);
    let agent = fixture.agent("1.0.0", "maple.tar.gz", "./maple", Some(sha256(&body)));
    fixture.serve("maple.tar.gz", body).await;

    let (first, told) = fixture.start(&agent).await.expect("installs");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("Downloading Maple 1.0.0 from 127.0.0.1"));

    fixture.go_offline().await;
    let (second, told) = fixture.start(&agent).await.expect("runs offline");
    assert_eq!((second, told), (first, Vec::<String>::new()));
}

#[tokio::test]
async fn an_update_that_cannot_be_downloaded_leaves_the_previous_version_running() {
    let fixture = Fixture::new().await;
    let body = tar_gz(&[("maple", PROGRAM)]);
    let old = fixture.agent("1.0.0", "maple.tar.gz", "./maple", Some(sha256(&body)));
    fixture.serve("maple.tar.gz", body).await;
    let (old_command, _) = fixture.start(&old).await.expect("installs");

    fixture.go_offline().await;
    let new = fixture.agent("1.1.0", "maple-1.1.tar.gz", "./maple", None);
    let (command, told) = fixture.start(&new).await.expect("falls back");

    assert_eq!(command, old_command);
    let last = told.last().expect("the fallback is announced");
    assert!(last.contains("1.1.0") && last.contains("1.0.0"), "{last}");
}

#[tokio::test]
async fn a_download_that_does_not_match_its_checksum_is_not_kept_or_replaced_by_an_old_version() {
    let fixture = Fixture::new().await;
    let body = tar_gz(&[("maple", PROGRAM)]);
    let good = fixture.agent("1.0.0", "maple.tar.gz", "./maple", Some(sha256(&body)));
    fixture.serve("maple.tar.gz", body.clone()).await;
    fixture.start(&good).await.expect("installs");
    let before = fixture.leftovers();

    let tampered = fixture.agent("1.1.0", "maple-1.1.tar.gz", "./maple", Some("0".repeat(64)));
    fixture.serve("maple-1.1.tar.gz", body).await;
    let error = fixture.start(&tampered).await.expect_err("refused");

    assert!(format!("{error:#}").contains("checksum"), "{error:#}");
    assert_eq!(fixture.leftovers(), before);
}

#[tokio::test]
async fn a_failed_first_download_names_the_agent_the_address_and_the_reason() {
    let fixture = Fixture::new().await;
    let agent = fixture.agent("1.0.0", "maple.tar.gz", "./maple", None);

    let error = format!("{:#}", fixture.start(&agent).await.expect_err("404"));

    for part in ["Maple 1.0.0", "maple.tar.gz", "404"] {
        assert!(error.contains(part), "{part} missing from {error}");
    }
}

#[tokio::test]
async fn an_archive_without_the_program_is_refused_and_not_kept() {
    let fixture = Fixture::new().await;
    let body = tar_gz(&[("README", b"hello")]);
    let agent = fixture.agent("1.0.0", "maple.tar.gz", "./maple", Some(sha256(&body)));
    fixture.serve("maple.tar.gz", body).await;

    let error = format!("{:#}", fixture.start(&agent).await.expect_err("refused"));

    assert!(error.contains("maple"), "{error}");
    assert_eq!(fixture.leftovers(), Vec::<String>::new());
}

/// An archive of links, each a name and what it points at, then files.
fn tar_gz_with_links(links: &[(&str, &Path)], files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (name, target) in links {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_cksum();
        builder
            .append_link(&mut header, name, target)
            .expect("link");
    }
    for (name, contents) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(contents.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, name, *contents)
            .expect("append");
    }
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder
        .write_all(&builder.into_inner().expect("tar"))
        .expect("gzip");
    encoder.finish().expect("gzip")
}

#[tokio::test]
async fn an_archive_cannot_write_through_a_link_to_another_folder() {
    let fixture = Fixture::new().await;
    let outside = fixture.home.path().join("outside");
    std::fs::create_dir(&outside).expect("outside");
    let body = tar_gz_with_links(
        &[("link", &outside)],
        &[("maple", PROGRAM), ("link/planted", b"evil")],
    );
    let agent = fixture.agent("1.0.0", "maple.tar.gz", "./maple", Some(sha256(&body)));
    fixture.serve("maple.tar.gz", body).await;

    fixture.start(&agent).await.expect_err("refused");

    assert!(!outside.join("planted").exists());
}

#[tokio::test]
async fn an_archive_cannot_name_a_program_outside_itself() {
    let fixture = Fixture::new().await;
    let outside = fixture.home.path().join("outside-program");
    std::fs::write(&outside, PROGRAM).expect("outside program");
    let body = tar_gz_with_links(&[("maple", &outside)], &[]);
    let agent = fixture.agent("1.0.0", "maple.tar.gz", "./maple", Some(sha256(&body)));
    fixture.serve("maple.tar.gz", body).await;

    let error = fixture.start(&agent).await.expect_err("refused");

    assert!(format!("{error:#}").contains("does not contain the program"));
}

#[tokio::test]
async fn sessions_that_start_together_share_one_complete_install() {
    let fixture = Fixture::new().await;
    let body = tar_gz(&[("maple", PROGRAM)]);
    let agent = fixture.agent("1.0.0", "maple.tar.gz", "./maple", Some(sha256(&body)));
    fixture.serve("maple.tar.gz", body).await;

    let (first, second) = tokio::join!(fixture.start(&agent), fixture.start(&agent));

    let (first, second) = (first.expect("first").0, second.expect("second").0);
    assert_eq!(first, second);
    assert_eq!(run(&first), "ready\n");
    assert_eq!(fixture.leftovers().len(), 1, "{:?}", fixture.leftovers());
    assert!(Path::new(&first).exists());
}

/// A stand-in package runner: logs its arguments, and succeeds only when
/// `works` matches them.
fn package_runner(fixture: &Fixture, name: &str, works: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = fixture.home.path().join("runner-bin");
    std::fs::create_dir_all(&bin).expect("bin");
    let log = fixture.home.path().join("runner.log");
    let program = bin.join(name);
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in {works}) exit 0;; esac\necho 'no such release' >&2\nexit 1\n",
            log.display()
        ),
    )
    .expect("runner");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    log
}

async fn start_package(
    fixture: &Fixture,
    distribution: serde_json::Value,
) -> (anyhow::Result<()>, Vec<String>) {
    let agent = CatalogAgent::from_registry_entry(json!({
        "id": "birch", "name": "Birch", "version": "2.0.0", "description": "d",
        "distribution": distribution,
    }))
    .expect("valid entry");
    let host = Host {
        path: fixture.home.path().join("runner-bin").into_os_string(),
        npm_cache: Some(fixture.home.path().join("npm")),
        ..fixture.host()
    };
    let mut launch = launch(&agent, None, &host).expect("launches");
    let told = Mutex::new(Vec::new());
    let result = make_ready(&mut launch, &|notice| {
        told.lock().expect("notices").push(notice);
    })
    .await;
    (result, told.into_inner().expect("notices"))
}

#[tokio::test]
async fn a_python_agent_is_downloaded_only_when_uv_does_not_have_it() {
    let uvx = json!({"uvx": {"package": "birch==2.0.0"}});

    let cached = Fixture::new().await;
    let log = package_runner(&cached, "uvx", "--offline*");
    let (result, told) = start_package(&cached, uvx.clone()).await;
    result.expect("ready");
    assert_eq!(told, Vec::<String>::new());
    assert_eq!(
        std::fs::read_to_string(log).expect("log").lines().count(),
        1,
        "nothing is fetched"
    );

    let missing = Fixture::new().await;
    package_runner(&missing, "uvx", "--from*");
    let (result, told) = start_package(&missing, uvx).await;
    result.expect("ready");
    assert_eq!(told, vec!["Downloading Birch 2.0.0 from PyPI (birch)…"]);
}

#[tokio::test]
async fn a_package_that_cannot_be_downloaded_reports_what_the_runner_said() {
    let fixture = Fixture::new().await;
    package_runner(&fixture, "npx", "never");

    let (result, told) =
        start_package(&fixture, json!({"npx": {"package": "@trees/birch@2.0.0"}})).await;

    assert_eq!(
        told,
        vec!["Downloading Birch 2.0.0 from npm (@trees/birch)…"]
    );
    let error = format!("{:#}", result.expect_err("fails"));
    assert!(
        error.contains("Birch 2.0.0") && error.contains("no such release"),
        "{error}"
    );
}

/// A release the runner cannot fetch, after one it could.
#[tokio::test]
async fn a_package_update_that_cannot_be_downloaded_starts_the_previous_release() {
    for (runner, separator, works) in [
        ("npx", "@", "*birch@1.0.0*"),
        ("uvx", "==", "*birch==1.0.0*"),
    ] {
        let fixture = Fixture::new().await;
        package_runner(&fixture, runner, works);
        let host = Host {
            path: fixture.home.path().join("runner-bin").into_os_string(),
            npm_cache: Some(fixture.home.path().join("npm")),
            ..fixture.host()
        };
        let start = async |version: &str| {
            let agent = CatalogAgent::from_registry_entry(json!({
                "id": "birch", "name": "Birch", "version": version, "description": "d",
                "distribution": {(runner): {
                    "package": format!("birch{separator}{version}"), "args": ["acp"]}},
            }))
            .expect("valid entry");
            let told = Mutex::new(Vec::new());
            let mut launch = launch(&agent, None, &host).expect("launches");
            make_ready(&mut launch, &|notice| {
                told.lock().expect("notices").push(notice);
            })
            .await
            .expect("ready");
            (launch.args, told.into_inner().expect("notices"))
        };
        let (first, _) = start("1.0.0").await;

        let (update, told) = start("1.1.0").await;

        assert_eq!(update, first, "{runner}");
        let last = told.last().expect("the fallback is announced");
        assert!(last.contains("1.1.0") && last.contains("1.0.0"), "{last}");
    }
}

#[tokio::test]
async fn nothing_stands_in_for_a_pinned_release() {
    let fixture = Fixture::new().await;
    package_runner(&fixture, "npx", "*birch@1.0.0*");
    let host = Host {
        path: fixture.home.path().join("runner-bin").into_os_string(),
        npm_cache: Some(fixture.home.path().join("npm")),
        ..fixture.host()
    };
    let agent = CatalogAgent::from_registry_entry(json!({
        "id": "birch", "name": "Birch", "version": "1.0.0", "description": "d",
        "distribution": {"npx": {"package": "birch@1.0.0"}},
    }))
    .expect("valid entry");
    let mut current = launch(&agent, None, &host).expect("launches");
    make_ready(&mut current, &|_| {}).await.expect("ready");

    let mut pinned = launch(&agent, Some("0.9.0"), &host).expect("launches");

    make_ready(&mut pinned, &|_| {})
        .await
        .expect_err("the pinned release is not available");
}

#[tokio::test]
async fn a_damaged_install_is_replaced_by_the_next_start() {
    let fixture = Fixture::new().await;
    let body = tar_gz(&[("maple", PROGRAM), ("data", b"data")]);
    let agent = fixture.agent("1.0.0", "maple.tar.gz", "./maple", Some(sha256(&body)));
    fixture.serve("maple.tar.gz", body).await;
    let (command, _) = fixture.start(&agent).await.expect("installs");
    std::fs::remove_file(&command).expect("something removes the program");

    let (repaired, _) = fixture.start(&agent).await.expect("installs again");

    assert_eq!(repaired, command);
    assert_eq!(run(&repaired), "ready\n");
}

/// The hint names the program to run, which must be the one on disk.
#[tokio::test]
async fn the_sign_in_hint_follows_the_version_that_starts() {
    let fixture = Fixture::new().await;
    let body = tar_gz(&[("goose", PROGRAM)]);
    fixture.serve("goose.tar.gz", body.clone()).await;
    let goose = |version: &str, file: &str| {
        CatalogAgent::from_registry_entry(json!({
            "id": "goose", "name": "goose", "version": version, "description": "d",
            "distribution": {"binary": {"linux-x86_64": {
                "archive": format!("{}/{file}", fixture.server.uri()), "cmd": "./goose"}}},
        }))
        .expect("valid entry")
    };
    let mut old = launch(&goose("1.0.0", "goose.tar.gz"), None, &fixture.host()).expect("launches");
    make_ready(&mut old, &|_| {}).await.expect("installs");
    assert!(old.auth_hint.contains(&old.command), "{}", old.auth_hint);

    let mut new =
        launch(&goose("1.1.0", "missing.tar.gz"), None, &fixture.host()).expect("launches");
    make_ready(&mut new, &|_| {}).await.expect("falls back");

    assert_eq!(new.command, old.command);
    assert_eq!(new.auth_hint, old.auth_hint);
}
