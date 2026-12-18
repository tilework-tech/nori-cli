use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context;
use anyhow::Result;

/// Reason why a worktree cannot be created in the current directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeBlockedReason {
    NotGitRepo,
    AlreadyInWorktree,
}

impl fmt::Display for WorktreeBlockedReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotGitRepo => write!(f, "not in a git repository"),
            Self::AlreadyInWorktree => write!(f, "already in a git worktree"),
        }
    }
}

/// Check whether a worktree can be created from the given directory.
///
/// Returns `Ok(())` if eligible, or `Err(reason)` if not.
pub fn can_create_worktree(cwd: &Path) -> Result<(), WorktreeBlockedReason> {
    let output = Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(cwd)
        .output();

    match output {
        Ok(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true" => {}
        _ => return Err(WorktreeBlockedReason::NotGitRepo),
    }

    let git_dir = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-dir"])
        .current_dir(cwd)
        .output();

    let common_dir = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(cwd)
        .output();

    match (git_dir, common_dir) {
        (Ok(gd), Ok(cd)) if gd.status.success() && cd.status.success() => {
            let gd_str = String::from_utf8_lossy(&gd.stdout).trim().to_string();
            let cd_str = String::from_utf8_lossy(&cd.stdout).trim().to_string();
            if gd_str != cd_str {
                return Err(WorktreeBlockedReason::AlreadyInWorktree);
            }
        }
        _ => return Err(WorktreeBlockedReason::NotGitRepo),
    }

    Ok(())
}

/// Rename an existing auto-worktree's branch using a prompt summary.
///
/// This function:
/// 1. Converts the summary into a branch-name-safe slug
/// 2. Renames the git branch via `git branch -m`
///
/// The worktree directory is left unchanged so that processes running inside
/// it are not disrupted. Only the branch name becomes human-readable.
pub fn rename_auto_worktree_branch(
    repo_root: &Path,
    old_branch: &str,
    summary: &str,
) -> Result<()> {
    let new_branch = codex_git::summary_to_branch_name(summary);

    codex_git::rename_worktree_branch(repo_root, old_branch, &new_branch)
        .context("Failed to rename git branch")?;

    Ok(())
}

/// Set up an auto-worktree for the given working directory.
///
/// This function:
/// 1. Verifies the cwd is inside a git repo
/// 2. Ensures `.worktrees/` is in `.gitignore`
/// 3. Creates the `.worktrees/` directory if needed
/// 4. Generates a unique branch name
/// 5. Creates a new git worktree
///
/// Returns the path to the new worktree directory.
pub fn setup_auto_worktree(cwd: &Path) -> Result<PathBuf> {
    let root = repository_root(cwd)?;
    codex_git::ensure_gitignore_entry(&root, ".worktrees/")
        .context("Failed to update .gitignore")?;
    create_checkout(&root)
}

pub(crate) fn repository_root(cwd: &Path) -> Result<PathBuf> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(cwd)
        .output()
        .context("Failed to run git rev-parse")?;

    if !output.status.success() {
        anyhow::bail!("Not inside a git repository");
    }

    Ok(PathBuf::from(
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
    ))
}

/// Create the checkout before committing a chat move. The source tree is
/// updated only after the agent accepts its new directory.
pub(crate) fn create_checkout(repo_root: &Path) -> Result<PathBuf> {
    let worktrees_dir = repo_root.join(".worktrees");
    std::fs::create_dir_all(&worktrees_dir).context("Failed to create .worktrees directory")?;

    let branch_name = codex_git::generate_worktree_branch_name();

    // Extract the short name from the branch (e.g., "auto/swift-oak-20260201-120000" -> "swift-oak-20260201-120000").
    // NOTE: backend.rs reconstructs the branch name as `auto/{dir_name}` to perform
    // the rename after the prompt summary arrives. If this convention changes, update
    // the branch derivation in `run_prompt_summary` accordingly.
    let dir_name = branch_name.strip_prefix("auto/").unwrap_or(&branch_name);
    let worktree_path = worktrees_dir.join(dir_name);

    codex_git::create_worktree(repo_root, &worktree_path, &branch_name)
        .context("Failed to create git worktree")?;

    Ok(worktree_path)
}

