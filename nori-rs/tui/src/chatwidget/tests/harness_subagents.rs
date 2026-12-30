//! Harness-managed subagents, fed through the normal ACP-to-TUI path from
//! sanitized fixtures of each adapter's wire shape
//! (`tui/tests/fixtures/harness_subagents/`).

use std::time::Duration;

use super::*;
use crate::answer_guard::ManualClock;
use nori_protocol::acp::v1 as acp;
use pretty_assertions::assert_eq;

mod background;
mod live;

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
const CODEX_V1_WAIT_TIMEOUT: &str =
    include_str!("../../../tests/fixtures/harness_subagents/codex_v1_wait_timeout.jsonl");
const OPENCODE_TASK: &str =
    include_str!("../../../tests/fixtures/harness_subagents/opencode_task.jsonl");
const OPENCODE_CHILD_SESSION: &str =
    include_str!("../../../tests/fixtures/harness_subagents/opencode_child_session.jsonl");
const AGY_SHELL: &str = include_str!("../../../tests/fixtures/harness_subagents/agy_shell.jsonl");
const AGY_CANCEL: &str = include_str!("../../../tests/fixtures/harness_subagents/agy_cancel.jsonl");
const AMBIGUOUS_TOOLS: &str =
    include_str!("../../../tests/fixtures/harness_subagents/ambiguous_tools.jsonl");

fn fixture_events(fixture: &str) -> Vec<nori_protocol::SessionEvent> {
    fixture
        .lines()
        .filter(|line| {
            !line.trim().is_empty()
                && serde_json::from_str::<serde_json::Value>(line)
                    .ok()
                    .and_then(|value| value.get("mockDelayMs").cloned())
                    .is_none()
        })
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

/// A parent agent running a turn with an injected clock that replays `fixture`.
fn parent_running_with_clock(
    agent_slug: &str,
    fixture: &str,
) -> (
    ChatWidget,
    tokio::sync::mpsc::UnboundedReceiver<AppEvent>,
    ManualClock,
) {
    let clock = ManualClock::new();
    let (mut chat, rx, _) = make_chatwidget_for_agent_with_clock(agent_slug, clock.clock());
    start_prompt(&mut chat);
    send(&mut chat, fixture_events(fixture));
    (chat, rx, clock)
}

/// A parent agent running a turn that replays `fixture`.
fn parent_running(
    agent_slug: &str,
    fixture: &str,
) -> (ChatWidget, tokio::sync::mpsc::UnboundedReceiver<AppEvent>) {
    let (chat, rx, _clock) = parent_running_with_clock(agent_slug, fixture);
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

fn render_bottom_pane(chat: &ChatWidget) -> String {
    render_bottom_pane_at(chat, 100)
}

fn history_cells(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> Vec<String> {
    let mut cells = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let AppEvent::InsertHistoryCell(cell) = event {
            cells.push(lines_to_single_string(&cell.display_lines(100)));
        }
    }
    cells
}

fn history(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> String {
    history_cells(rx).join("\n")
}

fn update_event(update: serde_json::Value) -> nori_protocol::SessionEvent {
    let line = serde_json::json!({"sessionId": "root", "update": update});
    fixture_events(&line.to_string()).remove(0)
}

fn tagged_claude_child(id: &str, parent: &str, title: &str) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "status": "pending",
        "kind": "read",
        "title": title,
        "rawInput": {"file_path": title},
        "_meta": {"claudeCode": {"toolName": "Read", "parentToolUseId": parent}}
    }))
}

fn claude_child_message(parent: &str, text: &str) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": text},
        "_meta": {"claudeCode": {"parentToolUseId": parent}}
    }))
}

fn claude_child_thought(parent: &str, text: &str) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "agent_thought_chunk",
        "content": {"type": "text", "text": text},
        "_meta": {"claudeCode": {"parentToolUseId": parent}}
    }))
}

fn agent_tool_call(
    id: &str,
    subagent_type: &str,
    description: &str,
) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "status": "pending",
        "kind": "think",
        "title": description,
        "rawInput": {
            "description": description,
            "subagent_type": subagent_type,
            "prompt": description
        },
        "_meta": {"claudeCode": {"toolName": "Agent"}}
    }))
}

