//! Claude Code background subagents over `claude-agent-acp` without the
//! `subagents` client capability: the Agent call completes at once with an
//! async-launch acknowledgement, the child keeps working under its launch id,
//! and it ends with a `SubagentHandback` call (hand-back mode) or, without
//! one, when the held parent turn ends.

use std::time::Duration;

use super::*;
use pretty_assertions::assert_eq;

const CLAUDE_BACKGROUND_HANDBACK: &str =
    include_str!("../../../../tests/fixtures/harness_subagents/claude_background_handback.jsonl");

const ASYNC_ACK: &str = "Async agent launched successfully. (This tool result is internal metadata \u{2014} never quote or paste any part of it, including the agentId below, into a user-facing reply.)\nagentId: a0f0f0 (internal ID, not shown to the user)\noutput_file: /tmp/claude-0/tasks/a0f0f0.output";

fn launch(id: &str, description: &str, run_in_background: bool) -> nori_protocol::SessionEvent {
    let mut raw_input = serde_json::json!({
        "description": description,
        "subagent_type": "general-purpose",
        "prompt": description
    });
    if run_in_background {
        raw_input["run_in_background"] = serde_json::Value::Bool(true);
    }
    update_event(serde_json::json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "status": "pending",
        "kind": "think",
        "title": description,
        "rawInput": raw_input,
        "_meta": {"claudeCode": {"toolName": "Agent"}}
    }))
}

fn async_ack(id: &str) -> nori_protocol::SessionEvent {
    complete_agent_tool_call(id, ASYNC_ACK)
}

/// The PostToolUse hook update that follows a launch result.
fn async_launch_hook(id: &str) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": id,
        "_meta": {"claudeCode": {"toolName": "Agent", "toolResponse": {
            "status": "async_launched", "isAsync": true, "agentId": "a0f0f0",
            "outputFile": "/tmp/claude-0/tasks/a0f0f0.output"
        }}}
    }))
}

fn parent_text(text: &str) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": text}
    }))
}

fn child_command(id: &str, parent: &str, command: &str) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "status": "pending",
        "kind": "execute",
        "title": command,
        "rawInput": {"command": command},
        "_meta": {"claudeCode": {"toolName": "Bash", "parentToolUseId": parent}}
    }))
}

fn child_command_done(id: &str, parent: &str) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": id,
        "status": "completed",
        "content": [{"type": "content", "content": {"type": "text", "text": "(no output)"}}],
        "_meta": {"claudeCode": {"toolName": "Bash", "parentToolUseId": parent}}
    }))
}

/// The update after a tool result, from the PostToolUse hook: it names the
/// tool but not the subagent.
fn untagged_hook(id: &str, tool: &str) -> nori_protocol::SessionEvent {
    update_event(serde_json::json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": id,
        "_meta": {"claudeCode": {"toolName": tool, "toolResponse": {}}}
    }))
}

fn handback_start(id: &str, parent: &str) -> Vec<nori_protocol::SessionEvent> {
    vec![update_event(serde_json::json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "status": "pending",
        "kind": "other",
        "title": "SubagentHandback",
        "rawInput": {},
        "_meta": {"claudeCode": {"toolName": "SubagentHandback", "parentToolUseId": parent}}
    }))]
}

fn handback_finish(id: &str, parent: &str, report: &str) -> Vec<nori_protocol::SessionEvent> {
    vec![
        update_event(serde_json::json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": id,
            "rawInput": {"message": report},
            "_meta": {"claudeCode": {"toolName": "SubagentHandback", "parentToolUseId": parent}}
        })),
        update_event(serde_json::json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": id,
            "status": "completed",
            "content": [{"type": "content", "content": {"type": "text", "text": "Report delivered."}}],
            "_meta": {"claudeCode": {"toolName": "SubagentHandback", "parentToolUseId": parent}}
        })),
        untagged_hook(id, "SubagentHandback"),
    ]
}

fn handback(id: &str, parent: &str, report: &str) -> Vec<nori_protocol::SessionEvent> {
    let mut events = handback_start(id, parent);
    events.extend(handback_finish(id, parent, report));
    events
}

