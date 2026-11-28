//! The invitation to star the public repo, offered once on the fifth
//! interactive launch.
//!
//! The launch count lives only in `NORI_HOME/notices.json` and is never sent
//! anywhere. A file Nori cannot read is left alone, and nothing is offered.

use std::path::Path;

use serde::Deserialize;
use serde::Serialize;

use crate::history_cell::notice::Notice;
use crate::history_cell::notice::NoticeAction;

pub(crate) const REPO_URL: &str = "https://github.com/tilework-tech/nori-cli";
pub(crate) const OPEN_REPO_ACTION: &str = "star.open-repo";
const OFFER_ON_LAUNCH: i64 = 5;
const FILE: &str = "notices.json";

#[derive(Debug, Default, Deserialize, Serialize)]
struct NoticeState {
    launches: i64,
    star_invitation_offered: bool,
}

/// Count one interactive launch. Returns whether to offer the invitation now.
pub(crate) fn record_launch(nori_home: &Path) -> anyhow::Result<bool> {
    let path = nori_home.join(FILE);
    let mut state: NoticeState = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => NoticeState::default(),
        Err(error) => return Err(error.into()),
    };
    state.launches = state.launches.saturating_add(1);
    let offer = !state.star_invitation_offered && state.launches >= OFFER_ON_LAUNCH;
    state.star_invitation_offered |= offer;
    let temp = nori_home.join(format!(".{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&temp, serde_json::to_vec(&state)?)?;
    std::fs::rename(&temp, &path)?;
    Ok(offer)
}

pub(crate) fn star_invitation() -> Notice {
    Notice::new(
        "nori",
        "invitation",
        "If nori is useful to you, star tilework-tech/nori-cli on GitHub. The repo is also a starting point for building your own ACP agent or client.",
    )
    .with_action(NoticeAction::new(
        OPEN_REPO_ACTION,
        "open the repo",
        "Opening github.com/tilework-tech/nori-cli in your browser.",
    ))
    .with_later("github.com/tilework-tech/nori-cli")
}

#[cfg(test)]
mod tests;
