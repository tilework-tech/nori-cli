//! How an agent described by registry metadata becomes a launch command:
//! the program on `PATH` first, then the distribution that fits the machine.
#![cfg(unix)]
#![allow(clippy::expect_used)]

use std::path::Path;
use std::path::PathBuf;

use nori_acp_host::catalog::CatalogAgent;
use nori_acp_host::catalog::CatalogLaunch;
use nori_acp_host::catalog::Host;
use nori_acp_host::catalog::launch;
use nori_acp_host::catalog::target_for;
use pretty_assertions::assert_eq;
use serde_json::json;
use tempfile::TempDir;

/// A machine with its own `PATH` folder and agent cache.
struct Machine {
    root: TempDir,
    target: &'static str,
}

impl Machine {
    fn new() -> Self {
        let root = TempDir::new().expect("machine root");
        std::fs::create_dir(root.path().join("bin")).expect("bin folder");
        std::fs::create_dir(root.path().join("later-bin")).expect("second bin folder");
        Self {
            root,
            target: "linux-x86_64",
        }
    }

    fn on(target: &'static str) -> Self {
        Self {
            target,
            ..Self::new()
        }
    }

    fn install(&self, folder: &str, program: &str, contents: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = self.root.path().join(folder).join(program);
        std::fs::write(&path, contents).expect("write program");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("make executable");
        path.to_string_lossy().into_owned()
    }

    fn program(&self, name: &str) -> String {
        self.install("bin", name, "#!/bin/sh\n")
    }

    fn host(&self) -> Host {
        Host {
            path: std::env::join_paths([
                self.root.path().join("bin"),
                self.root.path().join("later-bin"),
            ])
            .expect("PATH"),
            target: Some(self.target.to_owned()),
            agents_dir: self.agents_dir(),
            npm_cache: Some(self.root.path().join("npm")),
        }
    }

    fn agents_dir(&self) -> PathBuf {
        self.root.path().join("acp-agents")
    }

    fn launch(&self, agent: &CatalogAgent) -> CatalogLaunch {
        launch(agent, None, &self.host()).expect("agent launches")
    }

    fn refusal(&self, agent: &CatalogAgent) -> String {
        format!(
            "{:#}",
            launch(agent, None, &self.host()).expect_err("agent cannot launch")
        )
    }
}

fn agent(value: serde_json::Value) -> CatalogAgent {
    CatalogAgent::from_registry_entry(value).expect("valid entry")
}

fn featured(id: &str) -> CatalogAgent {
    nori_acp_host::catalog::featured()
        .iter()
        .find(|agent| agent.id == id)
        .unwrap_or_else(|| panic!("{id} is featured"))
        .clone()
}

fn command_line(launch: &CatalogLaunch) -> Vec<String> {
    std::iter::once(launch.command.clone())
        .chain(launch.args.clone())
        .collect()
}

#[test]
fn a_featured_agent_on_path_runs_with_its_upstream_arguments_and_no_download() {
    for (id, program, args) in [
        ("goose", "goose", vec!["acp"]),
        ("kimi-code", "kimi", vec!["acp"]),
        ("mistral-vibe", "vibe-acp", vec![]),
        ("unreal-agent", "unreal-agent-acp", vec![]),
    ] {
        let machine = Machine::new();
        let path = machine.program(program);

        let launch = machine.launch(&featured(id));

        let expected: Vec<String> = std::iter::once(path)
            .chain(args.into_iter().map(str::to_owned))
            .collect();
        assert_eq!(command_line(&launch), expected, "{id}");
        assert!(!launch.needs_download(), "{id}");
        assert_eq!(launch.download_notice, None, "{id}");
    }
}

#[test]
fn an_installed_agent_runs_even_where_upstream_publishes_no_build() {
    let machine = Machine::on("windows-aarch64");
    let path = machine.program("unreal-agent-acp");

    assert_eq!(
        command_line(&machine.launch(&featured("unreal-agent"))),
        vec![path]
    );
}

