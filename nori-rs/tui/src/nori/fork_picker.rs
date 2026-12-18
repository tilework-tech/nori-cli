//! Branch at a completed turn, resume a relative, or rewind before a user message.

use crate::app_event::AppEvent;
use crate::app_event::HarnessAction;
use crate::app_event_sender::AppEventSender;
use crate::bottom_pane::SelectionAction;
use crate::bottom_pane::SelectionItem;
use crate::bottom_pane::SelectionViewParams;
use crate::bottom_pane::popup_consts::standard_popup_hint_line;
use nori_harness::transcript::LineageEntry;

/// Maximum characters to show in a message preview in the picker.
const MAX_PREVIEW_CHARS: usize = 80;

/// Truncate a message to a single-line preview suitable for the picker.
fn truncate_preview(message: &str) -> String {
    let first_line = message.lines().next().unwrap_or("");
    if first_line.chars().count() > MAX_PREVIEW_CHARS {
        let truncated: String = first_line.chars().take(MAX_PREVIEW_CHARS).collect();
        format!("{truncated}…")
    } else if message.lines().count() > 1 {
        format!("{first_line}…")
    } else {
        first_line.to_string()
    }
}

/// Label for the branch-at-head entry, always the first item in the picker.
const BRANCH_FROM_CURRENT_LABEL: &str = "⎇ Branch from current point";

/// Numeric turn boundaries come from the recorder. A single turn can
/// contain multiple history cells, and replay can change their positions.
pub(crate) fn branch_picker_params(
    turns: Vec<String>,
    native: bool,
    current: &str,
    family: Vec<LineageEntry>,
    messages: Vec<(usize, String)>,
) -> SelectionViewParams {
    let branch = |name: String, turn| SelectionItem {
        name,
        actions: vec![Box::new(move |tx| {
            tx.send(AppEvent::HarnessAction(HarnessAction::Branch(turn)));
        })],
        dismiss_on_select: true,
        ..Default::default()
    };
    let count = turns.len();
    let mut items = Vec::new();
    if native || count > 0 {
        items.push(branch(
            BRANCH_FROM_CURRENT_LABEL.into(),
            (!native).then_some(count),
        ));
    }
    if family.len() > 1 {
        items.push(SelectionItem {
            name: "Resume a conversation".into(),
            is_header: true,
            ..Default::default()
        });
        for entry in family {
            let LineageEntry {
                session_id,
                project_id,
                title,
                depth,
                fork_turn,
                ..
            } = entry;
            let indent = "  ".repeat(depth);
            let point = match fork_turn {
                Some(turn) => format!("↳ T{turn} · "),
                None if depth > 0 => "↳ ".into(),
                None => String::new(),
            };
            let here = session_id == current;
            let id: String = session_id.chars().take(8).collect();
            let label = truncate_preview(&title);
            items.push(SelectionItem {
                name: format!("{indent}{point}{id}  {label}"),
                is_current: here,
                actions: vec![Box::new(move |tx| {
                    if !here {
                        tx.send(AppEvent::ResumeFork {
                            session_id: session_id.clone(),
                            project_id: project_id.clone(),
                        });
                    }
                })],
                dismiss_on_select: true,
                ..Default::default()
            });
        }
    }
    if count > 1 {
        items.push(SelectionItem {
            name: "Branch after a turn".into(),
            is_header: true,
            ..Default::default()
        });
        items.extend(
            turns
                .into_iter()
                .take(count - 1)
                .enumerate()
                .rev()
                .map(|(index, prompt)| {
                    let turn = index + 1;
                    branch(
                        format!("T{turn}  {}", truncate_preview(&prompt)),
                        Some(turn),
                    )
                }),
        );
    }
    if !messages.is_empty() {
        items.push(SelectionItem {
            name: "Rewind before a message".into(),
            is_header: true,
            ..Default::default()
        });
        items.extend(rewind_items(messages));
    }
    SelectionViewParams {
        title: Some("Fork conversation".into()),
        subtitle: Some(
            if native {
                "Branches share files. T marks the last shared turn."
            } else {
                "Native fork unavailable. Branches use the transcript."
            }
            .into(),
        ),
        items,
        initial_selected_idx: Some(0),
        footer_hint: Some(standard_popup_hint_line()),
        ..Default::default()
    }
    .picker()
}

fn rewind_items(messages: Vec<(usize, String)>) -> impl Iterator<Item = SelectionItem> {
    messages.into_iter().rev().map(|(cell_index, message)| {
        let preview = truncate_preview(&message);
        let actions: Vec<SelectionAction> = vec![Box::new(move |tx| {
            tx.send(AppEvent::ForkToMessage {
                cell_index,
                prefill: message.clone(),
            });
        })];
        SelectionItem {
            name: preview,
            description: None,
            is_current: false,
            actions,
            dismiss_on_select: true,
            ..Default::default()
        }
    })
}

