use crate::normalized::ClientEvent;
use crate::normalized::ClientEventNormalizer;
use crate::normalized::session_runtime::QueuedPrompt;
use crate::normalized::session_runtime::QueuedPromptKind;
use crate::normalized::session_runtime::SessionPhase;
use crate::normalized::session_runtime::SessionPhaseView;
use crate::normalized::session_runtime::SessionRuntime;
use nori_protocol::acp::v1 as acp;
use pretty_assertions::assert_eq;

use super::InboundEvent;
use super::SideEffect;
use super::inbound_event_kind;
use super::reduce;
use super::session_phase_label;
use crate::backend::lifecycle_hooks::HookEvent;
use crate::backend::lifecycle_hooks::HookRun;

fn new_runtime() -> SessionRuntime {
    SessionRuntime::new()
}

fn new_normalizer() -> ClientEventNormalizer {
    ClientEventNormalizer::default()
}

fn text_content(text: &str) -> Vec<acp::ContentBlock> {
    vec![acp::ContentBlock::Text(acp::TextContent::new(text))]
}

fn simple_prompt() -> QueuedPrompt {
    QueuedPrompt {
        target_session: None,
        event_id: "evt-1".to_string(),
        kind: QueuedPromptKind::User,
        text: "hello".to_string(),
        prompt_meta: None,
        original_content: text_content("hello"),
        content: text_content("hello"),
        display_text: Some("hello".to_string()),
        shell_output: None,
        reclaim: None,
    }
}

fn sample_config_option() -> acp::SessionConfigOption {
    acp::SessionConfigOption::select(
        "verbosity",
        "Verbosity",
        "normal",
        vec![
            acp::SessionConfigSelectOption::new("normal", "Normal"),
            acp::SessionConfigSelectOption::new("verbose", "Verbose"),
        ],
    )
}

fn notification(update: acp::SessionUpdate) -> InboundEvent {
    InboundEvent::Notification(Box::new(update))
}

fn request_id(value: &str) -> acp::RequestId {
    acp::RequestId::Str(value.to_string())
}

fn has_event(events: &[ClientEvent], pred: impl Fn(&ClientEvent) -> bool) -> bool {
    events.iter().any(pred)
}

fn has_side_effect(effects: &[SideEffect], pred: impl Fn(&SideEffect) -> bool) -> bool {
    effects.iter().any(pred)
}

// =========================================================================
// 1. Phase transitions: Idle → Prompt → Idle
// =========================================================================

#[test]
fn prompt_submit_from_idle_transitions_to_prompt() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    let out = reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );

    // Phase should be Prompt
    assert_eq!(rt.phase_view(), SessionPhaseView::Prompt);
    assert!(matches!(
        rt.phase,
        SessionPhase::Prompt {
            cancelling: false,
            ..
        }
    ));

    assert!(!has_event(&out.events, |e| matches!(
        e,
        ClientEvent::SessionPhaseChanged(SessionPhaseView::Prompt)
    )));

    // Should produce a SendPrompt side effect
    assert!(has_side_effect(&out.side_effects, |e| matches!(
        e,
        SideEffect::SendPrompt { .. }
    )));

    let out = reduce(
        &mut rt,
        InboundEvent::PromptStarted {
            request_id: request_id("wire-1"),
        },
        &mut norm,
    );
    assert!(has_event(&out.events, |event| matches!(
        event,
        ClientEvent::SessionPhaseChanged(SessionPhaseView::Prompt)
    )));
    assert!(matches!(
        rt.phase,
        SessionPhase::Prompt { request_id: ref wire_id, .. } if wire_id == &request_id("wire-1")
    ));
}

#[test]
fn prompt_response_transitions_to_idle() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    // First, submit a prompt to get into Prompt phase
    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    assert_eq!(rt.phase_view(), SessionPhaseView::Prompt);

    // Now the response arrives
    let out = reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::EndTurn,
        },
        &mut norm,
    );

    // Phase should be Idle
    assert_eq!(rt.phase_view(), SessionPhaseView::Idle);
    assert_eq!(rt.phase, SessionPhase::Idle);
    assert!(rt.active.is_none());

    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::PromptCompleted(_)
    )));
}

