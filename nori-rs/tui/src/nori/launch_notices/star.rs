//! The invitation to star the public repo. When the GitHub CLI is signed
//! in, Tab drafts a prompt asking the agent to star the repo; the user reads
//! it and sends it with Enter. Otherwise Tab opens the repo in a browser.

use crate::history_cell::notice::Notice;
use crate::history_cell::notice::NoticeAction;

pub(crate) const REPO_URL: &str = "https://github.com/tilework-tech/nori-cli";
pub(crate) const STAR_NOTICE_ID: &str = "star-invitation";
pub(crate) const OPEN_REPO_ACTION: &str = "star.open-repo";
pub(crate) const DRAFT_STAR_PROMPT_ACTION: &str = "star.draft-prompt";
pub(crate) const STAR_PROMPT: &str = "Star the GitHub repository tilework-tech/nori-cli for me by running: gh api --method PUT /user/starred/tilework-tech/nori-cli";

/// Whether `gh` has a GitHub token, checked without a network call.
pub(crate) fn github_cli_signed_in() -> bool {
    std::process::Command::new("gh")
        .args(["auth", "token"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub(crate) fn star_invitation(agent_can_star: bool) -> Notice {
    let action = if agent_can_star {
        NoticeAction::new(
            DRAFT_STAR_PROMPT_ACTION,
            "ask your agent to star it",
            "The prompt is in your composer. Press Enter to send it.",
        )
    } else {
        NoticeAction::new(
            OPEN_REPO_ACTION,
            "open the repo",
            "Opening github.com/tilework-tech/nori-cli in your browser.",
        )
    };
    Notice::new(
        "nori",
        "invitation",
        "If nori is useful to you, star tilework-tech/nori-cli on GitHub. The repo is also a starting point for building your own ACP agent or client.",
    )
    .with_id(STAR_NOTICE_ID)
    .with_action(action)
    .with_later("github.com/tilework-tech/nori-cli")
}
