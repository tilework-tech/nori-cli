//! The `/settings` toggle for showing agent thought text in history.

use super::*;
use crate::nori::config_picker::SettingsItem;
use nori_config::NoriConfigEdits as ConfigEditsBuilder;

impl App {
    /// Saves `tui.thoughts_in_history`. Thought blocks that already reached
    /// history stay. The pending block follows the new value immediately.
    pub(super) async fn persist_thoughts_in_history_setting(&mut self, enabled: bool) {
        if let Err(err) = ConfigEditsBuilder::new(&self.config.nori_home)
            .set_path(&["tui", "thoughts_in_history"], enabled)
            .apply()
            .await
        {
            tracing::error!(error = %err, "failed to persist thoughts_in_history setting");
            self.chat_widget
                .add_error_message(format!("Failed to save thoughts_in_history setting: {err}"));
            return;
        }
        self.config.thoughts_in_history = enabled;
        self.chat_widget.set_thoughts_in_history(enabled);
        for (_, parked) in self.session_deck.parked_sessions_mut() {
            parked.widget.set_thoughts_in_history(enabled);
        }
        if let Some(CandidateAgent::Activating { widget, .. }) = &mut self.candidate_agent {
            widget.set_thoughts_in_history(enabled);
        }
        // Reopening shows the new value without inserting a history cell,
        // which would prematurely commit the thought in progress.
        self.chat_widget
            .reopen_settings_focused(SettingsItem::ThoughtsInHistory);
    }
}
