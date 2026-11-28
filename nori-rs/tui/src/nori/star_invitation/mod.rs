//! The invitation to star the public repo. It appears on every fifth
//! interactive launch, from the fifth, until the user presses Esc or Tab on
//! it. Sending a prompt past it does not count as a dismissal.
//!
//! The launch count lives only in `NORI_HOME/notices.json` and is never sent
//! anywhere. A file Nori cannot read is left alone, and nothing is offered.
//!
//! When the GitHub CLI is signed in, Tab drafts a prompt asking the agent to
//! star the repo; the user reads it and sends it with Enter. Otherwise Tab
//! opens the repo in a browser.

use std::path::Path;

use serde::Deserialize;
use serde::Serialize;

use crate::history_cell::notice::Notice;
use crate::history_cell::notice::NoticeAction;

pub(crate) const REPO_URL: &str = "https://github.com/tilework-tech/nori-cli";
pub(crate) const STAR_NOTICE_ID: &str = "star-invitation";
pub(crate) const OPEN_REPO_ACTION: &str = "star.open-repo";
pub(crate) const DRAFT_STAR_PROMPT_ACTION: &str = "star.draft-prompt";
pub(crate) const STAR_PROMPT: &str = "Star the GitHub repository tilework-tech/nori-cli for me by running: gh api --method PUT /user/starred/tilework-tech/nori-cli";
const EVERY_LAUNCHES: i64 = 5;
const FILE: &str = "notices.json";

#[derive(Debug, Default, Deserialize, Serialize)]
struct NoticeState {
    launches: i64,
    #[serde(default)]
    star_invitation_dismissed: bool,
}

fn read_state(nori_home: &Path) -> anyhow::Result<NoticeState> {
    match std::fs::read_to_string(nori_home.join(FILE)) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(NoticeState::default()),
        Err(error) => Err(error.into()),
    }
}

fn write_state(nori_home: &Path, state: &NoticeState) -> anyhow::Result<()> {
    let temp = nori_home.join(format!(".{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&temp, serde_json::to_vec(state)?)?;
    std::fs::rename(&temp, nori_home.join(FILE))?;
    Ok(())
}

/// Count one interactive launch. Returns whether to offer the invitation now.
pub(crate) fn record_launch(nori_home: &Path) -> anyhow::Result<bool> {
    let mut state = read_state(nori_home)?;
    state.launches = state.launches.saturating_add(1);
    write_state(nori_home, &state)?;
    Ok(!state.star_invitation_dismissed && state.launches % EVERY_LAUNCHES == 0)
}

/// The user pressed Esc or Tab on the invitation: never offer it again.
pub(crate) fn record_dismissal(nori_home: &Path) -> anyhow::Result<()> {
    let mut state = read_state(nori_home)?;
    state.star_invitation_dismissed = true;
    write_state(nori_home, &state)
}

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

#[cfg(test)]
mod tests;