#[test]
fn queued_goal_continuation_is_hidden_from_user_queue_and_transcript() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );

    let hidden_prompt = QueuedPrompt {
        target_session: None,
        event_id: "goal-continuation-1".to_string(),
        kind: QueuedPromptKind::GoalContinuation,
        text: "Continue working toward the active thread goal.".to_string(),
        prompt_meta: None,
        original_content: Vec::new(),
        content: text_content("Continue working toward the active thread goal."),
        display_text: None,
        shell_output: None,
        reclaim: None,
    };
    let out = reduce(
        &mut rt,
        InboundEvent::PromptSubmit(hidden_prompt),
        &mut norm,
    );

    let queue_texts = out.events.iter().find_map(|event| match event {
        ClientEvent::QueueChanged(update) => Some(update.prompts.clone()),
        _ => None,
    });
    assert_eq!(queue_texts, Some(Vec::new()));

    reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::EndTurn,
        },
        &mut norm,
    );

    assert_eq!(
        rt.persisted
            .transcript
            .iter()
            .map(|message| (message.role, message.content.as_str()))
            .collect::<Vec<_>>(),
        vec![(
            crate::normalized::session_runtime::TranscriptRole::User,
            "hello"
        )]
    );
    assert!(matches!(
        rt.active.as_ref().and_then(|active| active.prompt.as_ref()),
        Some(QueuedPrompt {
            kind: QueuedPromptKind::GoalContinuation,
            ..
        })
    ));
}

#[test]
fn inbound_event_kind_labels_prompt_response() {
    assert_eq!(
        inbound_event_kind(&InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::Cancelled,
        }),
        "prompt_response"
    );
}

#[test]
fn session_phase_label_labels_known_phases() {
    assert_eq!(session_phase_label(&SessionPhase::Idle), "idle");
    assert_eq!(
        session_phase_label(&SessionPhase::Prompt {
            request_id: request_id("req-1"),
            cancelling: false,
        }),
        "prompt"
    );
    assert_eq!(
        session_phase_label(&SessionPhase::Prompt {
            request_id: request_id("req-1"),
            cancelling: true,
        }),
        "cancelling"
    );
    assert_eq!(
        session_phase_label(&SessionPhase::Loading {
            request_id: request_id("req-2"),
        }),
        "loading"
    );
}

// =========================================================================
// 2. Cancel semantics
// =========================================================================

#[test]
fn cancel_sets_cancelling_but_does_not_end_turn() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    let out = reduce(&mut rt, InboundEvent::CancelSubmit, &mut norm);

    // Phase should be Prompt { cancelling: true }
    assert_eq!(rt.phase_view(), SessionPhaseView::Cancelling);
    assert!(matches!(
        rt.phase,
        SessionPhase::Prompt {
            cancelling: true,
            ..
        }
    ));

    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::SessionPhaseChanged(SessionPhaseView::Cancelling)
    )));

    // Should produce a SendCancel side effect
    assert!(has_side_effect(&out.side_effects, |e| matches!(
        e,
        SideEffect::SendCancel
    )));

    // Active request should still exist
    assert!(rt.active.is_some());
}

#[test]
fn double_cancel_is_noop() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    reduce(&mut rt, InboundEvent::CancelSubmit, &mut norm);
    let out = reduce(&mut rt, InboundEvent::CancelSubmit, &mut norm);

    // No additional events or side effects
    assert!(out.events.is_empty());
    assert!(out.side_effects.is_empty());
}

#[test]
fn cancelled_prompt_response_completes_turn() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    reduce(&mut rt, InboundEvent::CancelSubmit, &mut norm);
    let out = reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::Cancelled,
        },
        &mut norm,
    );

    assert_eq!(rt.phase_view(), SessionPhaseView::Idle);
    assert!(rt.active.is_none());
    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::PromptCompleted(_)
    )));
}

// =========================================================================
// 3. Serialized notification processing
// =========================================================================

#[test]
fn open_messages_finalized_into_transcript_on_completion() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );

    // Stream some agent text
    let chunk = acp::SessionUpdate::AgentMessageChunk(acp::ContentChunk::new(
        acp::ContentBlock::Text(acp::TextContent::new("response text")),
    ));
    reduce(&mut rt, notification(chunk), &mut norm);

    // Complete the turn
    reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::EndTurn,
        },
        &mut norm,
    );

    // Transcript should contain the finalized message
    assert!(!rt.persisted.transcript.is_empty());
    assert_eq!(
        rt.persisted.transcript.last().unwrap().content,
        "response text"
    );
}

// =========================================================================
// 4. Proactive content
// =========================================================================

#[test]
fn notification_while_idle_warns_and_remains_unowned() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    let chunk = acp::SessionUpdate::AgentMessageChunk(acp::ContentChunk::new(
        acp::ContentBlock::Text(acp::TextContent::new("proactive content")),
    ));
    let out = reduce(&mut rt, notification(chunk), &mut norm);

    assert!(has_event(&out.events, |event| matches!(
        event,
        ClientEvent::Warning(warning)
            if warning.message == "Received update with no active local request"
    )));
    assert!(has_event(&out.events, |event| matches!(
        event,
        ClientEvent::MessageDelta(delta) if delta.delta == "proactive content"
    )));
    assert!(rt.active.is_none());
    assert_eq!(rt.phase, SessionPhase::Idle);
}

