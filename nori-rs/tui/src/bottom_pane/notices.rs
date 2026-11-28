//! The notice shown between the transcript and the composer.

use crossterm::event::KeyEvent;

use super::BottomPane;
use crate::history_cell::notice::Notice;
use crate::history_cell::notice::NoticeKey;
use crate::history_cell::notice::PromptState;

impl BottomPane {
    pub(crate) fn offer_notice(&mut self, notice: Notice) {
        self.notices.offer(notice);
        self.request_redraw();
    }

    #[cfg(test)]
    pub(crate) fn active_notice(&self) -> Option<&Notice> {
        self.notices.active()
    }

    /// Let the active notice take Tab or Esc when nothing else would use them:
    /// an empty prompt with no running turn, popup, view, paste burst, or vim
    /// insert mode.
    pub(crate) fn handle_notice_key(&mut self, key: KeyEvent) -> NoticeKey {
        let prompt = PromptState {
            is_empty: self.composer.is_empty(),
            is_busy: self.is_task_running
                || self.has_active_overlay_or_popup()
                || self.composer.is_in_paste_burst()
                || self.composer.should_handle_vim_insert_escape(key),
        };
        let outcome = self.notices.handle_key(key, prompt);
        if matches!(outcome, NoticeKey::Settled { .. }) {
            self.request_redraw();
        }
        outcome
    }

    pub(crate) fn take_notices(&mut self) -> Vec<Notice> {
        self.notices.take_waiting()
    }

    /// A prompt is being sent: every waiting notice goes into history first.
    pub(crate) fn settle_notices_for_prompt(&mut self) -> Vec<Notice> {
        self.notices.on_submit()
    }
}