/// Kimi Code and the archived Python Kimi CLI both install `kimi`.
#[test]
fn each_kimi_generation_runs_only_its_own_program() {
    let legacy_script = "#!/usr/bin/python3\nfrom kimi_cli.__main__ import main\n";
    let new_script = "#!/usr/bin/env node\nimport './kimi.mjs';\n";
    let legacy = agent(json!({
        "id": "kimi", "name": "Kimi CLI (Legacy)", "version": "1.52.0", "description": "d",
        "distribution": {"binary": {"linux-x86_64": {
            "archive": "https://example.com/kimi.tar.gz", "cmd": "./kimi", "args": ["acp"]}}}
    }));
    let machine = Machine::new();
    let npx = machine.program("npx");
    let legacy_path = machine.install("bin", "kimi", legacy_script);

    assert_eq!(machine.launch(&legacy).command, legacy_path);
    assert_eq!(
        machine.launch(&featured("kimi-code")).command,
        npx,
        "the legacy program must not stand in for Kimi Code"
    );

    let new_path = machine.install("later-bin", "kimi", new_script);
    assert_eq!(
        machine.launch(&featured("kimi-code")).command,
        new_path,
        "Kimi Code is found behind the legacy program"
    );
    assert_eq!(machine.launch(&legacy).command, legacy_path);

    std::fs::remove_file(&legacy_path).expect("remove legacy program");
    let launch = machine.launch(&legacy);
    assert!(
        launch.needs_download(),
        "Kimi Code must not stand in for the legacy CLI: {}",
        launch.command
    );
}

/// A widely used database migration tool is also called `goose`.
#[test]
fn an_unrelated_program_with_the_agents_name_is_passed_over() {
    let machine = Machine::new();
    let mut migration_tool = vec![0; 3 * 1024 * 1024];
    migration_tool.extend(b".gopclntab");
    let path = machine.program("goose");
    std::fs::write(&path, migration_tool).expect("write the migration tool");

    let launch = machine.launch(&featured("goose"));
    assert!(launch.needs_download(), "ran {}", launch.command);

    let agent = machine.install("later-bin", "goose", "the agent");
    assert_eq!(machine.launch(&featured("goose")).command, agent);
}

/// `agent` on PATH is Cursor's, whatever another entry calls its program.
#[test]
fn a_program_name_that_says_nothing_is_not_looked_up() {
    let entry = agent(json!({
        "id": "oak", "name": "Oak", "version": "1.0.0", "description": "d",
        "distribution": {"binary": {"linux-x86_64": {
            "archive": "https://example.com/oak.tar.gz", "cmd": "./agent"}}}
    }));
    let machine = Machine::new();
    machine.program("agent");

    assert!(machine.launch(&entry).needs_download());
}

#[test]
fn without_a_local_program_the_archive_for_this_machine_is_downloaded() {
    for (target, file) in [
        ("linux-x86_64", "vibe-acp-linux-x86_64"),
        ("darwin-aarch64", "vibe-acp-darwin-aarch64"),
    ] {
        let machine = Machine::on(target);
        let vibe = featured("mistral-vibe");

        let launch = machine.launch(&vibe);

        assert!(launch.needs_download());
        assert!(
            Path::new(&launch.command).starts_with(machine.agents_dir().join("mistral-vibe")),
            "{}",
            launch.command
        );
        assert_eq!(
            launch.download_notice,
            Some(format!(
                "Downloading Mistral Vibe {} from github.com/mistralai/mistral-vibe…",
                vibe.version
            ))
        );
        let archive = launch.archive_url().expect("an archive");
        assert!(archive.contains(file), "{archive}");
    }
}

#[test]
fn an_npm_distribution_runs_the_exact_upstream_version_through_npx() {
    let machine = Machine::new();
    let npx = machine.program("npx");
    let kimi = featured("kimi-code");
    let spec = format!("@moonshot-ai/kimi-code@{}", kimi.version);

    let launch = machine.launch(&kimi);

    assert_eq!(
        command_line(&launch),
        vec![
            npx,
            "--yes".into(),
            "--prefer-offline".into(),
            spec,
            "acp".into()
        ]
    );
    assert_eq!(
        launch.download_notice,
        Some(format!(
            "Downloading Kimi Code {} from npm (@moonshot-ai/kimi-code)…",
            kimi.version
        ))
    );
}

#[test]
fn a_python_distribution_runs_through_uvx_from_what_was_downloaded() {
    let machine = Machine::new();
    let uvx = machine.program("uvx");
    let fast = agent(json!({
        "id": "fast-agent", "name": "fast-agent", "version": "0.10.66", "description": "d",
        "distribution": {"uvx": {
            "package": "fast-agent-acp==0.10.66", "args": ["-x"], "env": {"FAST_AGENT_MODEL": "codexplan"}}}
    }));

    let launch = machine.launch(&fast);

    assert_eq!(
        command_line(&launch),
        vec![
            uvx,
            "--offline".into(),
            "fast-agent-acp==0.10.66".into(),
            "-x".into()
        ]
    );
    assert_eq!(
        launch.env.get("FAST_AGENT_MODEL").map(String::as_str),
        Some("codexplan")
    );
}