#[test]
fn nori_status_bounds_unowned_activity_without_claiming_the_turn() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        notification(nori_status_update("working")),
        &mut norm,
    );
    let bounded = reduce(
        &mut rt,
        notification(acp::SessionUpdate::AgentMessageChunk(
            acp::ContentChunk::new(acp::ContentBlock::Text(acp::TextContent::new(
                "observed response",
            ))),
        )),
        &mut norm,
    );
    reduce(&mut rt, notification(nori_status_update("idle")), &mut norm);
    let unbounded = reduce(
        &mut rt,
        notification(acp::SessionUpdate::AgentMessageChunk(
            acp::ContentChunk::new(acp::ContentBlock::Text(acp::TextContent::new(
                "truly unowned",
            ))),
        )),
        &mut norm,
    );

    assert!(!has_event(&bounded.events, |event| matches!(
        event,
        ClientEvent::Warning(warning)
            if warning.message == "Received update with no active local request"
    )));
    assert!(has_event(&bounded.events, |event| matches!(
        event,
        ClientEvent::MessageDelta(delta) if delta.delta == "observed response"
    )));
    assert!(has_event(&unbounded.events, |event| matches!(
        event,
        ClientEvent::Warning(warning)
            if warning.message == "Received update with no active local request"
    )));
    assert!(rt.active.is_none());
    assert_eq!(rt.phase, SessionPhase::Idle);
}

#[test]
fn known_nori_status_updates_do_not_affect_an_owned_prompt() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();
    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    let owned_request_id = rt
        .active
        .as_ref()
        .expect("prompt should be active")
        .request_id
        .clone();

    let working = reduce(
        &mut rt,
        notification(nori_status_update("working")),
        &mut norm,
    );
    let idle = reduce(&mut rt, notification(nori_status_update("idle")), &mut norm);

    assert_eq!(rt.phase_view(), SessionPhaseView::Prompt);
    assert_eq!(
        rt.active.as_ref().map(|active| &active.request_id),
        Some(&owned_request_id)
    );
    for events in [&working.events, &idle.events] {
        assert!(!has_event(events, |event| matches!(
            event,
            ClientEvent::SessionPhaseChanged(_)
                | ClientEvent::PromptCompleted(_)
                | ClientEvent::Warning(_)
        )));
    }
}

fn nori_status_update(status: &str) -> acp::SessionUpdate {
    let mut meta = serde_json::Map::new();
    meta.insert("nori".to_string(), serde_json::json!({ "status": status }));
    acp::SessionUpdate::SessionInfoUpdate(acp::SessionInfoUpdate::new().meta(meta))
}

// =========================================================================
// 5. Queue drain
// =========================================================================

#[test]
fn prompt_submit_while_active_queues() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    let out = reduce(
        &mut rt,
        InboundEvent::PromptSubmit(QueuedPrompt {
            target_session: None,
            event_id: "evt-2".to_string(),
            kind: QueuedPromptKind::User,
            text: "second".to_string(),
            prompt_meta: None,
            original_content: text_content("second"),
            content: text_content("second"),
            display_text: Some("second".to_string()),
            shell_output: None,
            reclaim: None,
        }),
        &mut norm,
    );

    // Second prompt should be queued, not sent
    assert_eq!(rt.queue.len(), 1);
    assert_eq!(rt.queue[0].text, "second");

    // No SendPrompt side effect for the second one
    assert!(!has_side_effect(&out.side_effects, |e| matches!(
        e,
        SideEffect::SendPrompt { .. }
    )));
}

#[test]
fn end_turn_drains_queue() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(QueuedPrompt {
            target_session: None,
            event_id: "evt-2".to_string(),
            kind: QueuedPromptKind::User,
            text: "second".to_string(),
            prompt_meta: None,
            original_content: text_content("second"),
            content: text_content("second"),
            display_text: Some("second".to_string()),
            shell_output: None,
            reclaim: None,
        }),
        &mut norm,
    );

    // First prompt completes with EndTurn
    let out = reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::EndTurn,
        },
        &mut norm,
    );

    // Queue should be drained
    assert!(rt.queue.is_empty());

    // Should have transitioned directly to a new Prompt phase
    assert_eq!(rt.phase_view(), SessionPhaseView::Prompt);

    assert!(!has_event(&out.events, |e| matches!(
        e,
        ClientEvent::SessionPhaseChanged(SessionPhaseView::Prompt)
    )));

    // Should have a SendPrompt side effect for the queued prompt
    assert!(has_side_effect(&out.side_effects, |e| matches!(
        e,
        SideEffect::SendPrompt { .. }
    )));
}