/// Create selection view parameters for the fork picker.
///
/// # Arguments
/// * `messages` - List of `(cell_index, message_text)` tuples, ordered oldest-first
/// * `supports_fork` - Whether the agent advertises ACP `session/fork`; when
///   true the picker's first item branches at the current head
/// * `app_event_tx` - The app event sender for triggering fork events
///
/// When the agent supports `session/fork`, the first item branches at the
/// current head. The remaining items are the earlier user messages, displayed
/// newest-first (reversed from input order).
pub fn fork_picker_params(
    messages: Vec<(usize, String)>,
    supports_fork: bool,
    _app_event_tx: AppEventSender,
) -> SelectionViewParams {
    let mut items: Vec<SelectionItem> = Vec::new();
    if supports_fork {
        let branch_actions: Vec<SelectionAction> = vec![Box::new(|tx| {
            tx.send(AppEvent::BranchFromCurrent);
        })];
        items.push(SelectionItem {
            name: BRANCH_FROM_CURRENT_LABEL.to_string(),
            description: None,
            is_current: false,
            actions: branch_actions,
            dismiss_on_select: true,
            ..Default::default()
        });
    }
    items.extend(rewind_items(messages));

    let subtitle = if supports_fork {
        "Branch at the current point, or select a message to rewind to"
    } else {
        "Select a message to rewind to"
    };
    SelectionViewParams {
        title: Some("Fork conversation".to_string()),
        subtitle: Some(subtitle.to_string()),
        footer_hint: Some(standard_popup_hint_line()),
        items,
        is_searchable: false,
        ..Default::default()
    }
    .picker()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_event::AppEvent;
    use crate::bottom_pane::ListSelectionView;
    use crate::render::renderable::Renderable;
    use insta::assert_snapshot;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use tokio::sync::mpsc::unbounded_channel;

    fn make_tx() -> (
        AppEventSender,
        tokio::sync::mpsc::UnboundedReceiver<AppEvent>,
    ) {
        let (tx_raw, rx) = unbounded_channel::<AppEvent>();
        (AppEventSender::new(tx_raw), rx)
    }

    fn render_lines(view: &ListSelectionView, width: u16) -> String {
        let height = view.desired_height(width);
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        view.render(area, &mut buf);
        (0..area.height)
            .map(|row| {
                (0..area.width)
                    .map(|col| {
                        let symbol = buf[(area.x + col, area.y + row)].symbol();
                        if symbol.is_empty() { " " } else { symbol }.to_string()
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn family() -> Vec<LineageEntry> {
        [("parent", 0), ("left", 1), ("right", 1)]
            .into_iter()
            .map(|(id, depth)| LineageEntry {
                project_id: "project".into(),
                session_id: id.into(),
                title: id.into(),
                depth,
                fork_turn: (depth > 0).then_some(2),
            })
            .collect()
    }

    #[test]
    fn sibling_resumes_its_saved_conversation() {
        let (tx, mut rx) = make_tx();
        let params = branch_picker_params(
            vec!["one".into(), "two".into()],
            true,
            "left",
            family(),
            vec![(3, "one".into()), (9, "two".into())],
        );
        let right = params
            .items
            .iter()
            .find(|i| i.name.contains("right"))
            .unwrap();
        (right.actions[0])(&tx);
        assert!(
            matches!(rx.try_recv().unwrap(), AppEvent::ResumeFork { session_id, project_id, .. }
            if session_id == "right" && project_id == "project")
        );
        let rewind = params.items.last().unwrap();
        (rewind.actions[0])(&tx);
        assert!(
            matches!(rx.try_recv().unwrap(), AppEvent::ForkToMessage{cell_index: 3, prefill} if prefill=="one")
        );
        let view = ListSelectionView::new(params, tx);
        assert_snapshot!(
            "fork_picker_tree",
            render_lines(&view, 60)
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn selection_branches_after_the_requested_turn_even_without_native_fork() {
        for native in [false, true] {
            let (tx, mut rx) = make_tx();
            let params = branch_picker_params(
                vec!["one".into(), "two".into(), "three".into()],
                native,
                "left",
                family(),
                vec![(3, "one".into()), (9, "two".into()), (13, "three".into())],
            );
            let first = params
                .items
                .iter()
                .find(|i| i.name.contains("one"))
                .unwrap();
            (first.actions[0])(&tx);
            assert!(matches!(
                rx.try_recv().unwrap(),
                AppEvent::HarnessAction(HarnessAction::Branch(Some(1)))
            ));
            (params.items[0].actions[0])(&tx);
            let expected = (!native).then_some(3);
            assert!(
                matches!(rx.try_recv().unwrap(), AppEvent::HarnessAction(HarnessAction::Branch(turn)) if turn == expected)
            );
        }
    }

    #[test]
    fn fork_picker_with_no_messages_still_offers_branch() {
        let (tx, _rx) = make_tx();
        let params = fork_picker_params(vec![], true, tx);
        assert_eq!(params.items.len(), 1);
        assert_eq!(params.items[0].name, BRANCH_FROM_CURRENT_LABEL);
    }

    #[test]
    fn fork_picker_without_fork_support_omits_branch_entry() {
        let (tx, _rx) = make_tx();
        let messages = vec![(0, "only message".to_string())];
        let params = fork_picker_params(messages, false, tx);
        assert_eq!(params.items.len(), 1);
        assert_eq!(params.items[0].name, "only message");
    }

    #[test]
    fn fork_picker_branch_entry_is_first_even_with_messages() {
        let (tx, _rx) = make_tx();
        let messages = vec![(0, "only message".to_string())];
        let params = fork_picker_params(messages, true, tx);
        assert_eq!(params.items.len(), 2);
        assert_eq!(params.items[0].name, BRANCH_FROM_CURRENT_LABEL);
        assert_eq!(params.items[1].name, "only message");
    }

    #[test]
    fn fork_picker_branch_action_fires_branch_from_current() {
        let (tx, _rx) = make_tx();
        let params = fork_picker_params(vec![], true, tx);

        assert!(!params.items[0].actions.is_empty());
        let (verify_tx, mut verify_rx) = unbounded_channel::<AppEvent>();
        let verify_sender = AppEventSender::new(verify_tx);
        (params.items[0].actions[0])(&verify_sender);

        let event = verify_rx.try_recv().expect("should have received event");
        assert!(
            matches!(event, AppEvent::BranchFromCurrent),
            "expected BranchFromCurrent, got {event:?}"
        );
    }

    #[test]
    fn fork_picker_has_correct_title_and_subtitle() {
        let (tx, _rx) = make_tx();
        let messages = vec![(0, "Hello".to_string())];
        let params = fork_picker_params(messages, true, tx);

        assert_eq!(params.title.as_deref(), Some("Fork conversation"));
        assert!(params.subtitle.is_some());
    }

    #[test]
    fn fork_picker_items_are_newest_first() {
        let (tx, _rx) = make_tx();
        let messages = vec![
            (0, "first message".to_string()),
            (1, "second message".to_string()),
            (2, "third message".to_string()),
        ];
        let params = fork_picker_params(messages, true, tx);

        assert_eq!(params.items.len(), 4);
        assert_eq!(params.items[0].name, BRANCH_FROM_CURRENT_LABEL);
        assert_eq!(params.items[1].name, "third message");
        assert_eq!(params.items[2].name, "second message");
        assert_eq!(params.items[3].name, "first message");
    }

    #[test]
    fn fork_picker_truncates_long_messages() {
        let (tx, _rx) = make_tx();
        let long_msg = "a".repeat(200);
        let messages = vec![(0, long_msg.clone())];
        let params = fork_picker_params(messages, true, tx);

        assert_eq!(params.items.len(), 2);
        assert!(params.items[1].name.len() < long_msg.len());
        assert!(params.items[1].name.ends_with('…'));
    }

    #[test]
    fn fork_picker_truncates_multiline_messages() {
        let (tx, _rx) = make_tx();
        let messages = vec![(0, "first line\nsecond line\nthird line".to_string())];
        let params = fork_picker_params(messages, true, tx);

        assert_eq!(params.items.len(), 2);
        assert_eq!(params.items[1].name, "first line…");
    }

    #[test]
    fn fork_picker_action_fires_correct_event() {
        let (tx, _rx) = make_tx();
        let messages = vec![(0, "first".to_string()), (1, "second".to_string())];
        let params = fork_picker_params(messages, true, tx);

        // Item 0 is the branch entry; item 1 is the newest message (index 1).
        assert!(!params.items[1].actions.is_empty());
        let (verify_tx, mut verify_rx) = unbounded_channel::<AppEvent>();
        let verify_sender = AppEventSender::new(verify_tx);
        (params.items[1].actions[0])(&verify_sender);

        let event = verify_rx.try_recv().expect("should have received event");
        match event {
            AppEvent::ForkToMessage {
                cell_index,
                prefill,
            } => {
                assert_eq!(cell_index, 1);
                assert_eq!(prefill, "second");
            }
            other => panic!("expected ForkToMessage, got {other:?}"),
        }
    }

    #[test]
    fn fork_picker_action_for_oldest_message() {
        let (tx, _rx) = make_tx();
        let messages = vec![(0, "first".to_string()), (1, "second".to_string())];
        let params = fork_picker_params(messages, true, tx);

        // Last item in picker = oldest message (index 0).
        let (verify_tx, mut verify_rx) = unbounded_channel::<AppEvent>();
        let verify_sender = AppEventSender::new(verify_tx);
        (params.items[2].actions[0])(&verify_sender);

        let event = verify_rx.try_recv().expect("should have received event");
        match event {
            AppEvent::ForkToMessage {
                cell_index,
                prefill,
            } => {
                assert_eq!(cell_index, 0);
                assert_eq!(prefill, "first");
            }
            other => panic!("expected ForkToMessage, got {other:?}"),
        }
    }

    #[test]
    fn fork_picker_renders_branch_entry() {
        let (tx, _rx) = make_tx();
        let messages = vec![(0, "an earlier message".to_string())];
        let params = fork_picker_params(messages, true, tx.clone());
        let view = ListSelectionView::new(params, tx);
        assert_snapshot!("fork_picker_with_branch_entry", render_lines(&view, 60));
    }
}
