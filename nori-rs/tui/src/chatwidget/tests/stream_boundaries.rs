//! A notice that arrives while an answer streams (a hook's output, a warning)
//! lands between paragraphs of the answer, never inside one, and after every
//! line of the answer that had already arrived.

use super::*;
use pretty_assertions::assert_eq;

fn answer(text: &str) -> nori_protocol::SessionEvent {
    nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Notification(
        nori_protocol::acp::v1::AgentNotification::SessionNotification(
            nori_protocol::acp::v1::SessionNotification::new(
                "session",
                nori_protocol::acp::v1::SessionUpdate::AgentMessageChunk(
                    nori_protocol::acp::v1::ContentChunk::new(
                        nori_protocol::acp::v1::ContentBlock::Text(
                            nori_protocol::acp::v1::TextContent::new(text),
                        ),
                    ),
                ),
            ),
        ),
    ))
}

fn send(chat: &mut ChatWidget, text: &str) {
    let generation = chat.session_generation;
    chat.handle_session_event(generation, answer(text));
}

/// The text of every history row, in order.
fn history_rows(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> Vec<String> {
    let mut rows = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let AppEvent::InsertHistoryCell(cell) = event {
            for line in cell.display_lines(80) {
                let text: String = line
                    .spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect();
                let text = text.trim().trim_start_matches('•').trim().to_string();
                if !text.is_empty() {
                    rows.push(text);
                }
            }
        }
    }
    rows
}

#[test]
fn a_notice_mid_answer_lands_between_paragraphs_after_what_arrived() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionPhaseChanged(
            nori_protocol::SessionPhase::Prompting {
                request_id: nori_protocol::acp::v1::RequestId::Str("local-prompt".to_string()),
            },
        )),
    );

    send(&mut chat, "Alpha one.\n\nBeta two.\n\n");
    chat.on_commit_tick();
    chat.add_info_message("first notice".to_string(), None);
    send(&mut chat, "Gamma *starts\n");
    for _ in 0..4 {
        chat.on_commit_tick();
    }
    chat.add_info_message("lint hook passed".to_string(), None);
    send(&mut chat, "gamma ends* here.\n\n");
    chat.handle_client_event(crate::presentation::ClientEvent::PromptCompleted(
        crate::presentation::PromptCompleted {
            stop_reason: nori_protocol::acp::v1::StopReason::EndTurn,
            last_agent_message: None,
            failure: None,
        },
    ));

    let rows: Vec<String> = history_rows(&mut rx)
        .into_iter()
        .filter(|row| {
            ["Alpha", "Beta", "Gamma", "gamma", "notice", "lint hook"]
                .iter()
                .any(|word| row.contains(word))
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            "Alpha one.".to_string(),
            "Beta two.".to_string(),
            "first notice".to_string(),
            "lint hook passed".to_string(),
            "Gamma starts".to_string(),
            "gamma ends here.".to_string(),
        ]
    );
}

fn render_widget(chat: &ChatWidget) -> String {
    use crate::render::renderable::Renderable;
    let area = ratatui::layout::Rect::new(0, 0, 80, chat.desired_height(80));
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    chat.render(area, &mut buffer);
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_line_that_may_still_change_shows_below_the_history_until_it_settles() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    send(&mut chat, "Survey *in progress\n");
    for _ in 0..3 {
        chat.on_commit_tick();
    }
    assert!(
        history_rows(&mut rx)
            .iter()
            .all(|row| !row.contains("Survey")),
        "the line is not written to history yet"
    );
    let screen = render_widget(&chat);
    assert!(
        screen.contains("Survey *in progress"),
        "the line shows below the history:\n{screen}"
    );

    send(&mut chat, "done* now.\n\n");
    for _ in 0..3 {
        chat.on_commit_tick();
    }
    assert_eq!(
        history_rows(&mut rx),
        vec!["Survey in progress".to_string(), "done now.".to_string()]
    );
    assert!(!render_widget(&chat).contains("Survey"));
}

#[test]
fn a_long_waiting_paragraph_shows_only_its_newest_rows() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    // Eight lines that may still change, each wrapping onto two rows at 80
    // columns.
    let lines: String = (1..=8)
        .map(|n| {
            format!(
                "pending line {n:02} with enough synthetic words to wrap past the eighty column edge\n"
            )
        })
        .collect();
    send(&mut chat, &lines);
    chat.on_commit_tick();
    let screen = render_widget(&chat);
    let preview = screen.split("\n\n").next().unwrap_or_default();
    insta::assert_snapshot!("held_preview_newest_rows", preview);
}