#[test]
fn cancelled_does_not_drain_queue() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(QueuedPrompt {
            target_session: None,
            event_id: "evt-2".to_string(),
            kind: QueuedPromptKind::User,
            text: "second".to_string(),
            prompt_meta: None,
            original_content: text_content("second"),
            content: text_content("second"),
            display_text: Some("second".to_string()),
            shell_output: None,
            reclaim: None,
        }),
        &mut norm,
    );

    reduce(&mut rt, InboundEvent::CancelSubmit, &mut norm);
    reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::Cancelled,
        },
        &mut norm,
    );

    // Queue should NOT be drained
    assert_eq!(rt.queue.len(), 1);
    assert_eq!(rt.phase_view(), SessionPhaseView::Idle);
}

// =========================================================================
// 6. Tool snapshot ownership
// =========================================================================

#[test]
fn tool_call_gets_owner_request_id() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    let request_id = match &rt.phase {
        SessionPhase::Prompt { request_id, .. } => request_id.clone(),
        _ => panic!("expected Prompt phase"),
    };

    let mut tool_call = acp::ToolCall::new(
        acp::ToolCallId::from("tc-1".to_string()),
        "Read /tmp/test.rs".to_string(),
    );
    tool_call.kind = acp::ToolKind::Read;
    let update = acp::SessionUpdate::ToolCall(tool_call);
    reduce(&mut rt, notification(update), &mut norm);

    let snapshot = rt
        .persisted
        .tool_calls
        .get("tc-1")
        .expect("tool should exist");
    assert_eq!(
        snapshot.owner_request_id.as_deref(),
        Some(request_id.to_string().as_str())
    );
}

#[test]
fn cancel_marks_active_tools_cancelled() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );

    // Create a non-generic tool call (title with `/` so normalizer emits it)
    let mut tool_call = acp::ToolCall::new(
        acp::ToolCallId::from("tc-1".to_string()),
        "Read /tmp/test.rs".to_string(),
    );
    tool_call.kind = acp::ToolKind::Read;
    reduce(
        &mut rt,
        notification(acp::SessionUpdate::ToolCall(tool_call)),
        &mut norm,
    );

    // Cancel
    reduce(&mut rt, InboundEvent::CancelSubmit, &mut norm);

    let snapshot = rt
        .persisted
        .tool_calls
        .get("tc-1")
        .expect("tool should exist");
    assert_eq!(snapshot.phase, crate::normalized::ToolPhase::Failed);
}

// =========================================================================
// 7. Permission request lifecycle
// =========================================================================

#[test]
fn permission_during_prompt_is_resolved_on_cancel() {
    // The observable behavior of recording a permission request is that
    // it gets resolved as cancelled when a cancel arrives.
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    reduce(
        &mut rt,
        InboundEvent::PermissionRequest {
            request_id: "perm-1".to_string(),
            tool_call: Box::new(acp::ToolCallUpdate::new(
                "tc-1",
                acp::ToolCallUpdateFields::new(),
            )),
        },
        &mut norm,
    );
    reduce(
        &mut rt,
        InboundEvent::PermissionRequest {
            request_id: "perm-2".to_string(),
            tool_call: Box::new(acp::ToolCallUpdate::new(
                "tc-2",
                acp::ToolCallUpdateFields::new(),
            )),
        },
        &mut norm,
    );

    let out = reduce(&mut rt, InboundEvent::CancelSubmit, &mut norm);

    // Both permissions should be resolved as cancelled
    let cancelled_ids: Vec<&str> = out
        .side_effects
        .iter()
        .filter_map(|e| match e {
            SideEffect::ResolvePermissionCancelled { request_id } => Some(request_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(cancelled_ids.len(), 2);
    assert!(cancelled_ids.contains(&"perm-1"));
    assert!(cancelled_ids.contains(&"perm-2"));
}

#[test]
fn permission_request_while_idle_emits_warning() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    let out = reduce(
        &mut rt,
        InboundEvent::PermissionRequest {
            request_id: "perm-1".to_string(),
            tool_call: Box::new(acp::ToolCallUpdate::new(
                "tc-1",
                acp::ToolCallUpdateFields::new(),
            )),
        },
        &mut norm,
    );

    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::Warning(_)
    )));
}

// =========================================================================
// 8. Message assembly
// =========================================================================