fn complete_agent_tool_call(id: &str, reply: &str) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": id,
        "status": "completed",
        "content": [{"type": "content", "content": {"type": "text", "text": reply}}],
        "_meta": {"claudeCode": {"toolName": "Agent"}}
    }))
}

#[test]
fn claude_two_parallel_children_show_live_rows_and_tickers() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);

    // Send all events from CLAUDE_PARALLEL except the final completion of parent_a,
    // advancing the clock between launches so elapsed times are deterministic.
    let mut events = fixture_events(CLAUDE_PARALLEL);
    let completion_a = events.pop().expect("completion event");
    let launch_a = events.drain(..2).collect();
    send(&mut chat, launch_a);
    clock.advance(Duration::from_secs(31));
    let rest: Vec<_> = std::mem::take(&mut events);
    send(&mut chat, rest);
    clock.advance(Duration::from_secs(41));

    // Feed a thought chunk to child B so one row has a tool ticker and one has "thinking…".
    send(
        &mut chat,
        vec![claude_child_thought(
            "toolu_parent_b",
            "Comparing test suites...",
        )],
    );

    let strip = render_strip(&chat, 100);
    assert!(
        strip.contains("Claude Code subagents · 2 working"),
        "{strip}"
    );
    assert!(strip.contains("Explore"), "{strip}");
    assert!(strip.contains("Find auth handlers"), "{strip}");
    assert!(strip.contains("1:12"), "{strip}");
    assert!(strip.contains("Read src/auth.rs"), "{strip}");
    assert!(strip.contains("general-purpose"), "{strip}");
    assert!(strip.contains("Summarize test layout"), "{strip}");
    assert!(strip.contains("0:41"), "{strip}");
    assert!(strip.contains("thinking…"), "{strip}");
    // Harness name belongs in the header only, never repeated in rows.
    assert_eq!(strip.matches("Claude Code").count(), 1, "{strip}");
    insta::assert_snapshot!("claude_two_parallel_rows", strip);

    // Child A completes: its row drops, header shows 1 working · 1 done,
    // and exactly one completion history cell prints with the final reply.
    send(&mut chat, vec![completion_a]);
    let after_a = render_strip(&chat, 100);
    assert!(
        after_a.contains("Claude Code subagents · 1 working · 1 done"),
        "{after_a}"
    );
    assert!(!after_a.contains("Find auth handlers"), "{after_a}");
    assert!(after_a.contains("Summarize test layout"), "{after_a}");
    insta::assert_snapshot!("claude_parallel_strip", after_a);

    let cells = history_cells(&mut rx);
    let completion_cells: Vec<_> = cells
        .iter()
        .filter(|cell| cell.contains("Find auth handlers"))
        .collect();
    assert_eq!(
        completion_cells.len(),
        1,
        "expected exactly one completion cell for parent_a, got: {cells:?}"
    );
    let cell = completion_cells[0];
    assert!(cell.contains('✓'), "{cell}");
    assert!(cell.contains("1:12"), "{cell}");
    assert!(cell.contains("Found 3 handlers."), "{cell}");
    insta::assert_snapshot!("claude_completion_cell", cell);
    // Child B is still running, so no premature launch cell for it in history.
    assert!(
        !cells.iter().any(|c| c.contains("Summarize test layout")),
        "running child should not emit a premature tool cell: {cells:?}"
    );
}

#[test]
fn claude_child_message_chunk_updates_live_ticker_without_polluting_parent_transcript() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![
            agent_tool_call("toolu_a", "Explore", "Inspect middleware"),
            claude_child_message("toolu_a", "Checking routes/auth.rs"),
        ],
    );

    let strip = render_strip(&chat, 100);
    assert!(strip.contains("Checking routes/auth.rs"), "{strip}");

    complete_prompt(&mut chat, acp::StopReason::EndTurn);
    let transcript = history(&mut rx);
    assert!(
        !transcript.contains("Checking routes/auth.rs"),
        "child chunk should stay in ticker, not parent answer: {transcript}"
    );
}

