//! `/registry`: open the checklist of agents, refresh it, and save it.

use std::time::Duration;

use nori_harness::agent_picker::AgentListing;
use nori_harness::agent_picker::AgentOrigin;
use nori_harness::catalog::CatalogStore;

use super::*;
use crate::nori::registry_picker::Freshness;
use crate::nori::registry_picker::OpenedFrom;
use crate::nori::registry_picker::RegistryPickerView;

/// The registry's own answer may be cached this long.
const FRESH_FOR: Duration = Duration::from_secs(5 * 60);
const REFRESH_TIMEOUT: Duration = Duration::from_secs(20);

impl App {
    /// Every agent the user can list. An agent that only this run knows, from
    /// `--agent-command` or `nori cloud`, is not theirs to list.
    pub(super) fn agent_listings(&self) -> Vec<AgentListing> {
        nori_harness::agent_picker::agent_listings()
            .into_iter()
            .filter(|listing| {
                listing.origin != AgentOrigin::Custom
                    || self
                        .config
                        .agents
                        .iter()
                        .any(|agent| agent.slug == listing.slug)
            })
            .collect()
    }

    /// Show the checklist at once from the copy on disk, and update it when the
    /// registry answers.
    pub(super) fn open_agent_registry(&mut self, opened_from: OpenedFrom) {
        let is_fresh =
            CatalogStore::current().is_ok_and(|catalog| !catalog.is_older_than(FRESH_FOR));
        let freshness = if is_fresh {
            Freshness::Current
        } else {
            let tx = self.app_event_tx.clone();
            tokio::spawn(async move {
                tx.send(AppEvent::AgentRegistryChecked {
                    freshness: check_registry().await,
                });
            });
            Freshness::Checking
        };
        self.chat_widget
            .show_agent_registry(RegistryPickerView::new(
                self.agent_listings(),
                freshness,
                opened_from,
                self.app_event_tx.clone(),
            ));
    }

    /// Save which agents `/agent` lists and use it from now on. Sessions of a
    /// hidden agent are not touched. Only agents in `listings`, the rows the
    /// person saw, can change: the registry may have grown since.
    pub(super) async fn save_agent_picker(
        &mut self,
        listings: Vec<AgentListing>,
        checked: Vec<String>,
        opened_from: OpenedFrom,
    ) {
        let selection = nori_harness::agent_picker::selection_of(
            &listings,
            &checked,
            &self.config.agent_picker,
        );
        if selection != self.config.agent_picker {
            if let Err(error) = nori_config::NoriConfigEdits::new(&self.config.nori_home)
                .set_agent_picker(&selection)
                .apply()
                .await
            {
                tracing::error!("failed to save the agent picker: {error:#}");
                self.chat_widget.add_error_message(format!(
                    "Couldn't save which agents /agent lists: {error:#}"
                ));
                return;
            }
            nori_harness::agent_picker::set_agent_picker(selection.clone());
            self.config.agent_picker = selection;
            self.sync_runtime_config();
            self.chat_widget
                .add_info_message(change_message(&listings, &checked), None);
        }
        if opened_from == OpenedFrom::AgentPicker {
            self.chat_widget.open_agent_popup();
        }
    }
}

async fn check_registry() -> Freshness {
    let refreshed = async {
        CatalogStore::current()?.refresh(REFRESH_TIMEOUT).await?;
        anyhow::Ok(())
    };
    match refreshed.await {
        Ok(()) => Freshness::Current,
        Err(error) => {
            tracing::warn!("{error:#}");
            let saved = CatalogStore::current()
                .ok()
                .and_then(|catalog| catalog.fetched_at())
                .map(|time| {
                    chrono::DateTime::<chrono::Local>::from(time)
                        .format("%Y-%m-%d")
                        .to_string()
                });
            Freshness::Offline { saved }
        }
    }
}

fn change_message(listings: &[AgentListing], checked: &[String]) -> String {
    let changed = |now_shown: bool| {
        listings
            .iter()
            .filter(|listing| {
                listing.shown != now_shown && checked.contains(&listing.slug) == now_shown
            })
            .map(|listing| listing.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut message = "Saved the agents /agent lists.".to_string();
    for (label, names) in [("Added", changed(true)), ("Hidden", changed(false))] {
        if !names.is_empty() {
            message.push_str(&format!(" {label}: {names}."));
        }
    }
    message
}
