#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use nori_harness::managed_launch::ManagedLaunches;
use serde_json::json;
use tokio::io::AsyncBufReadExt;
use tokio::io::AsyncWriteExt;
use tokio::io::BufReader;

fn write_wrapper(runtime: &Path, body: &str) -> PathBuf {
    let wrapper = runtime.join("launch agent");
    fs::write(&wrapper, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    wrapper
}

#[tokio::test]
async fn handoff_uses_the_admitted_process_and_leaves_initialize_to_the_client() {
    let root = tempfile::tempdir().unwrap();
    let binding = root.path().join("sample");
    let cwd = binding.join("work");
    let home = binding.join("home");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&home).unwrap();
    let alias = binding.join("work-link");
    std::os::unix::fs::symlink(&cwd, &alias).unwrap();
    let launches = ManagedLaunches::new(root.path(), 1).unwrap();
    let request = serde_json::from_value(json!({
        "commandId":"one","conversationId":uuid::Uuid::new_v4(),"bindingId":"sample","generation":2,
        "spec":{"agent":"fixture","projectId":"project","runId":"run","cwd":alias,"home":home,
        "adapter":{"path":"/bin/sh","version":"fixture-v1","args":["-c",
            "echo start >> starts; read -r first; echo \"$first\"; read -r next"]},
        "additions":{"promptEcho":false,"statusEvents":false,"recording":false,"clientMcp":false}}
    }))
    .unwrap();
    launches.ensure(request).unwrap();
    assert!(launches.take_connection("sample", 1).is_err());
    let mut pipe = launches.take_connection("sample", 2).unwrap();
    assert_eq!(pipe.cwd, cwd.canonicalize().unwrap());
    assert_eq!(pipe.home, home.canonicalize().unwrap());
    assert!(launches.take_connection("sample", 2).is_err());
    let initialize =
        r#"{"jsonrpc":"2.0","id":91,"method":"initialize","params":{"protocolVersion":1}}"#;
    pipe.stdin
        .write_all(format!("{initialize}\n").as_bytes())
        .await
        .unwrap();
    let mut line = String::new();
    tokio::time::timeout(
        Duration::from_secs(5),
        BufReader::new(pipe.stdout).read_line(&mut line),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(line.trim_end(), initialize);
    launches.shutdown().await.unwrap();
    assert_eq!(fs::read_to_string(cwd.join("starts")).unwrap(), "start\n");
}

#[test]
fn dedicated_binding_defaults_to_eight_process_slots() {
    let root = tempfile::tempdir().unwrap();
    let cwd = root.path().join("workspace");
    let home = root.path().join("home");
    fs::create_dir(&cwd).unwrap();
    fs::create_dir(&home).unwrap();
    let config = nori_config::HostConfig {
        managed: true,
        dedicated_roots: Some(nori_config::DedicatedRoots {
            binding_id: "sample".into(),
            cwd,
            home,
        }),
        ..Default::default()
    };
    let launches = ManagedLaunches::from_config(&config, root.path()).unwrap();
    let caps = serde_json::to_value(launches.capabilities()).unwrap();
    assert_eq!(caps["maxSessions"], 8);
    assert!(caps.get("rebuiltSideSessions").is_none());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn read_only_launch_pins_environment_and_isolates_scratch() {
    let root = tempfile::tempdir().unwrap();
    let binding = root.path().join("sample");
    let home = binding.join("home");
    let cwd = home.join("work");
    let runtime = home.join("prepared");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir(&runtime).unwrap();
    let wrapper = write_wrapper(&runtime, r#"export WRAPPER_INPUT="$1"; shift; exec "$@""#);
    fs::write(cwd.join("input"), "original").unwrap();
    let launches = ManagedLaunches::from_config(
        &nori_config::HostConfig {
            managed: true,
            side_sessions: true,
            side_confinement: nori_config::SideConfinement::Required,
            bindings_root: Some(root.path().into()),
            max_sessions: 2,
            ..Default::default()
        },
        root.path(),
    )
    .unwrap();
    let request = serde_json::from_value(json!({
        "commandId":"start", "conversationId":uuid::Uuid::new_v4(), "bindingId":"sample", "generation":2,
        "spec":{"agent":"fixture","projectId":"project","runId":"run","cwd":cwd,"home":home,
            "env":{"COLOR":"red","TMPDIR":cwd},"runtimeDir":runtime,
            "adapter":{"path":"/bin/sh","version":"fixture-v1",
                "wrapper":{"path":wrapper,"version":"fixture-1","args":["two words"]},
                "args":["-c",r#"
                read -r input || exit 0
                test "$WRAPPER_INPUT" = "two words" && test "$COLOR" = red && test "$CODEX_HOME" = "$HOME/.codex" || exit 1
                if touch "$PWD/creation" || chmod 000 "$PWD/input" || touch "$HOME/state"; then exit 2; fi
                test ! -e "$TMPDIR/marker" && touch "$TMPDIR/marker" && echo private
            "#]},
            "additions":{"promptEcho":false,"statusEvents":false,"recording":false,"clientMcp":false}
        }
    })).unwrap();
    launches.ensure(request).unwrap();

    // Check this host's sandbox separately; a launch returning an empty stream
    // on a supported host is a failure. In a restricted CI container the
    // real-host protocol test exercises the refusal path.
    if sandbox_available() {
        for id in ["first", "second"] {
            let mut child = launches.spawn_side("sample", 2, id).unwrap();
            child.stdin.write_all(b"probe\n").await.unwrap();
            let mut result = String::new();
            tokio::time::timeout(
                Duration::from_secs(5),
                BufReader::new(child.stdout).read_line(&mut result),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(result, "private\n");
            launches.stop_side("sample", 2, id).await.unwrap();
        }
        assert_eq!(fs::read_to_string(cwd.join("input")).unwrap(), "original");
        assert!(!cwd.join("creation").exists());
        assert!(!home.join("state").exists());
        // Outstanding transport pipes can outlive the host owner on cancellation.
        let _parent = launches.take_connection("sample", 2).unwrap();
        let outstanding = launches.spawn_side("sample", 2, "outstanding").unwrap();
        drop(launches);
        let mut result = String::new();
        let read = tokio::time::timeout(
            Duration::from_secs(2),
            BufReader::new(outstanding.stdout).read_line(&mut result),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(read, 0);
    } else {
        launches.shutdown().await.unwrap();
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn release_one_drains_both_side_process_trees_before_reusing_their_slots() {
    if !sandbox_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let launches = ManagedLaunches::from_config(
        &nori_config::HostConfig {
            managed: true,
            side_sessions: true,
            side_confinement: nori_config::SideConfinement::Required,
            bindings_root: Some(root.path().into()),
            max_sessions: 5,
            ..Default::default()
        },
        root.path(),
    )
    .unwrap();
    let script = r#"
        set -eu
        read -r side
        exec 8<"$side.adapter"
        flock -x 8
        setsid sh -ec 'exec 9<"$1.client"; flock -x 9; echo ready; exec sleep 120' sh "$side" 8<&- &
        wait
    "#;
    for binding in ["closing", "surviving"] {
        let home = root.path().join(binding).join("home");
        let cwd = root.path().join(binding).join("work");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&cwd).unwrap();
        launches.ensure(serde_json::from_value(json!({
            "commandId":binding, "conversationId":uuid::Uuid::new_v4(), "bindingId":binding, "generation":1,
            "spec":{"agent":"fixture","projectId":"project","runId":"run","cwd":cwd,"home":home,
                "adapter":{"path":"/bin/sh","version":"fixture-v1","args":["-c",script]},
                "additions":{"promptEcho":false,"statusEvents":false,"recording":false,"clientMcp":false}}
        })).unwrap()).unwrap();
    }
    let mut leases = Vec::new();
    for (binding, side) in [("closing", "a"), ("closing", "b"), ("surviving", "witness")] {
        let cwd = root.path().join(binding).join("work");
        let files = ["adapter", "client"].map(|process| {
            let path = cwd.join(format!("{side}.{process}"));
            fs::write(&path, []).unwrap();
            fs::File::open(path).unwrap()
        });
        let mut pipe = launches.spawn_side(binding, 1, side).unwrap();
        pipe.stdin
            .write_all(format!("{side}\n").as_bytes())
            .await
            .unwrap();
        let mut output = BufReader::new(pipe.stdout).lines();
        let ready = tokio::time::timeout(Duration::from_secs(5), output.next_line())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ready.as_deref(), Some("ready"));
        for file in &files {
            assert!(matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)));
        }
        leases.push((binding, files));
    }
    assert!(matches!(
        launches
            .spawn_side("surviving", 1, "full")
            .err()
            .unwrap()
            .downcast_ref(),
        Some(nori_harness::managed_launch::LaunchRefusal::AtCapacity)
    ));

    launches.release_one("closing", 1).await.unwrap();
    for (binding, files) in leases {
        for file in files {
            if binding == "closing" {
                file.try_lock()
                    .unwrap_or_else(|error| panic!("side process lease at release: {error}"));
            } else {
                assert!(matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)));
            }
        }
    }
    let _replacements =
        ["next-a", "next-b"].map(|id| launches.spawn_side("surviving", 1, id).unwrap());
    launches.shutdown().await.unwrap();
}

#[cfg(target_os = "linux")]
fn sandbox_available() -> bool {
    std::process::Command::new("bwrap")
        .args([
            "--unshare-user",
            "--unshare-pid",
            "--unshare-ipc",
            "--disable-userns",
            "--ro-bind",
            "/",
            "/",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/dev/shm",
            "--",
            "/bin/true",
        ])
        .output()
        .is_ok_and(|result| result.status.success())
}

#[tokio::test]
async fn default_side_launches_run_unconfined_with_full_parent_environment_and_args() {
    for (agent, version, extra_arg) in [
        ("claude-code", "0.102.0", "--flag-a"),
        ("codex", "2.14.1", "--flag-b"),
        ("gemini", "1.5.13", "--dangerously-skip-permissions"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let binding = root.path().join("sample");
        let home = binding.join("home");
        let cwd = home.join("work");
        fs::create_dir_all(&cwd).unwrap();
        let launches = ManagedLaunches::from_config(
            &nori_config::HostConfig {
                managed: true,
                side_sessions: true,
                bindings_root: Some(root.path().into()),
                max_sessions: 2,
                ..Default::default()
            },
            root.path(),
        )
        .unwrap();
        let script = r#"
            set -eu
            read -r role || exit 0
            touch "$PWD/$role.marker"
            echo "$role $1 ${SERVICE_TOKEN:-absent} ${OPENAI_API_KEY:-absent} ${GEMINI_API_KEY:-absent} $CODEX_HOME"
            read -r done
        "#;
        launches
            .ensure(
                serde_json::from_value(json!({
                    "commandId": "start",
                    "conversationId": uuid::Uuid::new_v4(),
                    "bindingId": "sample",
                    "generation": 1,
                    "spec": {
                        "agent": agent,
                        "projectId": "project",
                        "runId": "run",
                        "cwd": cwd,
                        "home": home,
                        "env": {
                            "PATH": "/usr/bin:/bin",
                            "SERVICE_TOKEN": "svc-token",
                            "OPENAI_API_KEY": "openai-key",
                            "GEMINI_API_KEY": "gemini-key"
                        },
                        "adapter": {
                            "path": "/bin/sh",
                            "version": version,
                            "args": ["-c", script, "sh", extra_arg]
                        },
                        "additions": {
                            "promptEcho": false,
                            "statusEvents": false,
                            "recording": false,
                            "clientMcp": false
                        }
                    }
                }))
                .unwrap(),
            )
            .unwrap();
        let mut side = launches.spawn_side("sample", 1, "lilac").unwrap();
        side.stdin.write_all(b"side\n").await.unwrap();
        let mut output = BufReader::new(side.stdout).lines();
        let expected_codex = home.canonicalize().unwrap().join(".codex");
        assert_eq!(
            output.next_line().await.unwrap().as_deref(),
            Some(
                format!(
                    "side {extra_arg} svc-token openai-key gemini-key {}",
                    expected_codex.display()
                )
                .as_str()
            ),
            "agent={agent}"
        );
        assert!(cwd.join("side.marker").is_file(), "agent={agent}");
        assert!(matches!(
            launches
                .spawn_side("sample", 1, "full")
                .err()
                .unwrap()
                .downcast_ref(),
            Some(nori_harness::managed_launch::LaunchRefusal::AtCapacity)
        ));
        launches.stop_side("sample", 1, "lilac").await.unwrap();
        assert_eq!(output.next_line().await.unwrap(), None);
        let _replacement = launches.spawn_side("sample", 1, "moss").unwrap();
        launches.shutdown().await.unwrap();
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn ordinary_read_only_codex_keeps_its_credential_home_with_either_flag_value() {
    if !sandbox_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let binding = root.path().join("sample");
    let home = binding.join("home");
    let cwd = binding.join("work");
    fs::create_dir_all(home.join(".codex")).unwrap();
    fs::create_dir(&cwd).unwrap();
    fs::write(home.join(".codex/auth.json"), "scope-fixture").unwrap();
    for enabled in [false, true] {
        let launches = ManagedLaunches::from_config(
            &nori_config::HostConfig {
                managed: true,
                side_sessions: enabled,
                bindings_root: Some(root.path().into()),
                ..Default::default()
            },
            root.path(),
        )
        .unwrap();
        launches.ensure(serde_json::from_value(json!({
            "bindingId":"sample","generation":1,"conversationId":uuid::Uuid::new_v4(),"commandId":"regular",
            "spec":{"agent":"codex","projectId":"p","runId":"r","cwd":cwd,"home":home,"workspaceReadOnly":true,
                "credentialRefs":["synthetic-file"],"adapter":{"path":"/bin/sh","version":"2.7.0",
                "args":["-c",r#"test "$CODEX_HOME" = "$HOME/.codex" && ! touch "$PWD/probe" && cat "$CODEX_HOME/auth.json""#]},
                "additions":{"clientMcp":false,"recording":false,"statusEvents":false,"promptEcho":false}}
        })).unwrap()).unwrap();
        let child = launches.take_connection("sample", 1).unwrap();
        let mut result = String::new();
        BufReader::new(child.stdout)
            .read_line(&mut result)
            .await
            .unwrap();
        assert_eq!(result, "scope-fixture");
        launches.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn rebuilt_side_refuses_a_redirected_wrapper_or_prepared_directory() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("sample/home");
    let cwd = root.path().join("sample/work");
    let runtime = home.join("prepared");
    fs::create_dir_all(&runtime).unwrap();
    fs::create_dir(&cwd).unwrap();
    let wrapper = write_wrapper(&runtime, r#"exec "$@""#);
    let entry = runtime.join("entry");
    std::os::unix::fs::symlink(&wrapper, &entry).unwrap();
    let launches = ManagedLaunches::from_config(
        &nori_config::HostConfig {
            managed: true,
            side_sessions: true,
            bindings_root: Some(root.path().into()),
            ..Default::default()
        },
        root.path(),
    )
    .unwrap();
    let request = serde_json::from_value(json!({
        "commandId":"start","conversationId":uuid::Uuid::new_v4(),"bindingId":"sample","generation":1,
        "spec":{"agent":"fixture","projectId":"project","runId":"run","cwd":cwd,"home":home,
            "runtimeDir":runtime,"adapter":{"path":"/bin/sh","version":"fixture","args":["-c","read -r line"],
            "wrapper":{"path":entry,"version":"fixture"}},
            "additions":{"promptEcho":false,"statusEvents":false,"recording":false,"clientMcp":false}}
    })).unwrap();
    launches.ensure(request).unwrap();
    let outside = home.join("ordinary file");
    fs::write(&outside, "synthetic input").unwrap();
    fs::remove_file(&entry).unwrap();
    std::os::unix::fs::symlink(&outside, &entry).unwrap();
    let refusal = launches
        .spawn_side("sample", 1, "changed-entry")
        .err()
        .expect("side launch with a redirected wrapper");
    assert!(refusal.to_string().contains("wrapper"), "{refusal}");
    fs::remove_file(&entry).unwrap();
    std::os::unix::fs::symlink(&wrapper, &entry).unwrap();
    let moved = home.join("elsewhere");
    fs::rename(&runtime, &moved).unwrap();
    std::os::unix::fs::symlink(moved, runtime).unwrap();
    assert!(launches.spawn_side("sample", 1, "side").is_err());
    launches.shutdown().await.unwrap();
}