#[test]
fn claude_failed_and_cancelled_children_drop_rows_and_print_completion_cells() {
    let (chat, mut rx, clock) = parent_running_with_clock("claude-code", CLAUDE_OUTCOMES);
    let _ = clock;

    // Both children reached terminal states, so no rows and no header remain.
    assert_eq!(render_strip(&chat, 100), "");
    assert!(!render_bottom_pane(&chat).contains("subagents"));

    let cells = history_cells(&mut rx);
    let failed_cells: Vec<_> = cells
        .iter()
        .filter(|cell| cell.contains("Run the migration check"))
        .collect();
    assert_eq!(failed_cells.len(), 1, "{cells:?}");
    assert!(failed_cells[0].contains('✕'), "{}", failed_cells[0]);
    assert!(
        failed_cells[0].contains("Agent failed."),
        "{}",
        failed_cells[0]
    );

    let cancelled_cells: Vec<_> = cells
        .iter()
        .filter(|cell| cell.contains("Draft release notes"))
        .collect();
    assert_eq!(cancelled_cells.len(), 1, "{cells:?}");
    assert!(cancelled_cells[0].contains('✕'), "{}", cancelled_cells[0]);
    assert!(
        cancelled_cells[0].contains("cancelled"),
        "{}",
        cancelled_cells[0]
    );
    assert!(!cancelled_cells[0].contains('✓'), "{}", cancelled_cells[0]);
    insta::assert_snapshot!(
        "claude_failed_and_cancelled_cells",
        format!("{}\n{}", failed_cells[0], cancelled_cells[0])
    );
}

#[test]
fn claude_background_child_survives_turn_boundary_until_final_update() {
    let (mut chat, mut rx, clock) = parent_running_with_clock("claude-code", CLAUDE_BACKGROUND);
    clock.advance(Duration::from_secs(15));

    let strip = render_strip(&chat, 100);
    assert!(
        strip.contains("Claude Code subagents · 1 working"),
        "{strip}"
    );
    assert!(strip.contains("Watch the build"), "{strip}");
    assert!(strip.contains("cargo build"), "{strip}");

    // Launch completion ("Launched.") must not print a completion cell for a background child.
    let before_end = history(&mut rx);
    assert!(!before_end.contains("Launched."), "{before_end}");

    // A cancelled parent turn does not end the child, so it stays alive into the next turn.
    complete_prompt(&mut chat, acp::StopReason::Cancelled);
    assert!(
        render_strip(&chat, 100).contains("Watch the build"),
        "{}",
        render_strip(&chat, 100)
    );
    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![tagged_claude_child(
            "toolu_child_bg2",
            "toolu_parent_bg",
            "cargo test --workspace",
        )],
    );
    let next_turn = render_strip(&chat, 100);
    assert!(next_turn.contains("Watch the build"), "{next_turn}");
    assert!(next_turn.contains("cargo test --workspace"), "{next_turn}");

    // Final failure/completion update settles the background child.
    send(
        &mut chat,
        vec![update_event(serde_json::json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "toolu_parent_bg",
            "status": "failed",
            "content": [{"type": "content", "content": {"type": "text", "text": "Build broke in crate foo"}}],
            "_meta": {"claudeCode": {"toolName": "Agent"}}
        }))],
    );
    assert_eq!(render_strip(&chat, 100), "");
    let after_finish = history(&mut rx);
    assert!(after_finish.contains("Watch the build"), "{after_finish}");
    assert!(
        after_finish.contains("Build broke in crate foo"),
        "{after_finish}"
    );
}

#[test]
fn codex_activity_tracks_each_thread_from_start_to_completion() {
    let (chat, mut rx) = parent_running("codex", CODEX_V2_ACTIVITY);

    let strip = render_strip(&chat, 100);
    assert!(
        strip.contains("Codex subagents · 1 working · 1 done"),
        "{strip}"
    );
    assert!(strip.lines().count() == 2, "{strip}");
    assert!(strip.lines().nth(1).unwrap().contains("a"), "{strip}");
    assert!(
        !strip.lines().nth(1).unwrap().contains(" b "),
        "completed thread b should have dropped its row: {strip}"
    );
    insta::assert_snapshot!("codex_activity_strip", strip);

    let transcript = history(&mut rx);
    assert!(transcript.contains("echo hello"), "{transcript}");
    assert!(transcript.contains('✓'), "{transcript}");
    assert!(transcript.contains("b"), "{transcript}");
}