fn cells_containing<'a>(cells: &'a [String], needle: &str) -> Vec<&'a String> {
    cells.iter().filter(|cell| cell.contains(needle)).collect()
}

fn assert_no_launch_metadata(cells: &[String]) {
    for needle in [
        "Async agent launched",
        "agentId",
        "output_file",
        "internal metadata",
    ] {
        assert!(
            cells_containing(cells, needle).is_empty(),
            "launch metadata {needle:?} leaked into the transcript: {cells:?}"
        );
    }
}

#[test]
fn claude_async_launch_acknowledgement_keeps_child_working_without_printing_it() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);

    // No `run_in_background` in the input: Claude Code still ran it in the background.
    send(&mut chat, vec![launch("toolu_slow", "Sleep 110s", false)]);
    clock.advance(Duration::from_secs(1));
    send(&mut chat, vec![async_ack("toolu_slow")]);

    let strip = render_strip(&chat, 100);
    assert!(
        strip.contains("Claude Code subagents · 1 working"),
        "{strip}"
    );
    assert!(strip.contains("Sleep 110s"), "{strip}");
    let cells = history_cells(&mut rx);
    assert_no_launch_metadata(&cells);
    assert!(
        cells_containing(&cells, "Sleep 110s").is_empty(),
        "{cells:?}"
    );

    // The hook update that follows the result changes nothing.
    send(&mut chat, vec![async_launch_hook("toolu_slow")]);
    assert!(
        render_strip(&chat, 100).contains("Claude Code subagents · 1 working"),
        "{}",
        render_strip(&chat, 100)
    );
    assert_eq!(history_cells(&mut rx), Vec::<String>::new());
}

#[test]
fn claude_async_launch_hook_before_result_keeps_child_working() {
    let (mut chat, mut rx) = parent_running("claude-code", "");
    send(
        &mut chat,
        vec![
            launch("toolu_slow", "Index the docs", false),
            async_launch_hook("toolu_slow"),
            complete_agent_tool_call("toolu_slow", "Started in the background."),
        ],
    );

    assert!(
        render_strip(&chat, 100).contains("Index the docs"),
        "{}",
        render_strip(&chat, 100)
    );
    let cells = history_cells(&mut rx);
    assert!(
        cells_containing(&cells, "Index the docs").is_empty(),
        "{cells:?}"
    );
    assert!(
        cells_containing(&cells, "Started in the background").is_empty(),
        "{cells:?}"
    );
}

