//! Harness-managed subagents, fed through the normal ACP-to-TUI path from
//! sanitized fixtures of each adapter's wire shape
//! (`tui/tests/fixtures/harness_subagents/`).

use super::*;
use nori_protocol::acp::v1 as acp;
use pretty_assertions::assert_eq;

const CLAUDE_PARALLEL: &str =
    include_str!("../../../tests/fixtures/harness_subagents/claude_parallel.jsonl");
const CLAUDE_OUTCOMES: &str =
    include_str!("../../../tests/fixtures/harness_subagents/claude_outcomes.jsonl");
const CLAUDE_BACKGROUND: &str =
    include_str!("../../../tests/fixtures/harness_subagents/claude_background.jsonl");
const CODEX_V2_ACTIVITY: &str =
    include_str!("../../../tests/fixtures/harness_subagents/codex_v2_activity.jsonl");
const CODEX_V2_INTERRUPT: &str =
    include_str!("../../../tests/fixtures/harness_subagents/codex_v2_interrupt.jsonl");
const CODEX_V1_COLLAB: &str =
    include_str!("../../../tests/fixtures/harness_subagents/codex_v1_collab.jsonl");
const CODEX_V1_COLLAB_RUNNING: &str =
    include_str!("../../../tests/fixtures/harness_subagents/codex_v1_collab_running.jsonl");
const OPENCODE_TASK: &str =
    include_str!("../../../tests/fixtures/harness_subagents/opencode_task.jsonl");
const OPENCODE_CHILD_SESSION: &str =
    include_str!("../../../tests/fixtures/harness_subagents/opencode_child_session.jsonl");
const AMBIGUOUS_TOOLS: &str =
    include_str!("../../../tests/fixtures/harness_subagents/ambiguous_tools.jsonl");

fn fixture_events(fixture: &str) -> Vec<nori_protocol::SessionEvent> {
    fixture
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let notification: acp::SessionNotification =
                serde_json::from_str(line).expect("fixture line is a session notification");
            nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Notification(
                acp::AgentNotification::SessionNotification(notification),
            ))
        })
        .collect()
}

fn send(chat: &mut ChatWidget, events: Vec<nori_protocol::SessionEvent>) {
    let generation = chat.session_generation;
    for event in events {
        chat.handle_session_event(generation, event);
    }
}

fn start_prompt(chat: &mut ChatWidget) {
    send(
        chat,
        vec![nori_protocol::SessionEvent::Nori(
            nori_protocol::NoriEvent::SessionPhaseChanged(nori_protocol::SessionPhase::Prompting {
                request_id: acp::RequestId::Str("local-prompt".to_string()),
            }),
        )],
    );
}

fn complete_prompt(chat: &mut ChatWidget, stop_reason: acp::StopReason) {
    chat.handle_client_event(crate::presentation::ClientEvent::PromptCompleted(
        crate::presentation::PromptCompleted {
            stop_reason,
            last_agent_message: None,
            failure: None,
        },
    ));
}

/// A parent agent running a turn that replays `fixture`.
fn parent_running(
    agent_slug: &str,
    fixture: &str,
) -> (ChatWidget, tokio::sync::mpsc::UnboundedReceiver<AppEvent>) {
    let (mut chat, rx, _) = make_chatwidget_for_agent(agent_slug);
    start_prompt(&mut chat);
    send(&mut chat, fixture_events(fixture));
    (chat, rx)
}