#[test]
fn codex_interrupted_thread_prints_cancelled_cell_and_clears_header() {
    let (chat, mut rx) = parent_running("codex", CODEX_V2_INTERRUPT);

    assert_eq!(render_strip(&chat, 100), "");
    let transcript = history(&mut rx);
    assert!(transcript.contains("reviewer"), "{transcript}");
    assert!(transcript.contains("cancelled"), "{transcript}");
    assert!(!transcript.contains('✓'), "{transcript}");
}

#[test]
fn codex_collab_running_shows_rows_without_ticker_and_wait_prints_completion_cells() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("codex", clock.clock());
    start_prompt(&mut chat);

    let mut events = fixture_events(CODEX_V1_COLLAB);
    let wait_done = events.pop().expect("wait completion");
    send(&mut chat, events);
    clock.advance(Duration::from_secs(24));

    let running = render_strip(&chat, 100);
    assert!(running.contains("Codex subagents · 2 working"), "{running}");
    assert!(
        running.contains("Check the schema migrations for drift."),
        "{running}"
    );
    assert!(running.contains("Benchmark the parser."), "{running}");
    assert!(running.contains("0:24"), "{running}");
    insta::assert_snapshot!("codex_collab_running_rows", running);

    // Wait finishes: both rows drop, header disappears, and one completion cell per child prints.
    send(&mut chat, vec![wait_done]);
    assert_eq!(render_strip(&chat, 100), "");

    let cells = history_cells(&mut rx);
    let drift: Vec<_> = cells
        .iter()
        .filter(|c| c.contains("Check the schema migrations for drift."))
        .collect();
    assert_eq!(drift.len(), 1, "{cells:?}");
    assert!(drift[0].contains('✓'), "{}", drift[0]);
    assert!(drift[0].contains("No drift."), "{}", drift[0]);
    assert!(drift[0].contains("0:24"), "{}", drift[0]);

    let bench: Vec<_> = cells
        .iter()
        .filter(|c| c.contains("Benchmark the parser."))
        .collect();
    assert_eq!(bench.len(), 1, "{cells:?}");
    assert!(bench[0].contains('✕'), "{}", bench[0]);
    assert!(bench[0].contains("bench crashed"), "{}", bench[0]);
}

#[test]
fn codex_wait_with_timeout_keeps_running_rows_and_prints_no_completion_cell() {
    let (chat, mut rx) = parent_running("codex", CODEX_V1_WAIT_TIMEOUT);

    let strip = render_strip(&chat, 100);
    assert!(strip.contains("Codex subagents · 2 working"), "{strip}");
    assert!(
        strip.contains("Check the schema migrations for drift."),
        "{strip}"
    );
    assert!(strip.contains("Benchmark the parser."), "{strip}");

    let transcript = history(&mut rx);
    assert!(
        !transcript.contains("Check the schema migrations for drift."),
        "timed-out wait must not print completion cell: {transcript}"
    );
    assert!(
        !transcript.contains("Benchmark the parser."),
        "timed-out wait must not print completion cell: {transcript}"
    );
}

