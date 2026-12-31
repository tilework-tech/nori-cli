//! Sanitized live traces of the staggered-subagents acceptance run: four
//! native subagents sleeping 110, 60, 30 and 10 seconds, launched longest
//! first, while the parent keeps writing. Tool-call updates keep their live
//! order and fields; parent messages stream at their live send times with
//! their own `messageId` and no trailing newline.

use super::*;
use pretty_assertions::assert_eq;

const CLAUDE_LIVE: &str =
    include_str!("../../../../tests/fixtures/harness_subagents/claude_live_staggered.jsonl");
const CODEX_LIVE: &str =
    include_str!("../../../../tests/fixtures/harness_subagents/codex_live_staggered.jsonl");

fn position(cells: &[String], needle: &str) -> usize {
    let found: Vec<usize> = cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.contains(needle))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        found.len(),
        1,
        "{needle:?} should be in one cell: {cells:?}"
    );
    found[0]
}

/// Replays `fixture` up to (not including) the first line containing `stop`.
fn events_before(fixture: &str, stop: &str) -> Vec<nori_protocol::SessionEvent> {
    let end = fixture.find(stop).expect("stop marker");
    let start_of_line = fixture[..end].rfind('\n').map_or(0, |index| index + 1);
    fixture_events(&fixture[..start_of_line])
}

#[test]
fn claude_live_parent_message_shows_before_the_next_completion() {
    let (mut chat, mut rx) = parent_running("claude-code", "");
    // Everything up to the moment BRAVO-60 hands back (CHARLIE-30 has already).
    send(
        &mut chat,
        events_before(CLAUDE_LIVE, "\"message\": \"BRAVO-60 start="),
    );

    let cells = history_cells(&mut rx);
    let delta_text = position(&cells, "DELTA-10 has finished");
    let charlie_done = position(&cells, "CHARLIE-30 start=");
    assert!(delta_text < charlie_done, "{cells:?}");
    assert!(
        !cells[delta_text].contains("as it finishes."),
        "a new messageId starts a new message: {cells:?}"
    );
}

#[test]
fn claude_live_parent_messages_keep_their_boundaries_around_completion_cells() {
    let (mut chat, mut rx) = parent_running("claude-code", CLAUDE_LIVE);
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    let cells = history_cells(&mut rx);
    let joined = cells.join("\n");
    for glued in [
        "finishes.DELTA",
        "finishes.CHARLIE",
        "running.CHARLIE",
        "running.BRAVO",
    ] {
        assert!(!joined.contains(glued), "{glued}: {cells:?}");
    }
    let order = [
        position(&cells, "I'll report each subagent as it finishes."),
        position(&cells, "DELTA-10 start="),
        position(&cells, "DELTA-10 has finished"),
        position(&cells, "CHARLIE-30 start="),
        position(&cells, "CHARLIE-30 has finished"),
        position(&cells, "BRAVO-60 start="),
        position(&cells, "BRAVO-60 has finished"),
        position(&cells, "ALPHA-110 start="),
        position(&cells, "ALPHA-110 has finished"),
    ];
    let mut sorted = order;
    sorted.sort_unstable();
    assert_eq!(order, sorted, "{cells:?}");
    for leaked in [
        "SubagentHandback",
        "Report delivered",
        "Async agent launched",
        "sleep 110",
    ] {
        assert!(!joined.contains(leaked), "{leaked}: {cells:?}");
    }
}

#[test]
fn codex_live_completions_print_once_each() {
    let (mut chat, mut rx) = parent_running("codex", CODEX_LIVE);
    complete_prompt(&mut chat, acp::StopReason::EndTurn);

    let cells = history_cells(&mut rx);
    for child in ["delta_10", "charlie_30", "bravo_60", "alpha_110"] {
        let matching: Vec<&String> = cells.iter().filter(|cell| cell.contains(child)).collect();
        assert_eq!(matching.len(), 1, "{child}: {cells:?}");
        assert!(matching[0].contains('✓'), "{}", matching[0]);
    }
    let joined = cells.join("\n");
    for leaked in ["Complete subagent", "Start subagent"] {
        assert!(!joined.contains(leaked), "{leaked}: {cells:?}");
    }
    assert!(!joined.contains("UTC.CHARLIE"), "{cells:?}");
    assert!(
        position(&cells, "DELTA-10 finished first")
            < position(&cells, "CHARLIE-30 finished second"),
        "{cells:?}"
    );
}