#[test]
fn multiple_chunks_assembled_into_one_transcript_entry() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );

    for text in ["hello ", "world", "!"] {
        let chunk = acp::SessionUpdate::AgentMessageChunk(acp::ContentChunk::new(
            acp::ContentBlock::Text(acp::TextContent::new(text)),
        ));
        reduce(&mut rt, notification(chunk), &mut norm);
    }

    reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::EndTurn,
        },
        &mut norm,
    );

    // Should have exactly one agent message in transcript
    let agent_messages: Vec<_> = rt
        .persisted
        .transcript
        .iter()
        .filter(|m| m.role == crate::normalized::session_runtime::TranscriptRole::Agent)
        .collect();
    assert_eq!(agent_messages.len(), 1);
    assert_eq!(agent_messages[0].content, "hello world!");
}

#[test]
fn mixed_agent_and_thought_chunks_preserve_transcript_order() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );

    let updates = [
        acp::SessionUpdate::AgentMessageChunk(acp::ContentChunk::new(acp::ContentBlock::Text(
            acp::TextContent::new("CI is green."),
        ))),
        acp::SessionUpdate::AgentThoughtChunk(acp::ContentChunk::new(acp::ContentBlock::Text(
            acp::TextContent::new("Preparing PR."),
        ))),
        acp::SessionUpdate::AgentMessageChunk(acp::ContentChunk::new(acp::ContentBlock::Text(
            acp::TextContent::new("The PR is up."),
        ))),
    ];

    for update in updates {
        reduce(&mut rt, notification(update), &mut norm);
    }

    reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::EndTurn,
        },
        &mut norm,
    );

    let transcript: Vec<_> = rt
        .persisted
        .transcript
        .iter()
        .map(|message| (message.role, message.content.as_str()))
        .collect();

    assert_eq!(
        transcript,
        vec![
            (
                crate::normalized::session_runtime::TranscriptRole::User,
                "hello",
            ),
            (
                crate::normalized::session_runtime::TranscriptRole::Agent,
                "CI is green.",
            ),
            (
                crate::normalized::session_runtime::TranscriptRole::Thought,
                "Preparing PR.",
            ),
            (
                crate::normalized::session_runtime::TranscriptRole::Agent,
                "The PR is up.",
            ),
        ]
    );
}

// =========================================================================
// 9. Load lifecycle
// =========================================================================

#[test]
fn load_transitions_idle_to_loading_and_back() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::LoadSubmit {
            request_id: request_id("load-1"),
        },
        &mut norm,
    );

    assert_eq!(rt.phase_view(), SessionPhaseView::Loading);
    assert!(rt.active.is_some());
    let _active = rt.active.as_ref().unwrap();

    // Load response
    reduce(&mut rt, InboundEvent::LoadResponse, &mut norm);

    assert_eq!(rt.phase_view(), SessionPhaseView::Idle);
    assert!(rt.active.is_none());
}

#[test]
fn load_does_not_drain_queue() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    // Queue a prompt, then start a load
    // (Unusual but possible if load happens before queue is drained)
    rt.queue.push_back(simple_prompt());

    reduce(
        &mut rt,
        InboundEvent::LoadSubmit {
            request_id: request_id("load-1"),
        },
        &mut norm,
    );
    reduce(&mut rt, InboundEvent::LoadResponse, &mut norm);

    // Queue should NOT be drained by load completion
    assert_eq!(rt.queue.len(), 1);
}

// =========================================================================
// 10. Session metadata in any phase
// =========================================================================

#[test]
fn available_commands_update_accepted_in_any_phase() {
    let mut norm = new_normalizer();

    let cmd = acp::AvailableCommand::new("/test", "A test command");
    let update =
        acp::SessionUpdate::AvailableCommandsUpdate(acp::AvailableCommandsUpdate::new(vec![cmd]));

    // Test in Idle
    let mut rt = new_runtime();
    let out = reduce(&mut rt, notification(update.clone()), &mut norm);
    assert_eq!(rt.persisted.available_commands.len(), 1);
    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::AgentCommandsUpdate(_)
    )));

    // Test during Prompt
    let mut rt = new_runtime();
    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    let out = reduce(&mut rt, notification(update), &mut norm);
    assert_eq!(rt.persisted.available_commands.len(), 1);
    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::AgentCommandsUpdate(_)
    )));
}

#[test]
fn current_mode_update_is_accepted_while_idle_and_emits_info_event() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    let update = acp::SessionUpdate::CurrentModeUpdate(acp::CurrentModeUpdate::new("review"));
    let out = reduce(&mut rt, notification(update), &mut norm);

    assert_eq!(rt.persisted.current_mode.as_deref(), Some("review"));
    assert!(!has_event(&out.events, |e| matches!(
        e,
        ClientEvent::Warning(_)
    )));
    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::SessionModeChanged(_)
    )));
}