/// Four parallel sleeps (10, 30, 60 and 110 seconds), the slowest without
/// `run_in_background`. Their events interleave with each other and with the
/// parent's streamed answer; each ends with its own hand-back.
#[test]
fn claude_parallel_background_children_each_finish_once_from_their_own_handback() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);

    send(
        &mut chat,
        vec![
            launch("toolu_s10", "Sleep 10s", true),
            launch("toolu_s30", "Sleep 30s", true),
            launch("toolu_s60", "Sleep 60s", true),
            launch("toolu_s110", "Sleep 110s", false),
            async_ack("toolu_s10"),
            async_ack("toolu_s30"),
            async_ack("toolu_s110"),
            async_ack("toolu_s60"),
            async_launch_hook("toolu_s110"),
            parent_text("Launched four sleepers; "),
            child_command("toolu_c110", "toolu_s110", "sleep 110"),
            child_command("toolu_c10", "toolu_s10", "sleep 10"),
            child_command("toolu_c60", "toolu_s60", "sleep 60"),
            child_command("toolu_c30", "toolu_s30", "sleep 30"),
            parent_text("waiting on their reports.\n"),
        ],
    );
    let strip = render_strip(&chat, 100);
    assert!(
        strip.contains("Claude Code subagents · 4 working"),
        "{strip}"
    );
    for command in ["sleep 10", "sleep 30", "sleep 60", "sleep 110"] {
        assert!(strip.contains(command), "{command}: {strip}");
    }

    clock.advance(Duration::from_secs(10));
    let mut events = vec![child_command_done("toolu_c10", "toolu_s10")];
    events.extend(handback_start("toolu_h10", "toolu_s10"));
    // The 60s child's late hook arrives between the 10s child's hand-back events.
    events.push(untagged_hook("toolu_c60", "Bash"));
    events.extend(handback_finish(
        "toolu_h10",
        "toolu_s10",
        "Slept 10 seconds.",
    ));
    events.push(untagged_hook("toolu_c10", "Bash"));
    events.push(parent_text("The 10s sleeper reported back.\n"));
    send(&mut chat, events);

    clock.advance(Duration::from_secs(20));
    let mut events = handback_start("toolu_h30", "toolu_s30");
    events.push(claude_child_message("toolu_s110", "Still sleeping."));
    events.extend(handback_finish(
        "toolu_h30",
        "toolu_s30",
        "Slept 30 seconds.",
    ));
    send(&mut chat, events);

    clock.advance(Duration::from_secs(30));
    send(
        &mut chat,
        handback("toolu_h60", "toolu_s60", "Slept 60 seconds."),
    );
    let strip = render_strip(&chat, 100);
    assert!(
        strip.contains("Claude Code subagents · 1 working · 3 done"),
        "{strip}"
    );
    assert!(strip.contains("Sleep 110s"), "{strip}");
    insta::assert_snapshot!("claude_background_one_left", strip);

    clock.advance(Duration::from_secs(50));
    send(
        &mut chat,
        handback("toolu_h110", "toolu_s110", "Slept 110 seconds."),
    );
    assert_eq!(render_strip(&chat, 100), "");
    send(
        &mut chat,
        vec![parent_text("All four sleepers finished.\n")],
    );
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    let cells = history_cells(&mut rx);
    assert_no_launch_metadata(&cells);
    for leaked in ["SubagentHandback", "Report delivered.", "Still sleeping."] {
        assert!(
            cells_containing(&cells, leaked).is_empty(),
            "{leaked}: {cells:?}"
        );
    }
    assert_eq!(
        cells_containing(&cells, "The 10s sleeper reported back.").len(),
        1,
        "{cells:?}"
    );
    for (task, elapsed, report) in [
        ("Sleep 10s", "0:10", "Slept 10 seconds."),
        ("Sleep 30s", "0:30", "Slept 30 seconds."),
        ("Sleep 60s", "1:00", "Slept 60 seconds."),
        ("Sleep 110s", "1:50", "Slept 110 seconds."),
    ] {
        let matching = cells_containing(&cells, task);
        assert_eq!(matching.len(), 1, "{task}: {cells:?}");
        assert!(matching[0].contains('✓'), "{}", matching[0]);
        assert!(matching[0].contains(elapsed), "{}", matching[0]);
        assert!(matching[0].contains(report), "{}", matching[0]);
    }
    let order: Vec<usize> = [
        "Slept 10 seconds.",
        "Slept 30 seconds.",
        "Slept 60 seconds.",
        "Slept 110 seconds.",
    ]
    .iter()
    .map(|needle| {
        cells
            .iter()
            .position(|cell| cell.contains(needle))
            .expect("completion cell")
    })
    .collect();
    let mut sorted = order.clone();
    sorted.sort_unstable();
    assert_eq!(order, sorted, "{cells:?}");

    // The parent's first sentence streamed around four child commands and stays one line.
    assert_eq!(
        cells_containing(&cells, "Launched four sleepers; waiting on their reports.").len(),
        1,
        "{cells:?}"
    );
    for command in ["sleep 10", "sleep 30", "sleep 60", "sleep 110"] {
        assert!(
            cells_containing(&cells, command).is_empty(),
            "{command}: {cells:?}"
        );
    }
    assert_eq!(
        cells_containing(&cells, "All four sleepers finished.").len(),
        1,
        "{cells:?}"
    );
}