fn render_bottom_pane_at(chat: &ChatWidget, width: u16) -> String {
    use crate::render::renderable::Renderable;
    let area = ratatui::layout::Rect::new(0, 0, width, chat.bottom_pane.desired_height(width));
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    chat.bottom_pane.render(area, &mut buffer);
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

/// The strip's own rows, for snapshots that must not depend on the status
/// line's elapsed time or the composer's placeholder.
fn render_strip(chat: &ChatWidget, width: u16) -> String {
    use crate::render::renderable::Renderable;
    let strip = chat.bottom_pane.harness_subagents();
    let area = ratatui::layout::Rect::new(0, 0, width, strip.desired_height(width));
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    strip.render(area, &mut buffer);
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

fn tagged_claude_child(id: &str, parent: &str, title: &str) -> nori_protocol::SessionEvent {
    let line = serde_json::json!({
        "sessionId": "root",
        "update": {
            "sessionUpdate": "tool_call",
            "toolCallId": id,
            "status": "pending",
            "kind": "read",
            "title": title,
            "rawInput": {"file_path": title},
            "_meta": {"claudeCode": {"toolName": "Read", "parentToolUseId": parent}}
        }
    });
    fixture_events(&line.to_string()).remove(0)
}

fn render_bottom_pane(chat: &ChatWidget) -> String {
    render_bottom_pane_at(chat, 100)
}

fn history(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> String {
    let mut text = String::new();
    while let Ok(event) = rx.try_recv() {
        if let AppEvent::InsertHistoryCell(cell) = event {
            text.push_str(&lines_to_single_string(&cell.display_lines(100)));
        }
    }
    text
}

fn agent_tool_call(id: &str, description: &str) -> nori_protocol::SessionEvent {
    let line = serde_json::json!({
        "sessionId": "root",
        "update": {
            "sessionUpdate": "tool_call",
            "toolCallId": id,
            "status": "pending",
            "kind": "think",
            "title": description,
            "rawInput": {"description": description, "subagent_type": "general-purpose", "prompt": description},
            "_meta": {"claudeCode": {"toolName": "Agent"}}
        }
    });
    fixture_events(&line.to_string()).remove(0)
}

#[test]
fn claude_concurrent_children_show_harness_counts_and_latest_activity() {
    let (chat, mut rx) = parent_running("claude-code", CLAUDE_PARALLEL);

    let pane = render_bottom_pane(&chat);
    assert!(
        pane.contains("Claude Code subagents · 1 working · 1 done"),
        "{pane}"
    );
    assert!(pane.contains("Summarize test layout"), "{pane}");
    assert!(pane.contains("ls tests"), "{pane}");
    insta::assert_snapshot!("claude_parallel_strip", render_strip(&chat, 100));

    let transcript = history(&mut rx);
    assert!(transcript.contains("Summarize test layout"), "{transcript}");
}

#[test]
fn preview_follows_the_most_recently_active_child() {
    let (mut chat, _rx) = parent_running("claude-code", CLAUDE_PARALLEL);

    send(
        &mut chat,
        vec![tagged_claude_child(
            "toolu_child_b2",
            "toolu_parent_b",
            "tests/harness.rs",
        )],
    );

    let strip = render_strip(&chat, 100);
    assert!(strip.contains("tests/harness.rs"), "{strip}");
    assert!(!strip.contains("ls tests"), "{strip}");
}

#[test]
fn claude_failed_and_cancelled_children_are_reported_separately() {
    let (chat, _rx) = parent_running("claude-code", CLAUDE_OUTCOMES);

    let pane = render_bottom_pane(&chat);
    assert!(
        pane.contains("Claude Code subagents · 1 failed · 1 cancelled"),
        "{pane}"
    );
    assert!(!pane.contains("done"), "{pane}");
}

#[test]
fn claude_background_child_keeps_working_after_its_launch_call_completes() {
    let (chat, _rx) = parent_running("claude-code", CLAUDE_BACKGROUND);

    let pane = render_bottom_pane(&chat);
    assert!(pane.contains("Claude Code subagents · 1 working"), "{pane}");
    assert!(pane.contains("Watch the build"), "{pane}");
    assert!(pane.contains("cargo build"), "{pane}");
}

#[test]
fn codex_activity_tracks_each_thread_from_start_to_completion() {
    let (chat, mut rx) = parent_running("codex", CODEX_V2_ACTIVITY);

    let pane = render_bottom_pane(&chat);
    assert!(
        pane.contains("Codex subagents · 1 working · 1 done"),
        "{pane}"
    );
    let strip = render_strip(&chat, 100);
    assert!(
        strip
            .lines()
            .nth(1)
            .is_some_and(|line| line.trim_start().starts_with('a')),
        "{strip}"
    );
    insta::assert_snapshot!("codex_activity_strip", strip);

    let transcript = history(&mut rx);
    assert!(transcript.contains("echo hello"), "{transcript}");
}

#[test]
fn codex_interrupted_thread_is_cancelled_not_done() {
    let (chat, _rx) = parent_running("codex", CODEX_V2_INTERRUPT);

    let pane = render_bottom_pane(&chat);
    assert!(pane.contains("Codex subagents · 1 cancelled"), "{pane}");
    assert!(!pane.contains("done"), "{pane}");
}

#[test]
fn codex_collab_states_report_prompts_and_errors() {
    let (chat, _rx) = parent_running("codex", CODEX_V1_COLLAB);

    let pane = render_bottom_pane(&chat);
    assert!(
        pane.contains("Codex subagents · 1 done · 1 failed"),
        "{pane}"
    );
    insta::assert_snapshot!("codex_collab_strip", render_strip(&chat, 100));
}

#[test]
fn codex_collab_children_work_until_their_state_changes() {
    let (chat, _rx) = parent_running("codex", CODEX_V1_COLLAB_RUNNING);

    let pane = render_bottom_pane(&chat);
    assert!(pane.contains("Codex subagents · 2 working"), "{pane}");
    assert!(pane.contains("Benchmark the parser."), "{pane}");
}

#[test]
fn opencode_task_tool_shows_its_description_and_failure() {
    let (chat, _rx) = parent_running("opencode", OPENCODE_TASK);

    let pane = render_bottom_pane(&chat);
    assert!(
        pane.contains("OpenCode subagents · 1 working · 1 failed"),
        "{pane}"
    );
    assert!(pane.contains("Read the config loader"), "{pane}");
    insta::assert_snapshot!("opencode_task_strip", render_strip(&chat, 100));
}

#[test]
fn opencode_child_session_shows_the_childs_latest_activity() {
    let (chat, _rx) = parent_running("opencode", OPENCODE_CHILD_SESSION);

    let pane = render_bottom_pane(&chat);
    assert!(pane.contains("OpenCode subagents · 1 working"), "{pane}");
    assert!(pane.contains("Map the router"), "{pane}");
    assert!(pane.contains("Read src/router.ts"), "{pane}");
    assert!(!pane.contains("Map the router: Read"), "{pane}");
}

#[test]
fn ambiguous_tools_and_unknown_formats_leave_the_pane_unchanged() {
    for agent in ["claude-code", "codex", "opencode", "gemini"] {
        let (mut chat, mut rx, _) = make_chatwidget_for_agent(agent);
        start_prompt(&mut chat);
        let before = render_bottom_pane(&chat);

        send(&mut chat, fixture_events(AMBIGUOUS_TOOLS));

        assert_eq!(render_bottom_pane(&chat), before, "agent {agent}");
        let transcript = history(&mut rx);
        assert!(
            transcript.contains("notes.md"),
            "agent {agent}: {transcript}"
        );
    }
}

#[test]
fn strip_clears_when_the_parent_turn_ends() {
    for stop_reason in [acp::StopReason::EndTurn, acp::StopReason::Cancelled] {
        let (mut chat, _rx) = parent_running("claude-code", CLAUDE_PARALLEL);

        complete_prompt(&mut chat, stop_reason);

        let pane = render_bottom_pane(&chat);
        assert!(!pane.contains("subagents"), "{stop_reason:?}: {pane}");
    }
}

#[test]
fn strip_clears_when_the_parent_turn_fails() {
    let (mut chat, _rx) = parent_running("claude-code", CLAUDE_PARALLEL);

    send(
        &mut chat,
        vec![nori_protocol::SessionEvent::Nori(
            nori_protocol::NoriEvent::RequestFailed(nori_protocol::RequestFailure {
                request_id: Some(acp::RequestId::Str("local-prompt".to_string())),
                message: "ACP prompt failed: Internal error".into(),
                kind: nori_protocol::RequestFailureKind::Fatal,
            }),
        )],
    );

    let pane = render_bottom_pane(&chat);
    assert!(!pane.contains("subagents"), "{pane}");
}

#[test]
fn late_child_activity_after_the_turn_ends_does_not_restore_the_strip() {
    let (mut chat, _rx) = parent_running("claude-code", CLAUDE_BACKGROUND);
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    send(
        &mut chat,
        vec![tagged_claude_child(
            "toolu_child_bg2",
            "toolu_parent_bg",
            "target/build.log",
        )],
    );
    let after_end = render_bottom_pane(&chat);
    assert!(!after_end.contains("subagents"), "{after_end}");

    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![tagged_claude_child(
            "toolu_child_bg3",
            "toolu_parent_bg",
            "target/build.log",
        )],
    );
    let next_turn = render_bottom_pane(&chat);
    assert!(!next_turn.contains("subagents"), "{next_turn}");
}

#[test]
fn unsettled_children_do_not_return_on_the_next_turn() {
    let (mut chat, _rx) = parent_running("claude-code", CLAUDE_PARALLEL);
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    start_prompt(&mut chat);

    let pane = render_bottom_pane(&chat);
    assert!(!pane.contains("subagents"), "{pane}");
}

#[test]
fn replayed_history_does_not_show_a_strip() {
    let (mut chat, _rx, _) = make_chatwidget_for_agent("claude-code");
    let mut events = vec![nori_protocol::SessionEvent::Nori(
        nori_protocol::NoriEvent::ReplayStarted(nori_protocol::ReplayStarted {
            source: nori_protocol::ReplaySource::Agent,
        }),
    )];
    events.extend(fixture_events(CLAUDE_PARALLEL));
    events.push(nori_protocol::SessionEvent::Nori(
        nori_protocol::NoriEvent::ReplayFinished,
    ));

    send(&mut chat, events);

    let pane = render_bottom_pane(&chat);
    assert!(!pane.contains("subagents"), "{pane}");

    start_prompt(&mut chat);
    send(&mut chat, fixture_events(CLAUDE_BACKGROUND));
    let live = render_bottom_pane(&chat);
    assert!(live.contains("Claude Code subagents · 1 working"), "{live}");
}

#[test]
fn strip_clips_to_narrow_widths_without_wrapping() {
    let (chat, _rx) = parent_running("claude-code", CLAUDE_PARALLEL);

    let medium = render_strip(&chat, 40);
    assert_eq!(medium.lines().count(), 2, "{medium}");
    assert!(medium.contains("Claude Code subagents"), "{medium}");
    assert!(medium.lines().any(|line| line.ends_with('…')), "{medium}");
    insta::assert_snapshot!("claude_parallel_strip_width_40", medium);

    let narrow = render_strip(&chat, 24);
    assert_eq!(narrow.lines().count(), 2, "{narrow}");
    assert!(narrow.lines().all(|line| line.ends_with('…')), "{narrow}");
    insta::assert_snapshot!("claude_parallel_strip_width_24", narrow);
}

#[test]
fn many_concurrent_children_stay_within_two_lines() {
    let (mut chat, _rx, _) = make_chatwidget_for_agent("claude-code");
    start_prompt(&mut chat);
    let without_children = chat.bottom_pane.desired_height(100);

    let events = (1..=9)
        .map(|n| agent_tool_call(&format!("toolu_many_{n}"), &format!("Shard {n}")))
        .collect();
    send(&mut chat, events);

    assert_eq!(chat.bottom_pane.desired_height(100), without_children + 2);
    let pane = render_bottom_pane(&chat);
    assert!(pane.contains("Claude Code subagents · 9 working"), "{pane}");
}

/// Children with their own harness session IDs never become sessions the
/// CLI lists, adopts as switchable, or steers.
#[test]
fn harness_children_are_not_registered_as_cli_sessions() {
    for (agent, fixture) in [
        ("claude-code", CLAUDE_PARALLEL),
        ("codex", CODEX_V2_ACTIVITY),
        ("opencode", OPENCODE_CHILD_SESSION),
    ] {
        let (chat, _rx) = parent_running(agent, fixture);

        assert!(render_bottom_pane(&chat).contains("subagents"), "{agent}");
        let manager = chat.session_manager.as_ref().expect("session manager");
        assert_eq!(manager.list().len(), 0, "{agent}");
    }
}

#[test]
fn composer_stays_usable_while_children_work() {
    let (mut chat, _rx) = parent_running("claude-code", CLAUDE_PARALLEL);

    type_text(&mut chat, "follow-up");

    let pane = render_bottom_pane(&chat);
    assert!(pane.contains("Claude Code subagents"), "{pane}");
    assert!(pane.contains("follow-up"), "{pane}");
}

fn update_event(update: serde_json::Value) -> nori_protocol::SessionEvent {
    let line = serde_json::json!({"sessionId": "root", "update": update});
    fixture_events(&line.to_string()).remove(0)
}

#[test]
fn background_activity_does_not_carry_into_a_foreground_prompt() {
    let (mut chat, _rx, _) = make_chatwidget_for_agent("opencode");
    let mut events = fixture_events(OPENCODE_CHILD_SESSION);
    let child_activity = events.split_off(2);
    send(&mut chat, child_activity);
    let background = render_bottom_pane(&chat);
    assert!(
        background.contains("OpenCode subagents · 1 working"),
        "{background}"
    );

    start_prompt(&mut chat);

    let foreground = render_bottom_pane(&chat);
    assert!(!foreground.contains("subagents"), "{foreground}");
}

#[test]
fn late_launch_updates_do_not_revive_ended_children() {
    let late_updates = [
        (
            "claude-code",
            CLAUDE_PARALLEL,
            serde_json::json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "toolu_parent_b",
                "status": "completed",
                "rawInput": {"description": "Summarize test layout", "subagent_type": "general-purpose"},
                "_meta": {"claudeCode": {"toolName": "Agent"}}
            }),
        ),
        (
            "codex",
            CODEX_V2_ACTIVITY,
            serde_json::json!({
                "sessionUpdate": "tool_call",
                "toolCallId": "subagent-completed-a",
                "kind": "other",
                "title": "Complete subagent a",
                "status": "in_progress",
                "rawInput": {"agentThreadId": "thread-a", "agentPath": "/root/a", "activityKind": "completed"}
            }),
        ),
        (
            "codex",
            CODEX_V1_COLLAB_RUNNING,
            serde_json::json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "call_wait_2",
                "status": "completed",
                "rawInput": {"prompt": null, "senderThreadId": "thread-root", "receiverThreadIds": ["thread-m"],
                    "agentsStates": {"thread-m": {"status": "running", "message": null}}, "status": "completed"}
            }),
        ),
        (
            "opencode",
            OPENCODE_TASK,
            serde_json::json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "toolu_t1",
                "status": "completed",
                "kind": "think",
                "rawInput": {"description": "Read the config loader", "subagent_type": "explore"}
            }),
        ),
    ];
    for (agent, fixture, late) in late_updates {
        let (mut chat, _rx) = parent_running(agent, fixture);
        complete_prompt(&mut chat, acp::StopReason::EndTurn);

        send(&mut chat, vec![update_event(late)]);

        let pane = render_bottom_pane(&chat);
        assert!(!pane.contains("subagents"), "{agent}: {pane}");
    }
}