#[test]
fn config_option_update_is_accepted_while_idle_and_emits_info_event() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    let update = acp::SessionUpdate::ConfigOptionUpdate(acp::ConfigOptionUpdate::new(vec![
        sample_config_option(),
    ]));
    let out = reduce(&mut rt, notification(update), &mut norm);

    assert_eq!(rt.persisted.config_options.len(), 1);
    assert!(!has_event(&out.events, |e| matches!(
        e,
        ClientEvent::Warning(_)
    )));
    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::SessionConfigUpdate(update)
            if update.config_options == vec![sample_config_option()]
    )));
}

#[test]
fn session_info_update_is_accepted_while_idle_and_emits_info_event() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    let update = acp::SessionUpdate::SessionInfoUpdate(
        acp::SessionInfoUpdate::new()
            .title("Resume chat")
            .updated_at("2026-04-14T15:00:00Z"),
    );
    let out = reduce(&mut rt, notification(update), &mut norm);

    assert_eq!(
        rt.persisted.session_info.title.as_deref(),
        Some("Resume chat")
    );
    assert_eq!(
        rt.persisted.session_info.updated_at.as_deref(),
        Some("2026-04-14T15:00:00Z")
    );
    assert!(!has_event(&out.events, |e| matches!(
        e,
        ClientEvent::Warning(_)
    )));
    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::SessionUpdateInfo(info)
            if info.kind == crate::normalized::SessionUpdateKind::SessionInfo
    )));
}

#[test]
fn unknown_nori_status_remains_visible_session_metadata() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();
    let mut meta = serde_json::Map::new();
    meta.insert(
        "nori".to_string(),
        serde_json::json!({ "status": "paused" }),
    );

    let update = acp::SessionUpdate::SessionInfoUpdate(
        acp::SessionInfoUpdate::new()
            .title("Paused session")
            .meta(meta),
    );
    let out = reduce(&mut rt, notification(update), &mut norm);

    assert_eq!(
        rt.persisted.session_info.title.as_deref(),
        Some("Paused session")
    );
    assert!(has_event(&out.events, |event| matches!(
        event,
        ClientEvent::SessionUpdateInfo(info)
            if info.message.contains("Paused session")
    )));
}

#[test]
fn usage_update_is_accepted_while_idle_and_emits_info_event() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    let update = acp::SessionUpdate::UsageUpdate(
        acp::UsageUpdate::new(128, 4096).cost(acp::Cost::new(0.42, "USD")),
    );
    let out = reduce(&mut rt, notification(update), &mut norm);

    assert_eq!(
        rt.persisted.session_usage,
        Some(crate::normalized::session_runtime::SessionUsageState {
            used_tokens: 128,
            total_tokens: 4096,
            cost_display: Some("0.42 USD".to_string()),
        })
    );
    assert!(!has_event(&out.events, |e| matches!(
        e,
        ClientEvent::Warning(_)
    )));
    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::SessionUpdateInfo(info)
            if info.kind == crate::normalized::SessionUpdateKind::Usage
    )));
}

// =========================================================================
// 11. PromptFailed while cancelling
// =========================================================================

#[test]
fn prompt_failed_while_cancelling_transitions_to_idle_with_cancelled_stop_reason() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    reduce(&mut rt, InboundEvent::CancelSubmit, &mut norm);
    assert_eq!(rt.phase_view(), SessionPhaseView::Cancelling);

    let out = reduce(
        &mut rt,
        InboundEvent::PromptFailed { failure: None },
        &mut norm,
    );

    assert_eq!(rt.phase_view(), SessionPhaseView::Idle);
    assert!(rt.active.is_none());
    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::PromptCompleted(completed)
            if completed.stop_reason == acp::StopReason::Cancelled
    )));
}

#[test]
fn prompt_failed_carries_failure_disposition_onto_completion() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );

    let out = reduce(
        &mut rt,
        InboundEvent::PromptFailed {
            failure: Some(nori_protocol::RequestFailure {
                request_id: None,
                message: "the agent failed".to_string(),
                kind: nori_protocol::RequestFailureKind::Fatal,
                error: None,
            }),
        },
        &mut norm,
    );

    assert!(has_event(&out.events, |e| matches!(
        e,
        ClientEvent::PromptCompleted(completed)
            if completed.failure == Some(crate::normalized::TurnFailure::Fatal)
    )));
}

// =========================================================================
// Unowned-update warning de-duplication
// =========================================================================