#[test]
fn claude_background_child_without_handback_ends_without_outcome_when_its_turn_ends() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![
            launch("toolu_bg", "Watch the logs", true),
            async_ack("toolu_bg"),
            child_command("toolu_tail", "toolu_bg", "tail -n 50 app.log"),
        ],
    );
    clock.advance(Duration::from_secs(45));

    // The adapter holds a turn open until the subagents it launched settle.
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    assert_eq!(render_strip(&chat, 100), "");
    let cells = history_cells(&mut rx);
    let matching = cells_containing(&cells, "Watch the logs");
    assert_eq!(matching.len(), 1, "{cells:?}");
    let cell = matching[0];
    assert!(!cell.contains('✓'), "{cell}");
    assert!(cell.contains("no report when the turn ended"), "{cell}");
    insta::assert_snapshot!("claude_background_unreported_cell", cell);
    assert_no_launch_metadata(&cells);
    assert!(
        cells_containing(&cells, "tail -n 50").is_empty(),
        "{cells:?}"
    );
}

#[test]
fn claude_background_child_outlives_cancelled_turn_and_the_next_turn_until_handback() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![
            launch("toolu_bg", "Crawl the site", true),
            async_ack("toolu_bg"),
        ],
    );

    complete_prompt(&mut chat, acp::StopReason::Cancelled);
    assert!(
        render_strip(&chat, 100).contains("Crawl the site"),
        "{}",
        render_strip(&chat, 100)
    );

    // A later turn ends normally; it did not launch this child, so it does not settle it.
    start_prompt(&mut chat);
    send(&mut chat, vec![parent_text("Still here.\n")]);
    complete_prompt(&mut chat, acp::StopReason::EndTurn);
    assert!(
        render_strip(&chat, 100).contains("Crawl the site"),
        "{}",
        render_strip(&chat, 100)
    );

    clock.advance(Duration::from_secs(90));
    send(
        &mut chat,
        handback("toolu_hb", "toolu_bg", "Crawled 12 pages."),
    );
    assert_eq!(render_strip(&chat, 100), "");
    let cells = history_cells(&mut rx);
    let matching = cells_containing(&cells, "Crawl the site");
    assert_eq!(matching.len(), 1, "{cells:?}");
    assert!(matching[0].contains('✓'), "{}", matching[0]);
    assert!(matching[0].contains("1:30"), "{}", matching[0]);
    assert!(matching[0].contains("Crawled 12 pages."), "{}", matching[0]);
    assert_no_launch_metadata(&cells);
}

/// A steered or queued prompt can end a held turn early while its background
/// child keeps running. The child ends without an outcome, but its later
/// calls stay out of the parent transcript and its hand-back still reports.
#[test]
fn claude_background_child_still_running_after_its_turn_ended_reports_late() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![
            launch("toolu_bg", "Audit dependencies", true),
            async_ack("toolu_bg"),
        ],
    );
    complete_prompt(&mut chat, acp::StopReason::EndTurn);
    let ended = history_cells(&mut rx);
    assert_eq!(
        cells_containing(&ended, "Audit dependencies").len(),
        1,
        "{ended:?}"
    );

    start_prompt(&mut chat);
    clock.advance(Duration::from_secs(40));
    let mut events = vec![
        parent_text("Working on your next question; "),
        child_command("toolu_audit", "toolu_bg", "cargo audit"),
        child_command_done("toolu_audit", "toolu_bg"),
        untagged_hook("toolu_audit", "Bash"),
        parent_text("almost there.\n"),
    ];
    events.extend(handback("toolu_hb", "toolu_bg", "No vulnerable crates."));
    send(&mut chat, events);
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    assert_eq!(render_strip(&chat, 100), "");
    let cells = history_cells(&mut rx);
    let matching = cells_containing(&cells, "Audit dependencies");
    assert_eq!(matching.len(), 1, "{cells:?}");
    assert!(matching[0].contains('✓'), "{}", matching[0]);
    assert!(matching[0].contains("0:40"), "{}", matching[0]);
    assert!(
        matching[0].contains("No vulnerable crates."),
        "{}",
        matching[0]
    );
    for leaked in ["cargo audit", "SubagentHandback", "Report delivered."] {
        assert!(
            cells_containing(&cells, leaked).is_empty(),
            "{leaked}: {cells:?}"
        );
    }
    assert_eq!(
        cells_containing(&cells, "Working on your next question; almost there.").len(),
        1,
        "{cells:?}"
    );
}