#[test]
fn status_only_updates_do_not_reapply_stale_collab_states() {
    let (mut chat, _rx) = parent_running("codex", CODEX_V1_COLLAB);

    send(
        &mut chat,
        vec![update_event(serde_json::json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_spawn_1",
            "status": "completed"
        }))],
    );

    let strip = render_strip(&chat, 100);
    assert!(
        strip.contains("Codex subagents · 1 done · 1 failed"),
        "{strip}"
    );
}

#[test]
fn untagged_progress_after_a_child_call_completes_still_reaches_its_subagent() {
    let (mut chat, _rx) = parent_running("claude-code", CLAUDE_BACKGROUND);
    send(
        &mut chat,
        vec![
            update_event(serde_json::json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "toolu_child_bg1",
                "status": "completed",
                "content": [{"type": "content", "content": {"type": "text", "text": "build output"}}],
                "_meta": {"claudeCode": {"toolName": "Bash", "parentToolUseId": "toolu_parent_bg"}}
            })),
            update_event(serde_json::json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "toolu_child_bg1",
                "title": "cargo build --release",
                "_meta": {"claudeCode": {"toolName": "Bash"}}
            })),
        ],
    );

    let strip = render_strip(&chat, 100);
    assert!(strip.contains("cargo build --release"), "{strip}");
}
