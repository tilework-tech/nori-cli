use super::*;
use crate::history_cell::notice::Notice;
use crate::history_cell::notice::NoticeAction;
use crate::history_cell::notice::fixtures::NoticeSpecimen;
use pretty_assertions::assert_eq;

fn invitation() -> Notice {
    Notice::new("nori", "invitation", "Star the repo.")
        .with_id(crate::nori::launch_notices::star::STAR_NOTICE_ID)
        .with_action(NoticeAction::new(
            crate::nori::launch_notices::star::OPEN_REPO_ACTION,
            "open the repo",
            "Opening the repo.",
        ))
        .with_later("github.com/example/repo")
}

fn history_text(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> Vec<String> {
    drain_insert_history(rx)
        .iter()
        .map(|lines| lines_to_single_string(lines))
        .collect()
}

fn press(chat: &mut ChatWidget, code: KeyCode) {
    chat.handle_key_event(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn an_offered_notice_shows_above_the_composer_without_entering_history() {
    let (mut chat, mut rx, _ops) = make_chatwidget_manual();

    chat.offer_notice(invitation());

    let height = chat.bottom_pane.desired_height(80);
    let area = ratatui::layout::Rect::new(0, 0, 80, height);
    let mut buf = ratatui::buffer::Buffer::empty(area);
    chat.bottom_pane.render(area, &mut buf);
    let screen: String = (0..height)
        .map(|y| {
            (0..80)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect::<String>()
                + "\n"
        })
        .collect();
    assert!(screen.contains("▎ Star the repo."), "{screen}");
    assert!(
        screen.find("Star the repo.") < screen.find("〉"),
        "{screen}"
    );
    assert_eq!(history_text(&mut rx), Vec::<String>::new());
}

#[test]
fn typing_and_sending_settles_the_notice_and_sends_the_draft_once() {
    let (mut chat, mut rx, _ops) = make_chatwidget_manual();
    chat.offer_notice(invitation());

    type_text(&mut chat, "hello there");
    press(&mut chat, KeyCode::Enter);
    press(&mut chat, KeyCode::Enter);

    let mut history = Vec::new();
    let mut session_requests = 0;
    while let Ok(event) = rx.try_recv() {
        match event {
            AppEvent::InsertHistoryCell(cell) => {
                history.push(lines_to_single_string(&cell.display_lines(80)));
            }
            AppEvent::NewSession | AppEvent::StartForInput => session_requests += 1,
            _ => {}
        }
    }
    assert_eq!(history.len(), 1, "{history:#?}");
    assert!(history[0].contains("Star the repo."));
    assert!(history[0].contains("github.com/example/repo"));
    assert_eq!(session_requests, 1);
    assert_eq!(
        chat.initial_user_message.as_ref().map(|m| m.text.as_str()),
        Some("hello there")
    );
    assert!(chat.bottom_pane.active_notice().is_none());
}

#[test]
fn tab_on_an_empty_prompt_opens_the_repo_through_the_app() {
    let (mut chat, mut rx, _ops) = make_chatwidget_manual();
    chat.offer_notice(invitation());

    press(&mut chat, KeyCode::Tab);

    let mut opened = Vec::new();
    let mut history = Vec::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            AppEvent::OpenUrlInBrowser(url) => opened.push(url),
            AppEvent::InsertHistoryCell(cell) => {
                history.push(lines_to_single_string(&cell.display_lines(80)));
            }
            _ => {}
        }
    }
    assert_eq!(
        opened,
        vec![crate::nori::launch_notices::star::REPO_URL.to_string()]
    );
    assert!(
        history
            .iter()
            .any(|cell| cell.contains("✓ Opening the repo.")),
        "{history:#?}"
    );
    assert!(chat.bottom_pane.active_notice().is_none());
}

#[test]
fn esc_during_a_running_turn_keeps_the_notice() {
    let (mut chat, mut rx, _ops) = make_chatwidget_manual();
    chat.offer_notice(invitation());
    chat.bottom_pane.set_task_running(true);

    press(&mut chat, KeyCode::Esc);

    assert!(chat.bottom_pane.active_notice().is_some());
    assert!(
        history_text(&mut rx)
            .iter()
            .all(|cell| !cell.contains("Star the repo."))
    );
}

#[test]
fn esc_on_an_idle_empty_prompt_clears_the_invitation_without_adding_history() {
    let (mut chat, mut rx, _ops) = make_chatwidget_manual();
    chat.offer_notice(invitation());

    press(&mut chat, KeyCode::Esc);

    assert!(chat.bottom_pane.active_notice().is_none());
    assert_eq!(history_text(&mut rx), Vec::<String>::new());
}

#[test]
fn esc_skips_the_tip_and_tab_records_only_the_next_invitation() {
    let (mut chat, mut rx, _ops) = make_chatwidget_manual();
    chat.offer_notice(NoticeSpecimen::Tip.notice());
    chat.offer_notice(invitation());

    press(&mut chat, KeyCode::Esc);
    press(&mut chat, KeyCode::Tab);

    insta::assert_snapshot!(history_text(&mut rx).join(""), @r"
      ▎ nori · invitation
      ▎ Star the repo.
      ▎ ✓ Opening the repo.
    ");
}

#[test]
fn a_waiting_notice_moves_to_the_next_session_widget() {
    let (mut chat, _rx, _ops) = make_chatwidget_manual();
    let (mut next, _next_rx, _next_ops) = make_chatwidget_manual();
    chat.offer_notice(invitation());

    for notice in chat.take_notices() {
        next.offer_notice(notice);
    }

    assert!(chat.bottom_pane.active_notice().is_none());
    assert_eq!(next.bottom_pane.active_notice(), Some(&invitation()));
}

#[test]
fn an_active_notice_takes_esc_before_rewind_does() {
    let (mut chat, _rx, _ops) = make_chatwidget_manual();
    assert!(chat.is_normal_backtrack_mode());

    chat.offer_notice(invitation());
    assert!(!chat.is_normal_backtrack_mode());

    press(&mut chat, KeyCode::Esc);
    assert!(chat.bottom_pane.active_notice().is_none());
    assert!(chat.is_normal_backtrack_mode());
}

fn notice_events(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> Vec<String> {
    let mut seen = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let AppEvent::NoticeDismissed(id) = event {
            seen.push(id.to_string());
        }
    }
    seen
}

#[test]
fn esc_or_tab_on_the_star_invitation_reports_a_dismissal_but_sending_does_not() {
    let star = crate::nori::launch_notices::star::STAR_NOTICE_ID.to_string();
    for key in [KeyCode::Esc, KeyCode::Tab] {
        let (mut chat, mut rx, _ops) = make_chatwidget_manual();
        chat.offer_notice(invitation());
        press(&mut chat, key);
        assert_eq!(notice_events(&mut rx), vec![star.clone()], "{key:?}");
    }

    let (mut chat, mut rx, _ops) = make_chatwidget_manual();
    chat.offer_notice(invitation());
    type_text(&mut chat, "hello");
    press(&mut chat, KeyCode::Enter);
    assert_eq!(notice_events(&mut rx), Vec::<String>::new());
}

#[test]
fn the_agent_variant_drafts_the_star_prompt_without_sending_it() {
    let (mut chat, mut rx, _ops) = make_chatwidget_manual();
    chat.offer_notice(crate::nori::launch_notices::star::star_invitation(true));

    press(&mut chat, KeyCode::Tab);

    assert_eq!(
        chat.composer_text(),
        crate::nori::launch_notices::star::STAR_PROMPT
    );
    let mut sent = 0;
    while let Ok(event) = rx.try_recv() {
        if matches!(
            event,
            AppEvent::NewSession | AppEvent::StartForInput | AppEvent::OpenUrlInBrowser(_)
        ) {
            sent += 1;
        }
    }
    assert_eq!(sent, 0);
}