#[test]
fn opencode_1x_task_shows_live_row_failure_cell_and_extracts_task_result() {
    let (mut chat, mut rx, clock) = parent_running_with_clock("opencode", OPENCODE_TASK);
    clock.advance(Duration::from_secs(18));

    let strip = render_strip(&chat, 100);
    assert!(
        strip.contains("OpenCode subagents · 1 working · 1 failed"),
        "{strip}"
    );
    assert!(strip.contains("explore"), "{strip}");
    assert!(strip.contains("Read the config loader"), "{strip}");
    assert!(!strip.contains("Audit the lockfile"), "{strip}");
    insta::assert_snapshot!("opencode_task_strip", strip);

    let initial_cells = history_cells(&mut rx);
    let audit_cells: Vec<_> = initial_cells
        .iter()
        .filter(|c| c.contains("Audit the lockfile"))
        .collect();
    assert_eq!(audit_cells.len(), 1, "{initial_cells:?}");
    assert!(audit_cells[0].contains('✕'), "{}", audit_cells[0]);
    assert!(
        audit_cells[0].contains("Error: subagent failed"),
        "{}",
        audit_cells[0]
    );
    // Ordinary tool call still rendered in history.
    assert!(
        initial_cells.iter().any(|c| c.contains("a.txt")),
        "{initial_cells:?}"
    );
    // No premature placeholder cell for the still-running task.
    assert!(
        !initial_cells
            .iter()
            .any(|c| c.contains("Read the config loader")),
        "{initial_cells:?}"
    );

    // Complete the remaining task with OpenCode's <task_result> wrapper.
    send(
        &mut chat,
        vec![update_event(serde_json::json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "toolu_t1",
            "status": "completed",
            "kind": "think",
            "title": "Read the config loader",
            "content": [{"type": "content", "content": {"type": "text", "text": "<task id=\"ses_1\" state=\"completed\">\n<task_result>\nLoaded config from nori.toml.\n</task_result>\n</task>"}}]
        }))],
    );
    assert_eq!(render_strip(&chat, 100), "");
    let done_cells = history_cells(&mut rx);
    let loader_cells: Vec<_> = done_cells
        .iter()
        .filter(|c| c.contains("Read the config loader"))
        .collect();
    assert_eq!(loader_cells.len(), 1, "{done_cells:?}");
    assert!(loader_cells[0].contains('✓'), "{}", loader_cells[0]);
    assert!(
        loader_cells[0].contains("Loaded config from nori.toml."),
        "{}",
        loader_cells[0]
    );
    assert!(
        !loader_cells[0].contains("<task_result>"),
        "{}",
        loader_cells[0]
    );
}

#[test]
fn opencode_2x_child_session_shows_live_ticker_and_survives_turn_end() {
    let (mut chat, _rx, clock) = parent_running_with_clock("opencode", OPENCODE_CHILD_SESSION);
    clock.advance(Duration::from_secs(9));

    let strip = render_strip(&chat, 100);
    assert!(strip.contains("OpenCode subagents · 1 working"), "{strip}");
    assert!(strip.contains("explore"), "{strip}");
    assert!(strip.contains("Map the router"), "{strip}");
    assert!(strip.contains("Read src/router.ts"), "{strip}");
    assert!(!strip.contains("Map the router: Read"), "{strip}");
    insta::assert_snapshot!("opencode_child_session_strip", strip);

    // Child thought chunk updates ticker to "thinking…".
    send(
        &mut chat,
        vec![update_event(serde_json::json!({
            "sessionUpdate": "agent_thought_chunk",
            "content": {"type": "text", "text": "Tracing handlers"},
            "_meta": {"opencode/child-session": {"id": "ses_child", "parentID": "ses_root", "depth": 1, "title": "Map the router"}}
        }))],
    );
    assert!(render_strip(&chat, 100).contains("thinking…"));

    // OpenCode 2.x subagents are background and stay alive when the parent turn ends.
    complete_prompt(&mut chat, acp::StopReason::EndTurn);
    assert!(render_strip(&chat, 100).contains("Map the router"));
}

#[test]
fn agy_rows_say_launched_without_a_timer_and_keep_gated_child_calls_in_transcript() {
    let (mut chat, mut rx, clock) = parent_running_with_clock("gemini", AGY_SHELL);
    let at_launch = render_strip(&chat, 100);
    clock.advance(Duration::from_secs(12));

    // Both children have finished by now, but agy never says so: the rows may
    // only claim what agy reported, so they show no passing time.
    let strip = render_strip(&chat, 100);
    assert_eq!(strip, at_launch);
    assert!(strip.contains("subagents · 2 launched"), "{strip}");
    assert!(!strip.contains("working"), "{strip}");
    assert!(strip.contains("self"), "{strip}");
    assert!(strip.contains("Sleeper A"), "{strip}");
    assert!(strip.contains("research"), "{strip}");
    assert!(strip.contains("Sleeper B"), "{strip}");
    assert!(!strip.contains('✓'), "agy must never report done: {strip}");
    insta::assert_snapshot!("agy_shell_rows", strip);

    // Permission-gated child calls remain plain transcript cells; no fake completion cells.
    let transcript = history(&mut rx);
    assert!(transcript.contains("sleep 35 && cat b.txt"), "{transcript}");
    assert!(transcript.contains("sleep 20 && cat a.txt"), "{transcript}");
    assert!(
        !transcript.contains("Sleeper A"),
        "agy launch must not emit a completion cell: {transcript}"
    );
    assert!(
        !transcript.contains("Run invoke_subagent"),
        "agy launch should not duplicate as raw tool cell: {transcript}"
    );

    // When the turn ends with unknown outcome, agy rows are removed silently and never shown as ✓.
    complete_prompt(&mut chat, acp::StopReason::EndTurn);
    assert_eq!(render_strip(&chat, 100), "");
    let after_end = history(&mut rx);
    assert!(!after_end.contains('✓'), "{after_end}");
    assert!(!after_end.contains("Sleeper A"), "{after_end}");
}

