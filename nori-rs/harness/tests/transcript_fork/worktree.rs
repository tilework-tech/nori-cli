use super::Duration;
use super::EnvGuard;
use super::NoriEvent;
use super::SessionEvent;
use super::TranscriptLoader;
use super::drive_prompt_to_completion;
use super::launch;
use super::serial;
use super::submit_text;
use super::user_contents;
use super::wait_for_started;
use pretty_assertions::assert_eq;
use std::process::Command;

fn repo() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("test repo");
    for args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "base",
        ],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(root.path())
                .status()
                .expect("git")
                .success()
        );
    }
    root
}

#[tokio::test]
#[serial]
async fn moving_changes_directory_without_forking_the_visible_chat() {
    // SAFETY: tests mutating mock-agent variables are serial.
    unsafe { std::env::set_var("MOCK_AGENT_SUPPORT_SESSION_FORK", "1") };
    let _guard = EnvGuard("MOCK_AGENT_SUPPORT_SESSION_FORK");
    let root = repo();
    let mut session = launch(root.path()).await;
    let id = wait_for_started(&mut session).await;
    std::fs::write(root.path().join("draft"), "uncommitted").expect("write draft");
    let before = submit_text(&session, "before move").await;
    drive_prompt_to_completion(&mut session, &before).await;
    let (cwd, _) = session.handle.move_to_worktree().await.expect("move chat");
    assert!(cwd.join(".git").is_file());
    assert!(nori_harness::auto_worktree::is_local_checkout(
        root.path(),
        &cwd
    ));
    assert!(nori_harness::auto_worktree::is_local_checkout(
        &cwd,
        root.path()
    ));
    #[cfg(unix)]
    {
        let alias = tempfile::tempdir().expect("temporary alias directory");
        let link = alias.path().join("repo");
        std::os::unix::fs::symlink(root.path(), &link).expect("link to original repository");
        assert!(nori_harness::auto_worktree::is_local_checkout(&cwd, &link));
    }
    let unrelated = repo();
    assert!(!nori_harness::auto_worktree::is_local_checkout(
        unrelated.path(),
        &cwd
    ));
    assert!(
        session
            .handle
            .undo_snapshots()
            .await
            .expect("list undo")
            .is_empty()
    );
    assert!(!cwd.join("draft").exists());
    assert_eq!(
        std::fs::read_to_string(root.path().join("draft")).expect("draft"),
        "uncommitted"
    );
    session
        .handle
        .run_user_shell(nori_harness::runtime::UserShellRequest {
            command: "echo checkout > moved.txt".to_owned(),
            operation_id: None,
            private: false,
        })
        .await
        .expect("shell");
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let SessionEvent::Nori(NoriEvent::UserShell(
                nori_protocol::UserShellEvent::Finished { exit_code, .. },
            )) = session.events.recv().await.expect("shell response")
            {
                assert_eq!(exit_code, 0);
                break;
            }
        }
    })
    .await
    .expect("shell completed");
    assert!(cwd.join("moved.txt").is_file());
    assert!(!root.path().join("moved.txt").exists());
    let after = submit_text(&session, "after move").await;
    drive_prompt_to_completion(&mut session, &after).await;
    session.handle.shutdown().await.expect("shutdown");
    let loader = TranscriptLoader::new(root.path().to_owned());
    let meta = loader
        .find_session_metadata_by_id(&id)
        .await
        .expect("lookup")
        .expect("chat");
    assert_eq!(meta.cwd, cwd);
    let persisted = loader
        .load_transcript(&meta.project_id, &id)
        .await
        .expect("transcript");
    assert_eq!(user_contents(&persisted), vec!["before move", "after move"]);
}

#[tokio::test]
#[serial]
async fn rejected_worktree_fork_keeps_the_original_chat_usable() {
    // SAFETY: tests mutating mock-agent variables are serial.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_SESSION_FORK", "1");
        std::env::set_var("MOCK_AGENT_FORK_SESSION_FAIL", "1");
    }
    let _guard = EnvGuard("MOCK_AGENT_SUPPORT_SESSION_FORK");
    let _fail = EnvGuard("MOCK_AGENT_FORK_SESSION_FAIL");
    let root = repo();
    let mut session = launch(root.path()).await;
    let id = wait_for_started(&mut session).await;
    assert!(session.handle.move_to_worktree().await.is_err());
    assert!(!root.path().join(".gitignore").exists());
    assert_eq!(
        std::fs::read_dir(root.path().join(".worktrees"))
            .expect("worktrees")
            .count(),
        0
    );
    let prompt = submit_text(&session, "still here").await;
    drive_prompt_to_completion(&mut session, &prompt).await;
    session.handle.shutdown().await.expect("shutdown");
    let loader = TranscriptLoader::new(root.path().to_owned());
    let meta = loader
        .find_session_metadata_by_id(&id)
        .await
        .expect("lookup")
        .expect("chat");
    assert_eq!(meta.cwd, root.path());
}

#[tokio::test]
#[serial]
async fn moving_without_native_fork_warns_before_continuing() {
    let root = repo();
    let mut session = launch(root.path()).await;
    let id = wait_for_started(&mut session).await;
    let before = submit_text(&session, "first prompt").await;
    drive_prompt_to_completion(&mut session, &before).await;
    let (cwd, _) = session
        .handle
        .move_to_worktree()
        .await
        .expect("move via transcript");
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let SessionEvent::Nori(NoriEvent::Notice(notice)) =
                session.events.recv().await.expect("fallback warning")
                && notice.message.contains("Native agent fork unavailable")
            {
                break;
            }
        }
    })
    .await
    .expect("warning before next prompt");
    let after = submit_text(&session, "second prompt").await;
    drive_prompt_to_completion(&mut session, &after).await;
    session.handle.shutdown().await.expect("shutdown");
    let loader = TranscriptLoader::new(root.path().to_owned());
    let meta = loader
        .find_session_metadata_by_id(&id)
        .await
        .expect("lookup")
        .expect("chat");
    assert_eq!(meta.cwd, cwd);
    let persisted = loader
        .load_transcript(&meta.project_id, &id)
        .await
        .expect("transcript");
    assert_eq!(
        user_contents(&persisted),
        vec!["first prompt", "second prompt"]
    );
}