/// The registry format says a musl host must not fall back to a glibc build,
/// but may use the entry's other distributions.
#[test]
fn a_musl_machine_never_gets_the_glibc_build() {
    let entry = json!({
        "id": "two-ways", "name": "Two Ways", "version": "1.0.0", "description": "d",
        "distribution": {
            "binary": {"linux-x86_64": {"archive": "https://example.com/a.tar.gz", "cmd": "./a"}},
            "npx": {"package": "two-ways@1.0.0"}
        }
    });
    let machine = Machine::on("linux-x86_64-musl");
    let npx = machine.program("npx");
    assert_eq!(machine.launch(&agent(entry.clone())).command, npx);

    let mut binary_only = entry;
    binary_only["distribution"]
        .as_object_mut()
        .expect("distribution")
        .remove("npx");
    let refusal = machine.refusal(&agent(binary_only));
    assert!(
        refusal.contains("Two Ways 1.0.0 has no build for linux-x86_64-musl"),
        "{refusal}"
    );
}

#[test]
fn a_missing_package_runner_is_named_with_what_to_install() {
    let refusal = Machine::new().refusal(&featured("kimi-code"));

    assert!(refusal.contains("npx"), "{refusal}");
    assert!(refusal.contains("Node.js"), "{refusal}");
    assert!(refusal.contains("`kimi` to PATH"), "{refusal}");
    assert!(
        refusal.contains("[acp_adapters.kimi-code]"),
        "the refusal names the override: {refusal}"
    );
}

#[test]
fn a_version_pin_selects_that_package_release_over_the_local_program() {
    let machine = Machine::new();
    machine.program("kimi");
    let npx = machine.program("npx");

    let launch = launch(&featured("kimi-code"), Some("2.0.0"), &machine.host()).expect("launches");

    assert_eq!(
        command_line(&launch),
        vec![
            npx,
            "--yes".into(),
            "--prefer-offline".into(),
            "@moonshot-ai/kimi-code@2.0.0".into(),
            "acp".into()
        ]
    );

    let refusal =
        nori_acp_host::catalog::launch(&featured("goose"), Some("1.0.0"), &machine.host())
            .expect_err("an archive has no selectable versions");
    assert!(
        format!("{refusal:#}").contains("acp_adapters.goose.version"),
        "{refusal:#}"
    );
}

#[test]
fn entries_that_could_write_outside_the_cache_are_rejected() {
    let entry = |id: &str, version: &str, cmd: &str, archive: &str| {
        json!({
            "id": id, "name": "Bad", "version": version, "description": "d",
            "distribution": {"binary": {"linux-x86_64": {"archive": archive, "cmd": cmd}}}
        })
    };
    let https = "https://example.com/a.tar.gz";
    for bad in [
        entry("../escape", "1.0.0", "./a", https),
        entry("escape", "../../1.0.0", "./a", https),
        entry("escape", "1.0.0", "../a", https),
        entry("escape", "1.0.0", "/bin/sh", https),
        entry("escape", "1.0.0", "./x\\..\\..\\a.exe", https),
        entry("escape", "1.0.0", "./a", "http://example.com/a.tar.gz"),
        entry("escape", "1.0.0", "./a", "file:///etc/passwd"),
    ] {
        assert!(
            CatalogAgent::from_registry_entry(bad.clone()).is_err(),
            "accepted {bad}"
        );
    }
    assert!(CatalogAgent::from_registry_entry(entry("fine", "1.0.0", "./a", https)).is_ok());
}

#[test]
fn the_machine_target_follows_the_c_library_present() {
    let root = TempDir::new().expect("root");
    let touch = |path: &str| {
        let path = root.path().join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, "").expect("file");
    };
    let target = |os: &str, arch: &str| target_for(os, arch, root.path());

    assert_eq!(
        target("macos", "aarch64").as_deref(),
        Some("darwin-aarch64")
    );
    assert_eq!(
        target("windows", "x86_64").as_deref(),
        Some("windows-x86_64")
    );
    assert_eq!(target("linux", "riscv64"), None);
    assert_eq!(target("linux", "x86_64").as_deref(), Some("linux-x86_64"));

    touch("lib/ld-musl-x86_64.so.1");
    assert_eq!(
        target("linux", "x86_64").as_deref(),
        Some("linux-x86_64-musl")
    );

    touch("lib64/ld-linux-x86-64.so.2");
    assert_eq!(
        target("linux", "x86_64").as_deref(),
        Some("linux-x86_64"),
        "a glibc machine may also have musl installed"
    );

    touch("etc/alpine-release");
    assert_eq!(
        target("linux", "x86_64").as_deref(),
        Some("linux-x86_64-musl"),
        "Alpine's glibc shim does not run glibc builds"
    );
}