#[test]
fn agy_cancel_removes_row_silently_at_turn_cancel() {
    let (mut chat, mut rx, clock) = parent_running_with_clock("gemini", AGY_CANCEL);
    clock.advance(Duration::from_secs(45));

    let strip = render_strip(&chat, 100);
    assert!(strip.contains("subagents · 1 launched"), "{strip}");
    assert!(strip.contains("self"), "{strip}");
    assert!(strip.contains("Long Sleeper"), "{strip}");
    insta::assert_snapshot!("agy_cancel_row", strip);

    complete_prompt(&mut chat, acp::StopReason::Cancelled);
    assert_eq!(render_strip(&chat, 100), "");
    let transcript = history(&mut rx);
    assert!(transcript.contains("sleep 90 && cat a.txt"), "{transcript}");
    assert!(!transcript.contains("Long Sleeper"), "{transcript}");
}

#[test]
fn agy_launch_that_fails_prints_a_failure_and_leaves_no_row() {
    let (mut chat, mut rx, _clock) = parent_running_with_clock("gemini", "");
    let launch = |kind: &str, status: &str| {
        serde_json::json!({"sessionId": "root", "update": {
            "sessionUpdate": kind, "toolCallId": "call_agy_bad", "kind": "other",
            "title": "Run invoke_subagent", "status": status,
            "rawInput": {"Prompt": "Count the files.", "Role": "Counter", "TypeName": "self"}
        }})
        .to_string()
    };
    send(
        &mut chat,
        fixture_events(&launch("tool_call", "in_progress")),
    );
    assert!(render_strip(&chat, 100).contains("1 launched"));

    send(
        &mut chat,
        fixture_events(&launch("tool_call_update", "failed")),
    );

    assert_eq!(render_strip(&chat, 100), "");
    let transcript = history(&mut rx);
    assert!(transcript.contains("Counter"), "{transcript}");
    assert!(transcript.contains('✕'), "{transcript}");
}

