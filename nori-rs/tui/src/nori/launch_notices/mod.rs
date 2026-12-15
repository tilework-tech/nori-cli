//! Notices offered when the TUI starts, decided from the interactive launch
//! count:
//!
//! - The star invitation on every fifth launch, until the user presses Esc or
//!   Tab on it. Sending a prompt past it does not count.
//! - One feature tip on every even launch that is not a multiple of ten, in
//!   list order, each tip once. The skillsets setup tip is skipped, and left
//!   unseen, while the nori-skillsets CLI is on `PATH`.
//!
//! The count, the dismissal, and the tips already shown live only in
//! `NORI_HOME/notices.json` and are never sent anywhere. A file Nori cannot
//! read is left alone, and nothing is offered.

pub(crate) mod star;
pub(crate) mod tips;

use std::path::Path;

use serde::Deserialize;
use serde::Serialize;

use crate::history_cell::notice::Notice;

const STAR_EVERY: i64 = 5;
const TIP_EVERY: i64 = 2;
const FILE: &str = "notices.json";

#[derive(Debug, Default, Deserialize, Serialize)]
struct NoticeState {
    launches: i64,
    #[serde(default)]
    star_invitation_dismissed: bool,
    #[serde(default)]
    tips_shown: Vec<String>,
}

/// What one launch offers. The star invitation is built later, once the
/// GitHub CLI check finishes.
#[derive(Debug, Default)]
pub(crate) struct LaunchOffers {
    pub(crate) star_invitation: bool,
    pub(crate) tip: Option<Notice>,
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

/// Whether the nori-skillsets CLI (or its legacy `nori-ai` name) is on `PATH`.
pub(crate) fn skillsets_installed() -> bool {
    which::which("nori-skillsets").is_ok() || which::which("nori-ai").is_ok()
}

/// Count one interactive launch and decide what it offers.
/// `skillsets_installed` is asked only on launches that offer a tip.
pub(crate) fn record_launch(
    nori_home: &Path,
    skillsets_installed: impl FnOnce() -> bool,
) -> anyhow::Result<LaunchOffers> {
    let mut state = read_state(nori_home)?;
    state.launches = state.launches.saturating_add(1);
    let mut offers = LaunchOffers {
        star_invitation: !state.star_invitation_dismissed && state.launches % STAR_EVERY == 0,
        tip: None,
    };
    if state.launches % TIP_EVERY == 0 && state.launches % (TIP_EVERY * STAR_EVERY) != 0 {
        let skillsets_installed = skillsets_installed();
        if let Some(tip) = tips::TIPS.iter().find(|tip| {
            (!tip.only_without_skillsets || !skillsets_installed)
                && !state.tips_shown.iter().any(|shown| shown == tip.id)
        }) {
            state.tips_shown.push(tip.id.to_string());
            offers.tip = Some(tips::notice(tip));
        }
    }
    write_state(nori_home, &state)?;
    Ok(offers)
}

/// The user pressed Esc or Tab on the star invitation: never offer it again.
pub(crate) fn record_dismissal(nori_home: &Path) -> anyhow::Result<()> {
    let mut state = read_state(nori_home)?;
    state.star_invitation_dismissed = true;
    write_state(nori_home, &state)
}

#[cfg(test)]
mod tests;
