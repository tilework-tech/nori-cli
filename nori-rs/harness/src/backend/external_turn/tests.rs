use super::*;
use pretty_assertions::assert_eq;
use serde_json::Value;
use serde_json::json;

fn update(value: Value) -> acp::SessionUpdate {
    serde_json::from_value(value).expect("valid synthetic update")
}

fn status(meta: Value) -> acp::SessionUpdate {
    update(json!({"sessionUpdate":"session_info_update","_meta":meta}))
}

#[test]
fn matched_terminal_marker_ends_only_its_external_turn() {
    let mut turns = ExternalActivity::default();
    let sid = acp::SessionId::new("synthetic-session");
    let start = |id| status(json!({"nori/turnState":"active","nori/turnId":id}));
    let end = |id| {
        status(json!({"nori/turnState":"idle","nori/turnId":id,"nori/stopReason":"cancelled"}))
    };
    let first = turns.observe(&sid, &start("first")).remove(0);
    let replacement = turns.observe(&sid, &start("second"));
    assert_eq!(replacement[0].id, first.id);
    assert_eq!(replacement[0].state, ExternalTurnState::Superseded);
    let second = &replacement[1];
    assert_ne!(first.id, second.id);
    assert!(turns.observe(&sid, &end("first")).is_empty());
    assert!(turns.observe(&sid, &start("second")).is_empty());
    assert_eq!(
        turns.observe(&sid, &end("second")),
        [ExternalTurn {
            id: second.id.clone(),
            state: ExternalTurnState::Cancelled
        }]
    );
    assert!(turns.observe(&sid, &end("second")).is_empty());
}

#[test]
fn content_starts_one_observation_and_plain_idle_has_no_stop_reason() {
    let mut turns = ExternalActivity::default();
    let sid = acp::SessionId::new("synthetic-session");
    let content = update(
        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Planning a trail."}}),
    );
    assert!(
        turns
            .observe(&sid, &status(json!({"unrelated":true})))
            .is_empty()
    );
    let start = turns.observe(&sid, &content).remove(0);
    assert!(turns.observe(&sid, &content).is_empty());
    let idle = status(json!({"nori":{"status":"idle"}}));
    assert_eq!(
        turns.observe(&sid, &idle),
        [ExternalTurn {
            id: start.id.clone(),
            state: ExternalTurnState::Idle
        }]
    );
    assert_ne!(turns.observe(&sid, &content)[0].id, start.id);
}

#[test]
fn a_tagged_echo_supplies_the_id_for_observer_completion() {
    let mut turns = ExternalActivity::default();
    let sid = acp::SessionId::new("synthetic-session");
    let echo = update(
        json!({"sessionUpdate":"user_message_chunk","_meta":{"nori/turnId":"trail"},"content":{"type":"text","text":"Map a trail."}}),
    );
    let first = turns.observe(&sid, &echo).remove(0);
    let idle =
        status(json!({"nori/turnState":"idle","nori/turnId":"trail","nori/stopReason":"end_turn"}));
    assert_eq!(
        turns.observe(&sid, &idle),
        [ExternalTurn {
            id: first.id,
            state: ExternalTurnState::Idle
        }]
    );
}

#[test]
fn a_turn_annotated_after_content_keeps_its_pending_cancellation() {
    let mut turns = ExternalActivity::default();
    let sid = acp::SessionId::new("synthetic-session");
    let content = update(
        json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Sorting a route."}}),
    );
    let start = turns.observe(&sid, &content).remove(0);
    turns.set_state(&start.id, ExternalTurnState::CancelRequested);
    assert!(
        turns
            .observe(
                &sid,
                &status(json!({"nori/turnState":"active","nori/turnId":"ridge"}))
            )
            .is_empty()
    );
    assert_eq!(
        turns.current(&sid).unwrap().state,
        ExternalTurnState::CancelRequested
    );
    assert_eq!(
        turns.observe(
            &sid,
            &status(
                json!({"nori/turnState":"idle","nori/turnId":"ridge","nori/stopReason":"cancelled"})
            )
        )[0]
        .id,
        start.id
    );
}

/// Live frames a Dev broker sent a client that ran `session/load` while
/// another client's turn was running a command, from the end of the load
/// onward. Account rate-limit fields are redacted. The replayed prompt carried
/// no turn ID, so the first ID the client sees is on the closing idle frame.
const REJOIN_MID_TURN: &str = include_str!("rejoin_mid_turn.jsonl");

#[test]
fn a_turn_joined_mid_flight_ends_on_its_identified_idle() {
    let mut turns = ExternalActivity::default();
    let mut changes = Vec::new();
    let mut session = None;
    for line in REJOIN_MID_TURN.lines() {
        let notification: acp::SessionNotification =
            serde_json::from_value(serde_json::from_str::<Value>(line).unwrap()["params"].clone())
                .expect("captured session/update");
        changes.extend(turns.observe(&notification.session_id, &notification.update));
        session = Some(notification.session_id);
    }

    let id = changes.first().expect("observed a turn start").id.clone();
    assert_eq!(
        changes,
        [
            ExternalTurn {
                id: id.clone(),
                state: ExternalTurnState::Working
            },
            ExternalTurn {
                id,
                state: ExternalTurnState::Idle
            }
        ]
    );
    assert_eq!(turns.current(&session.unwrap()), None);
}

/// Claude's adapter ends a turn that a background task woke with only the
/// turn's cost. Without this, the end of its reply waited for the next prompt.
#[test]
fn the_cost_of_a_claude_turn_ends_it() {
    let mut turns = ExternalActivity::default();
    let sid = acp::SessionId::new("synthetic-session");
    let content = update(
        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"1. Nori Sessions\n2. Something else"}}),
    );
    let usage = |extra: Value| {
        let mut usage = json!({"sessionUpdate":"usage_update","used":45257,"size":1000000});
        for (key, value) in extra.as_object().expect("object") {
            usage[key] = value.clone();
        }
        update(usage)
    };
    let cost = json!({"amount":0.43,"currency":"USD"});
    let origin = json!({"_claude/origin":{"kind":"task-notification"}});

    let start = turns.observe(&sid, &content).remove(0);
    for during in [
        json!({}),
        json!({"_meta":{"_claude/model":"claude-opus-5-6"}}),
        json!({"cost":cost}),
        json!({"_meta":origin}),
    ] {
        assert!(turns.observe(&sid, &usage(during)).is_empty());
    }
    let end = usage(json!({"cost":cost,"_meta":origin}));
    assert_eq!(
        turns.observe(&sid, &end),
        [ExternalTurn {
            id: start.id.clone(),
            state: ExternalTurnState::Idle
        }]
    );
    assert!(turns.observe(&sid, &end).is_empty());
}

/// After the cost, Claude's adapter closes tool calls the turn left open. That
/// is the end of old work, and nothing would end a turn it started.
#[test]
fn closing_a_tool_call_does_not_start_a_turn() {
    let mut turns = ExternalActivity::default();
    let sid = acp::SessionId::new("synthetic-session");
    let tool = |status: &str| {
        update(json!({"sessionUpdate":"tool_call_update","toolCallId":"t","status":status}))
    };

    for closed in ["completed", "failed"] {
        assert_eq!(turns.observe(&sid, &tool(closed)), []);
    }
    let started = turns.observe(&sid, &tool("in_progress"));
    assert_eq!(started.len(), 1);
    assert_eq!(turns.observe(&sid, &tool("completed")), []);
    assert_eq!(turns.current(&sid), started.first());
}