/// Hand-back mode for a foreground child: the report arrives in the
/// hand-back, and the Agent result that follows only points to it.
#[test]
fn claude_foreground_handback_prints_one_cell_with_the_report() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![
            agent_tool_call("toolu_fg", "Explore", "Map the config loader"),
            tagged_claude_child("toolu_read", "toolu_fg", "src/config.rs"),
        ],
    );
    clock.advance(Duration::from_secs(12));
    let mut events = handback("toolu_hb", "toolu_fg", "Config loads from three layers.");
    events.push(complete_agent_tool_call(
        "toolu_fg",
        "The subagent handed back its report as a message.",
    ));
    send(&mut chat, events);

    assert_eq!(render_strip(&chat, 100), "");
    complete_prompt(&mut chat, acp::StopReason::EndTurn);
    let cells = history_cells(&mut rx);
    let matching = cells_containing(&cells, "Map the config loader");
    assert_eq!(matching.len(), 1, "{cells:?}");
    assert!(matching[0].contains('✓'), "{}", matching[0]);
    assert!(matching[0].contains("0:12"), "{}", matching[0]);
    assert!(
        matching[0].contains("Config loads from three layers."),
        "{}",
        matching[0]
    );
    assert!(
        cells_containing(&cells, "handed back its report").is_empty(),
        "{cells:?}"
    );
    assert!(
        cells_containing(&cells, "SubagentHandback").is_empty(),
        "{cells:?}"
    );
}

/// Control: without hand-back mode, a foreground child's Agent result is
/// still its completion.
#[test]
fn claude_foreground_child_without_handback_keeps_its_result_as_completion() {
    let clock = ManualClock::new();
    let (mut chat, mut rx, _) = make_chatwidget_for_agent_with_clock("claude-code", clock.clock());
    start_prompt(&mut chat);
    send(
        &mut chat,
        vec![agent_tool_call("toolu_fg", "Explore", "Count the tests")],
    );
    clock.advance(Duration::from_secs(7));
    send(
        &mut chat,
        vec![complete_agent_tool_call("toolu_fg", "There are 42 tests.")],
    );
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    let cells = history_cells(&mut rx);
    let matching = cells_containing(&cells, "Count the tests");
    assert_eq!(matching.len(), 1, "{cells:?}");
    assert!(matching[0].contains('✓'), "{}", matching[0]);
    assert!(matching[0].contains("0:07"), "{}", matching[0]);
    assert!(
        matching[0].contains("There are 42 tests."),
        "{}",
        matching[0]
    );
}

/// The sanitized trace that the Linux-only PTY test replays, run here on
/// every platform.
#[test]
fn claude_background_handback_fixture_finishes_each_child_once() {
    let (mut chat, mut rx) = parent_running("claude-code", CLAUDE_BACKGROUND_HANDBACK);
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    assert_eq!(render_strip(&chat, 100), "");
    let cells = history_cells(&mut rx);
    assert_no_launch_metadata(&cells);
    assert!(
        cells_containing(&cells, "SubagentHandback").is_empty(),
        "{cells:?}"
    );
    assert_eq!(
        cells_containing(&cells, "Launched four sleepers; waiting on their reports.").len(),
        1,
        "{cells:?}"
    );
    for seconds in [10, 30, 60, 110] {
        assert!(
            cells_containing(&cells, &format!("sleep {seconds}")).is_empty(),
            "{cells:?}"
        );
        let matching = cells_containing(&cells, &format!("Slept {seconds} seconds."));
        assert_eq!(matching.len(), 1, "{seconds}: {cells:?}");
        assert!(
            matching[0].contains(&format!("Sleep {seconds}s")),
            "{}",
            matching[0]
        );
        assert!(matching[0].contains('✓'), "{}", matching[0]);
    }
}