/// A saved chat can refer back to a worktree of the current repository.
/// Never trust a transcript alone to select a different working directory.
pub fn is_local_checkout(current: &Path, saved: &Path) -> bool {
    if current == saved || !saved.is_dir() || !saved.is_absolute() {
        return false;
    }
    let is_managed = |dir: &Path| dir.parent().is_some_and(|p| p.ends_with(".worktrees"));
    if !is_managed(saved) && !is_managed(current) {
        return false;
    }
    let Ok(root) = repository_root(current) else {
        return false;
    };
    let Ok(common) = Command::new("git")
        .current_dir(current)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
    else {
        return false;
    };
    if !common.status.success() {
        return false;
    }
    let git = PathBuf::from(String::from_utf8_lossy(&common.stdout).trim());
    if !git.ends_with(".git") {
        return false;
    }
    let Some(main) = git.parent() else {
        return false;
    };
    let Ok(registered) = codex_git::list_worktrees(current) else {
        return false;
    };
    let belongs = |dir: &Path| {
        dir.parent() == Some(main.join(".worktrees").as_path())
            && registered
                .iter()
                .any(|w| w.path == dir && dir.canonicalize().is_ok_and(|p| p == dir))
    };
    if root != main && !belongs(&root) {
        return false;
    }
    // macOS can spell the same repository as /var/... and /private/var/...
    saved.canonicalize().is_ok_and(|path| path == main) || belongs(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn init_temp_repo() -> tempfile::TempDir {
        let temp_dir = tempfile::TempDir::new().unwrap();
        Command::new("git")
            .args(["init"])
            .current_dir(temp_dir.path())
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@test.com"])
            .current_dir(temp_dir.path())
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(temp_dir.path())
            .output()
            .unwrap();
        std::fs::write(temp_dir.path().join("README.md"), "init").unwrap();
        Command::new("git")
            .args(["add", "."])
            .current_dir(temp_dir.path())
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(temp_dir.path())
            .output()
            .unwrap();
        temp_dir
    }

    #[test]
    fn test_setup_auto_worktree_creates_worktree() {
        let temp = init_temp_repo();

        let result = setup_auto_worktree(temp.path());
        assert!(result.is_ok(), "setup_auto_worktree should succeed");

        let worktree_path = result.unwrap();
        assert!(worktree_path.exists(), "worktree path should exist");
        assert!(
            worktree_path.to_string_lossy().contains(".worktrees"),
            "worktree path should be inside .worktrees/"
        );

        // .gitignore should contain .worktrees/
        let gitignore = std::fs::read_to_string(temp.path().join(".gitignore")).unwrap();
        assert!(gitignore.contains(".worktrees/"));
    }

    #[test]
    fn test_setup_auto_worktree_fails_outside_git_repo() {
        let temp = tempfile::TempDir::new().unwrap();
        // No git init - this is not a git repo

        let result = setup_auto_worktree(temp.path());
        assert!(result.is_err(), "should fail outside a git repo");
    }

    #[test]
    fn test_can_create_worktree_in_normal_repo() {
        let temp = init_temp_repo();
        let result = can_create_worktree(temp.path());
        assert!(result.is_ok(), "should be eligible in a normal git repo");
    }

    #[test]
    fn test_can_create_worktree_outside_git_repo() {
        let temp = tempfile::TempDir::new().unwrap();
        let result = can_create_worktree(temp.path());
        assert_eq!(
            result,
            Err(WorktreeBlockedReason::NotGitRepo),
            "should return NotGitRepo outside a git repo"
        );
    }

    #[test]
    fn test_can_create_worktree_inside_linked_worktree() {
        let temp = init_temp_repo();
        let worktree_path = setup_auto_worktree(temp.path()).unwrap();

        let result = can_create_worktree(&worktree_path);
        assert_eq!(
            result,
            Err(WorktreeBlockedReason::AlreadyInWorktree),
            "should return AlreadyInWorktree when inside a linked worktree"
        );
    }

    #[test]
    fn test_rename_auto_worktree_branch_renames_branch_only() {
        let temp = init_temp_repo();

        // Create the initial auto-worktree (random name)
        let worktree_path = setup_auto_worktree(temp.path()).unwrap();
        assert!(worktree_path.exists());

        // Extract the old branch name from the worktree
        let output = Command::new("git")
            .args(["branch", "--show-current"])
            .current_dir(&worktree_path)
            .output()
            .unwrap();
        let old_branch = String::from_utf8_lossy(&output.stdout).trim().to_string();
        assert!(
            old_branch.starts_with("auto/"),
            "initial branch should start with auto/"
        );

        // Rename using a summary
        let result = rename_auto_worktree_branch(temp.path(), &old_branch, "Fix auth bug");
        assert!(
            result.is_ok(),
            "rename_auto_worktree_branch should succeed: {:?}",
            result.err()
        );

        // Worktree directory should still exist at the same path
        assert!(
            worktree_path.exists(),
            "worktree path should still exist after branch rename"
        );

        // Branch should be renamed
        let output = Command::new("git")
            .args(["branch", "--show-current"])
            .current_dir(&worktree_path)
            .output()
            .unwrap();
        let new_branch = String::from_utf8_lossy(&output.stdout).trim().to_string();
        assert!(
            new_branch.starts_with("auto/fix-auth-bug-"),
            "branch should be renamed to summary-based name, got: {new_branch}"
        );

        // Old branch should not exist
        let output = Command::new("git")
            .args(["branch", "--list", &old_branch])
            .current_dir(temp.path())
            .output()
            .unwrap();
        let branches = String::from_utf8_lossy(&output.stdout);
        assert!(
            !branches.contains(&old_branch),
            "old branch name should not exist"
        );
    }
}