#[test]
fn row_cap_shows_five_rows_or_four_longest_running_plus_more_and_promotes_on_finish() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);

    for n in 1..=5 {
        send(
            &mut chat,
            vec![agent_tool_call(
                &format!("toolu_cap_{n}"),
                "Explore",
                &format!("Shard {n}"),
            )],
        );
        clock.advance(Duration::from_secs(5));
    }

    // Exactly 5 children: all 5 rows visible, no "+N more" line.
    let five = render_strip(&chat, 100);
    assert_eq!(five.lines().count(), 6, "header + 5 rows:\n{five}");
    assert!(!five.contains("more"), "{five}");
    for n in 1..=5 {
        assert!(five.contains(&format!("Shard {n}")), "{five}");
    }
    insta::assert_snapshot!("row_cap_five", five);

    // 6 children: 4 oldest (longest-running) rows + "+2 more".
    send(
        &mut chat,
        vec![agent_tool_call("toolu_cap_6", "Explore", "Shard 6")],
    );
    clock.advance(Duration::from_secs(5));
    let six = render_strip(&chat, 100);
    assert_eq!(six.lines().count(), 6, "header + 4 rows + more:\n{six}");
    for n in 1..=4 {
        assert!(six.contains(&format!("Shard {n}")), "{six}");
    }
    assert!(!six.contains("Shard 5"), "{six}");
    assert!(!six.contains("Shard 6"), "{six}");
    assert!(six.contains("+2 more"), "{six}");
    insta::assert_snapshot!("row_cap_six", six);

    // 7 children: 4 oldest rows + "+3 more".
    send(
        &mut chat,
        vec![agent_tool_call("toolu_cap_7", "Explore", "Shard 7")],
    );
    let seven = render_strip(&chat, 100);
    assert_eq!(seven.lines().count(), 6, "header + 4 rows + more:\n{seven}");
    assert!(seven.contains("+3 more"), "{seven}");

    // When the longest-running child (Shard 1) finishes, Shard 5 promotes into view
    // and "+3 more" becomes "+2 more".
    send(
        &mut chat,
        vec![complete_agent_tool_call("toolu_cap_1", "Shard 1 finished.")],
    );
    let after_one = render_strip(&chat, 100);
    assert_eq!(after_one.lines().count(), 6, "{after_one}");
    assert!(!after_one.contains("Shard 1"), "{after_one}");
    for n in 2..=5 {
        assert!(after_one.contains(&format!("Shard {n}")), "{after_one}");
    }
    assert!(after_one.contains("+2 more"), "{after_one}");
    assert!(
        after_one.contains("Claude Code subagents · 6 working · 1 done"),
        "{after_one}"
    );

    // When Shard 2 finishes, 5 children remain so all 5 show and "+N more" disappears.
    send(
        &mut chat,
        vec![complete_agent_tool_call("toolu_cap_2", "Shard 2 finished.")],
    );
    let back_to_five = render_strip(&chat, 100);
    assert_eq!(back_to_five.lines().count(), 6, "{back_to_five}");
    assert!(!back_to_five.contains("more"), "{back_to_five}");
    for n in 3..=7 {
        assert!(
            back_to_five.contains(&format!("Shard {n}")),
            "{back_to_five}"
        );
    }

    let cells = history_cells(&mut rx);
    assert!(cells.iter().any(|c| c.contains("Shard 1 finished.")));
    assert!(cells.iter().any(|c| c.contains("Shard 2 finished.")));
}

#[test]
fn elapsed_time_ticks_from_0_59_to_1_00_without_moving_the_header() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![agent_tool_call("toolu_clock", "Explore", "Audit routes")],
    );

    clock.advance(Duration::from_secs(59));
    let at_59 = render_strip(&chat, 100);
    let header_59 = at_59.lines().next().expect("header at 0:59").to_owned();
    assert!(at_59.contains("0:59"), "{at_59}");

    clock.advance(Duration::from_secs(1));
    let at_60 = render_strip(&chat, 100);
    let header_60 = at_60.lines().next().expect("header at 1:00").to_owned();
    assert!(at_60.contains("1:00"), "{at_60}");
    assert_eq!(
        header_59, header_60,
        "header must not move while time ticks"
    );

    // Completion cell records the 1:00 elapsed duration.
    send(
        &mut chat,
        vec![complete_agent_tool_call("toolu_clock", "All routes ok.")],
    );
    let transcript = history(&mut rx);
    assert!(transcript.contains("1:00"), "{transcript}");
    assert!(transcript.contains("All routes ok."), "{transcript}");
}