fn orphan_tool_update(call_id: &'static str) -> acp::SessionUpdate {
    acp::SessionUpdate::ToolCallUpdate(acp::ToolCallUpdate::new(
        call_id,
        acp::ToolCallUpdateFields::new()
            .title("Read Cargo.toml")
            .kind(acp::ToolKind::Read)
            .status(acp::ToolCallStatus::Completed)
            .raw_input(serde_json::json!({ "path": "Cargo.toml" })),
    ))
}

fn count_orphan_warnings(events: &[ClientEvent]) -> usize {
    events
        .iter()
        .filter(|event| match event {
            ClientEvent::Warning(warning) => {
                warning.message == "Received update with no active local request"
            }
            _ => false,
        })
        .count()
}

fn count_tool_snapshots(events: &[ClientEvent]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, ClientEvent::ToolSnapshot(_)))
        .count()
}

#[test]
fn orphan_warning_is_emitted_only_once_per_burst() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    let first = reduce(
        &mut rt,
        notification(orphan_tool_update("call-1")),
        &mut norm,
    );
    let second = reduce(
        &mut rt,
        notification(orphan_tool_update("call-2")),
        &mut norm,
    );
    let third = reduce(
        &mut rt,
        notification(orphan_tool_update("call-3")),
        &mut norm,
    );

    let warnings = count_orphan_warnings(&first.events)
        + count_orphan_warnings(&second.events)
        + count_orphan_warnings(&third.events);
    assert_eq!(
        warnings, 1,
        "expected exactly one unowned-update warning across the burst"
    );

    let snapshots = count_tool_snapshots(&first.events)
        + count_tool_snapshots(&second.events)
        + count_tool_snapshots(&third.events);
    assert_eq!(
        snapshots, 3,
        "every unowned update should still produce a tool snapshot"
    );
}

#[test]
fn orphan_warning_resets_when_a_new_prompt_starts() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();

    // First burst while idle.
    let first = reduce(
        &mut rt,
        notification(orphan_tool_update("call-1")),
        &mut norm,
    );
    let second = reduce(
        &mut rt,
        notification(orphan_tool_update("call-2")),
        &mut norm,
    );
    assert_eq!(
        count_orphan_warnings(&first.events) + count_orphan_warnings(&second.events),
        1
    );

    // Start a new prompt and finalize it back to idle.
    reduce(
        &mut rt,
        InboundEvent::PromptSubmit(simple_prompt()),
        &mut norm,
    );
    reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::EndTurn,
        },
        &mut norm,
    );
    assert_eq!(rt.phase_view(), SessionPhaseView::Idle);

    // A later unowned burst warns once again.
    let third = reduce(
        &mut rt,
        notification(orphan_tool_update("call-3")),
        &mut norm,
    );
    let fourth = reduce(
        &mut rt,
        notification(orphan_tool_update("call-4")),
        &mut norm,
    );
    assert_eq!(
        count_orphan_warnings(&third.events) + count_orphan_warnings(&fourth.events),
        1,
        "a new prompt should reset the burst window so the warning fires again"
    );
}

// =========================================================================
// Lifecycle hooks a turn asks for
// =========================================================================

fn hooks_asked_for(
    rt: &mut SessionRuntime,
    norm: &mut ClientEventNormalizer,
    events: Vec<InboundEvent>,
) -> Vec<&'static str> {
    events
        .into_iter()
        .flat_map(|event| reduce(rt, event, norm).hooks)
        .map(|run| run.event.name())
        .collect()
}

fn agent_text(text: &str) -> InboundEvent {
    notification(acp::SessionUpdate::AgentMessageChunk(
        acp::ContentChunk::new(acp::ContentBlock::Text(acp::TextContent::new(text))),
    ))
}

fn tool_update(call_id: &'static str, status: acp::ToolCallStatus) -> InboundEvent {
    notification(acp::SessionUpdate::ToolCallUpdate(
        acp::ToolCallUpdate::new(
            call_id,
            acp::ToolCallUpdateFields::new()
                .title("Terminal")
                .status(status),
        ),
    ))
}

fn prompt_of_kind(kind: QueuedPromptKind) -> InboundEvent {
    InboundEvent::PromptSubmit(QueuedPrompt {
        kind,
        ..simple_prompt()
    })
}

#[test]
fn a_streamed_answer_asks_for_pre_agent_response_once() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();
    let hooks = hooks_asked_for(
        &mut rt,
        &mut norm,
        vec![
            prompt_of_kind(QueuedPromptKind::User),
            agent_text(""),
            agent_text("Hello"),
            agent_text(" there"),
        ],
    );
    assert_eq!(hooks, vec!["pre_agent_response"]);
}

