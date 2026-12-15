//! Notices between the transcript and the composer: offering them, letting
//! them take Tab and Esc, and moving them into history.

use crossterm::event::KeyEvent;

use super::ChatWidget;
use crate::app_event::AppEvent;
use crate::history_cell::notice::Notice;
use crate::history_cell::notice::NoticeKey;
use crate::nori::launch_notices::star as star_invitation;

impl ChatWidget {
    pub(crate) fn offer_notice(&mut self, notice: Notice) {
        self.bottom_pane.offer_notice(notice);
    }

    /// Waiting notices belong to the terminal, not the session: they move to
    /// whichever widget comes on screen next.
    pub(crate) fn take_notices(&mut self) -> Vec<Notice> {
        self.bottom_pane.take_notices()
    }

    /// Returns true when the active notice used the key.
    pub(super) fn handle_notice_key(&mut self, key: KeyEvent) -> bool {
        if self.exiting {
            return false;
        }
        let NoticeKey::Settled { invoked, notice } = self.bottom_pane.handle_notice_key(key) else {
            return false;
        };
        if let Some(id) = notice.id() {
            self.app_event_tx.send(AppEvent::NoticeDismissed(id));
        }
        let Some(action) = invoked else {
            return true;
        };
        self.add_boxed_history(notice);
        match action {
            star_invitation::OPEN_REPO_ACTION => self.app_event_tx.send(
                AppEvent::OpenUrlInBrowser(star_invitation::REPO_URL.to_string()),
            ),
            star_invitation::DRAFT_STAR_PROMPT_ACTION => {
                self.set_composer_text(star_invitation::STAR_PROMPT.to_string());
            }
            other => tracing::warn!("notice action {other} has no handler"),
        }
        true
    }

    /// A prompt is about to be sent: waiting notices go into history first.
    pub(super) fn settle_notices_for_prompt(&mut self) {
        for notice in self.bottom_pane.settle_notices_for_prompt() {
            self.add_to_history(notice);
        }
    }
}