#[test]
fn responsive_widths_drop_ticker_first_then_shorten_task_then_type() {
    let clock = ManualClock::new();
    let (mut chat, _rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![
            agent_tool_call("toolu_w1", "Explore", "Find ACP subagent wiring"),
            tagged_claude_child("toolu_w1_c1", "toolu_w1", "Read harness/src/runtime.rs"),
        ],
    );
    clock.advance(Duration::from_secs(72));

    let w120 = render_strip(&chat, 120);
    assert_eq!(w120.lines().count(), 2, "{w120}");
    assert!(w120.contains("Explore"), "{w120}");
    assert!(w120.contains("Find ACP subagent wiring"), "{w120}");
    assert!(w120.contains("1:12"), "{w120}");
    assert!(w120.contains("Read harness/src/runtime.rs"), "{w120}");
    insta::assert_snapshot!("claude_row_width_120", w120);

    let w80 = render_strip(&chat, 80);
    assert_eq!(w80.lines().count(), 2, "{w80}");
    assert!(w80.contains("Explore"), "{w80}");
    assert!(w80.contains("Find ACP subagent wiring"), "{w80}");
    assert!(w80.contains("1:12"), "{w80}");
    assert!(w80.contains("Read harness"), "{w80}");
    insta::assert_snapshot!("claude_row_width_80", w80);

    // Width 40: ticker drops first, type + task (shortened if needed) + elapsed remain.
    let w40 = render_strip(&chat, 40);
    assert_eq!(w40.lines().count(), 2, "{w40}");
    assert!(
        !w40.contains("Read harness"),
        "ticker must drop at 40:\n{w40}"
    );
    assert!(w40.contains("Explore"), "{w40}");
    assert!(w40.contains("1:12"), "{w40}");
    insta::assert_snapshot!("claude_parallel_strip_width_40", w40);

    // Width 24: ticker dropped, task shortened, type shortened if needed, never wraps.
    let w24 = render_strip(&chat, 24);
    assert_eq!(w24.lines().count(), 2, "{w24}");
    assert!(!w24.contains("Read harness"), "{w24}");
    for line in w24.lines() {
        assert!(
            unicode_width::UnicodeWidthStr::width(line) <= 24,
            "line exceeded 24 cells: {line:?}"
        );
    }
    insta::assert_snapshot!("claude_parallel_strip_width_24", w24);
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
fn foreground_rows_clear_silently_when_the_parent_turn_ends_without_outcome() {
    for stop_reason in [acp::StopReason::EndTurn, acp::StopReason::Cancelled] {
        let (mut chat, mut rx) = parent_running("claude-code", CLAUDE_PARALLEL);
        let _ = history(&mut rx); // drain parent_a completion

        complete_prompt(&mut chat, stop_reason);

        let pane = render_bottom_pane(&chat);
        assert!(!pane.contains("subagents"), "{stop_reason:?}: {pane}");
        let after = history(&mut rx);
        assert!(
            !after.contains("Summarize test layout"),
            "unsettled child must drop silently, never print ✓: {after}"
        );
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
                error: None,
            }),
        )],
    );

    let pane = render_bottom_pane(&chat);
    assert!(!pane.contains("subagents"), "{pane}");
}

#[test]
fn late_child_activity_for_cleared_foreground_child_does_not_restore_the_strip() {
    let (mut chat, _rx) = parent_running("claude-code", CLAUDE_PARALLEL);
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    send(
        &mut chat,
        vec![tagged_claude_child(
            "toolu_child_b2",
            "toolu_parent_b",
            "target/build.log",
        )],
    );
    let after_end = render_bottom_pane(&chat);
    assert!(!after_end.contains("subagents"), "{after_end}");

    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![tagged_claude_child(
            "toolu_child_b3",
            "toolu_parent_b",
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

/// Children with their own harness session IDs never become sessions the
/// CLI lists, adopts as switchable, or steers.
#[test]
fn harness_children_are_not_registered_as_cli_sessions() {
    for (agent, fixture) in [
        ("claude-code", CLAUDE_PARALLEL),
        ("codex", CODEX_V2_ACTIVITY),
        ("opencode", OPENCODE_CHILD_SESSION),
        ("gemini", AGY_SHELL),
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

#[test]
fn unlaunched_background_activity_does_not_carry_into_a_foreground_prompt() {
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
        let (mut chat, mut rx) = parent_running(agent, fixture);
        let _ = history(&mut rx);
        complete_prompt(&mut chat, acp::StopReason::EndTurn);

        send(&mut chat, vec![update_event(late)]);

        let pane = render_bottom_pane(&chat);
        assert!(!pane.contains("subagents"), "{agent}: {pane}");
        assert!(
            !history(&mut rx).contains('✓'),
            "late update must not emit a completion cell for {agent}"
        );
    }
}

#[test]
fn status_only_updates_do_not_reapply_stale_collab_states() {
    let (mut chat, mut rx) = parent_running("codex", CODEX_V1_COLLAB);
    let _ = history(&mut rx);

    send(
        &mut chat,
        vec![update_event(serde_json::json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_spawn_1",
            "status": "completed"
        }))],
    );

    assert_eq!(render_strip(&chat, 100), "");
    assert_eq!(history(&mut rx), "");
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