#[test]
fn a_tool_first_seen_through_an_update_asks_for_each_tool_hook_once() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();
    let hooks = hooks_asked_for(
        &mut rt,
        &mut norm,
        vec![
            prompt_of_kind(QueuedPromptKind::User),
            tool_update("tc-1", acp::ToolCallStatus::InProgress),
            notification(acp::SessionUpdate::ToolCall(
                acp::ToolCall::new("tc-1", "Terminal").status(acp::ToolCallStatus::InProgress),
            )),
            tool_update("tc-1", acp::ToolCallStatus::Completed),
            tool_update("tc-1", acp::ToolCallStatus::Completed),
        ],
    );
    assert_eq!(hooks, vec!["pre_tool_call", "post_tool_call"]);
}

#[test]
fn a_goal_continuation_turn_asks_for_agent_and_tool_hooks() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();
    let hooks = hooks_asked_for(
        &mut rt,
        &mut norm,
        vec![
            prompt_of_kind(QueuedPromptKind::GoalContinuation),
            agent_text("Continuing"),
            tool_update("tc-1", acp::ToolCallStatus::Completed),
        ],
    );
    assert_eq!(
        hooks,
        vec!["pre_agent_response", "pre_tool_call", "post_tool_call"]
    );
}

#[test]
fn a_compaction_turn_asks_for_no_hooks() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();
    let hooks = hooks_asked_for(
        &mut rt,
        &mut norm,
        vec![
            prompt_of_kind(QueuedPromptKind::Compact),
            agent_text("Summary"),
            tool_update("tc-1", acp::ToolCallStatus::Completed),
        ],
    );
    assert_eq!(hooks, Vec::<&str>::new());
}

fn end_turn() -> InboundEvent {
    InboundEvent::PromptResponse {
        stop_reason: acp::StopReason::EndTurn,
    }
}

#[test]
fn each_turn_asks_for_its_own_agent_and_tool_hooks() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();
    let turn = || {
        vec![
            prompt_of_kind(QueuedPromptKind::User),
            agent_text("Hello"),
            tool_update("tc-1", acp::ToolCallStatus::Completed),
            end_turn(),
        ]
    };
    let hooks = hooks_asked_for(
        &mut rt,
        &mut norm,
        turn().into_iter().chain(turn()).collect(),
    );
    let one_turn = ["pre_agent_response", "pre_tool_call", "post_tool_call"];
    assert_eq!(hooks, [one_turn, one_turn].concat());
}

#[test]
fn updates_after_a_turn_ends_ask_for_no_hooks() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();
    let hooks = hooks_asked_for(
        &mut rt,
        &mut norm,
        vec![
            prompt_of_kind(QueuedPromptKind::User),
            tool_update("tc-1", acp::ToolCallStatus::InProgress),
            end_turn(),
            agent_text("Late text"),
            tool_update("tc-1", acp::ToolCallStatus::Completed),
        ],
    );
    assert_eq!(hooks, vec!["pre_tool_call"]);
}

#[test]
fn a_cancelled_turn_runs_no_hooks_until_it_ends_then_reports_its_unfinished_tools() {
    let mut rt = new_runtime();
    let mut norm = new_normalizer();
    for event in [
        prompt_of_kind(QueuedPromptKind::User),
        tool_update("tc-done", acp::ToolCallStatus::Completed),
        tool_update("tc-failing", acp::ToolCallStatus::InProgress),
        tool_update("tc-open", acp::ToolCallStatus::InProgress),
    ] {
        reduce(&mut rt, event, &mut norm);
    }

    let while_cancelling = hooks_asked_for(
        &mut rt,
        &mut norm,
        vec![
            InboundEvent::CancelSubmit,
            agent_text("Stopping"),
            tool_update("tc-failing", acp::ToolCallStatus::Failed),
            tool_update("tc-new", acp::ToolCallStatus::InProgress),
        ],
    );
    let at_end = reduce(
        &mut rt,
        InboundEvent::PromptResponse {
            stop_reason: acp::StopReason::Cancelled,
        },
        &mut norm,
    )
    .hooks;

    let post = |call_id: &str, status: &str| HookRun {
        event: HookEvent::PostToolCall,
        env: [
            ("NORI_HOOK_TOOL_CALL_ID", call_id),
            ("NORI_HOOK_TOOL_NAME", "Terminal"),
            ("NORI_HOOK_TOOL_KIND", "other"),
            ("NORI_HOOK_TOOL_STATUS", status),
        ]
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect(),
    };
    assert_eq!(while_cancelling, Vec::<&str>::new());
    assert_eq!(
        at_end,
        vec![post("tc-failing", "failed"), post("tc-open", "cancelled")]
    );
}
