use std::path::PathBuf;

use nori_protocol::AcpEvent;
use nori_protocol::SessionEvent;
use nori_protocol::acp::v1 as acp;
use pretty_assertions::assert_eq;

use super::*;
use crate::transcript::AssistantEntry;
use crate::transcript::ContentBlock;
use crate::transcript::SessionEventEntry;
use crate::transcript::SessionMetaEntry;
use crate::transcript::TranscriptEntry;
use crate::transcript::TranscriptLine;
use crate::transcript::UserEntry;

const SOURCE: &str = "claude-code";

fn transcript(entries: Vec<TranscriptEntry>) -> Transcript {
    let meta = SessionMetaEntry {
        session_id: "00000000-0000-4000-8000-000000000001".to_string(),
        project_id: "synthetic-project".to_string(),
        started_at: "2026-12-17T00:00:00.000Z".to_string(),
        cwd: PathBuf::from("/tmp/synthetic"),
        agent: Some(SOURCE.to_string()),
        cli_version: "0.0.0".to_string(),
        git: None,
        acp_session_id: Some("synthetic-acp-1".to_string()),
        forked_from: None,
        fork: None,
    };
    let mut lines = vec![TranscriptLine::new(TranscriptEntry::SessionMeta(
        meta.clone(),
    ))];
    lines.extend(entries.into_iter().map(TranscriptLine::new));
    Transcript {
        meta,
        entries: lines,
    }
}

fn user(text: &str) -> TranscriptEntry {
    TranscriptEntry::User(UserEntry {
        id: format!("user-{text}"),
        content: text.to_string(),
        attachments: Vec::new(),
    })
}

fn event(event: SessionEvent) -> TranscriptEntry {
    TranscriptEntry::SessionEvent(SessionEventEntry::new(event))
}

fn update(update: acp::SessionUpdate) -> TranscriptEntry {
    event(SessionEvent::Acp(AcpEvent::Notification(
        acp::AgentNotification::SessionNotification(acp::SessionNotification::new(
            "synthetic-acp-1",
            update,
        )),
    )))
}

fn agent_says(text: &str) -> TranscriptEntry {
    update(acp::SessionUpdate::AgentMessageChunk(
        acp::ContentChunk::new(acp::ContentBlock::Text(acp::TextContent::new(text))),
    ))
}

fn agent_thinks(text: &str) -> TranscriptEntry {
    update(acp::SessionUpdate::AgentThoughtChunk(
        acp::ContentChunk::new(acp::ContentBlock::Text(acp::TextContent::new(text))),
    ))
}

fn tool(id: &str, title: &str, status: acp::ToolCallStatus) -> TranscriptEntry {
    update(acp::SessionUpdate::ToolCall(
        acp::ToolCall::new(id.to_string(), title).status(status),
    ))
}

fn tool_output(id: &str, status: acp::ToolCallStatus, output: &str) -> TranscriptEntry {
    let fields = acp::ToolCallUpdateFields::new()
        .status(status)
        .content(vec![acp::ToolCallContent::from(output.to_string())]);
    update(acp::SessionUpdate::ToolCallUpdate(
        acp::ToolCallUpdate::new(id.to_string(), fields),
    ))
}

fn permission_request(option_name: &str) -> TranscriptEntry {
    event(SessionEvent::Acp(AcpEvent::Request {
        request_id: acp::RequestId::Number(90),
        request: acp::AgentRequest::RequestPermissionRequest(acp::RequestPermissionRequest::new(
            "synthetic-acp-1",
            acp::ToolCallUpdate::new("call-perm", acp::ToolCallUpdateFields::new()),
            vec![acp::PermissionOption::new(
                "always",
                option_name,
                acp::PermissionOptionKind::AllowAlways,
            )],
        )),
    }))
}

fn turn_done(id: i64) -> TranscriptEntry {
    event(SessionEvent::Acp(AcpEvent::Response {
        request_id: acp::RequestId::Number(id),
        response: Ok(acp::AgentResponse::PromptResponse(
            acp::PromptResponse::new(acp::StopReason::EndTurn),
        )),
    }))
}

fn build(entries: Vec<TranscriptEntry>) -> Result<ForkTransfer, TransferError> {
    build_fork_transfer(&transcript(entries), SOURCE, TransferLimits::default())
}

fn position(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("expected {needle:?} in:\n{haystack}"))
}

#[test]
fn carries_finished_turns_in_order_and_names_the_source() {
    let transfer = build(vec![
        user("sketch a parser for the lilac format"),
        agent_says("Start with a table-driven "),
        agent_says("lexer."),
        turn_done(1),
        user("now add three tests"),
        agent_says("Added three tests."),
        turn_done(2),
    ])
    .unwrap();

    assert_eq!(
        (
            transfer.turns_carried,
            transfer.turns_omitted,
            transfer.unfinished_turn_omitted
        ),
        (2, 0, false)
    );
    let context = &transfer.context;
    assert!(
        context.contains(SOURCE),
        "names the source agent:\n{context}"
    );
    assert!(
        context.contains("reconstructed"),
        "says the record is reconstructed:\n{context}"
    );
    let order = [
        position(context, "sketch a parser for the lilac format"),
        position(context, "Start with a table-driven lexer."),
        position(context, "now add three tests"),
        position(context, "Added three tests."),
    ];
    assert!(order.is_sorted(), "turns keep their order:\n{context}");
}

#[test]
fn leaves_out_reasoning_tool_output_and_approvals() {
    let transfer = build(vec![
        user("read the notes file"),
        agent_thinks("private chain of thought amber"),
        permission_request("Always allow reading notes"),
        tool("call-1", "Read notes.md", acp::ToolCallStatus::InProgress),
        tool_output(
            "call-1",
            acp::ToolCallStatus::Completed,
            "file body maple-output",
        ),
        tool("call-2", "Run lint", acp::ToolCallStatus::InProgress),
        tool_output("call-2", acp::ToolCallStatus::Failed, "lint log"),
        tool("call-3", "Fetch index", acp::ToolCallStatus::Pending),
        agent_says("The notes list two open items."),
        turn_done(1),
    ])
    .unwrap();

    let context = &transfer.context;
    for private in [
        "private chain of thought amber",
        "maple-output",
        "Always allow reading notes",
    ] {
        assert!(
            !context.contains(private),
            "{private:?} must not be carried:\n{context}"
        );
    }
    let tool_line = context
        .lines()
        .find(|line| line.contains("Read notes.md"))
        .unwrap_or_else(|| panic!("tool call is noted:\n{context}"));
    assert!(
        tool_line.contains("completed"),
        "the note reports the final status: {tool_line}"
    );
    for (title, status) in [("Run lint", "failed"), ("Fetch index", "did not finish")] {
        let line = context
            .lines()
            .find(|line| line.contains(title))
            .unwrap_or_else(|| panic!("{title} is noted:\n{context}"));
        assert!(line.contains(status), "{title} reports {status}: {line}");
    }
    assert!(context.contains("The notes list two open items."));
}

#[test]
fn an_unfinished_last_turn_is_left_out() {
    let transfer = build(vec![
        user("rename the module"),
        agent_says("Renamed it."),
        turn_done(1),
        user("now rewrite main.rs"),
        tool("call-2", "Edit main.rs", acp::ToolCallStatus::Pending),
        agent_says("Starting the rewrite"),
    ])
    .unwrap();

    assert_eq!(
        (
            transfer.turns_carried,
            transfer.turns_omitted,
            transfer.unfinished_turn_omitted
        ),
        (1, 0, true)
    );
    for unfinished in [
        "now rewrite main.rs",
        "Edit main.rs",
        "Starting the rewrite",
    ] {
        assert!(
            !transfer.context.contains(unfinished),
            "{unfinished:?} belongs to the unfinished turn:\n{}",
            transfer.context
        );
    }
}

#[test]
fn a_turn_the_user_moved_past_counts_as_finished() {
    let transfer = build(vec![
        user("first question"),
        agent_says("partial answer before a crash"),
        user("second question"),
        agent_says("second answer"),
        turn_done(2),
    ])
    .unwrap();

    assert_eq!(transfer.turns_carried, 2);
    assert!(transfer.context.contains("partial answer before a crash"));
}

#[test]
fn legacy_assistant_entries_carry_text_without_thinking() {
    let transfer = build(vec![
        user("legacy question"),
        TranscriptEntry::Assistant(AssistantEntry {
            id: "a-1".to_string(),
            content: vec![
                ContentBlock::Thinking {
                    thinking: "legacy hidden reasoning".to_string(),
                },
                ContentBlock::Text {
                    text: "legacy visible answer".to_string(),
                },
            ],
            agent: Some(SOURCE.to_string()),
        }),
    ])
    .unwrap();

    assert_eq!(transfer.turns_carried, 1);
    assert!(transfer.context.contains("legacy visible answer"));
    assert!(!transfer.context.contains("legacy hidden reasoning"));
}

#[test]
fn keeps_the_newest_turns_within_the_budget() {
    let mut entries = Vec::new();
    for turn in 1..=6 {
        entries.push(user(&format!("question number {turn} {}", "x".repeat(200))));
        entries.push(agent_says(&format!(
            "answer number {turn} {}",
            "y".repeat(200)
        )));
        entries.push(turn_done(turn));
    }
    let transfer = build_fork_transfer(
        &transcript(entries),
        SOURCE,
        TransferLimits {
            max_chars: 2_500,
            max_item_chars: 1_000,
        },
    )
    .unwrap();

    assert!(transfer.turns_carried >= 1 && transfer.turns_carried < 6);
    assert_eq!(transfer.turns_carried + transfer.turns_omitted, 6);
    assert!(transfer.context.chars().count() <= 2_500);
    assert!(transfer.context.contains("question number 6"));
    assert!(!transfer.context.contains("question number 1 "));
    assert!(
        transfer
            .context
            .contains(&format!("{} earlier", transfer.turns_omitted)),
        "the record says how many turns were left out:\n{}",
        transfer.context
    );
}

#[test]
fn a_long_message_is_shortened() {
    let transfer = build_fork_transfer(
        &transcript(vec![
            user("summarize"),
            agent_says(&"z".repeat(20_000)),
            turn_done(1),
        ]),
        SOURCE,
        TransferLimits {
            max_chars: 30_000,
            max_item_chars: 1_000,
        },
    )
    .unwrap();

    let kept = transfer.context.matches('z').count();
    assert_eq!(transfer.turns_carried, 1);
    assert!(
        kept > 0 && kept <= 1_000,
        "kept {kept} characters of the long message"
    );
    assert!(transfer.context.contains("summarize"));
}

#[test]
fn a_stopped_turn_counts_as_finished() {
    let stopped = event(SessionEvent::Acp(AcpEvent::Response {
        request_id: acp::RequestId::Number(1),
        response: Ok(acp::AgentResponse::PromptResponse(
            acp::PromptResponse::new(acp::StopReason::Cancelled),
        )),
    }));
    let transfer = build(vec![
        user("stopped question"),
        agent_says("half an answer"),
        stopped,
    ])
    .unwrap();

    assert_eq!(
        (transfer.turns_carried, transfer.unfinished_turn_omitted),
        (1, false)
    );
    assert!(transfer.context.contains("half an answer"));
}

#[test]
fn an_error_from_another_request_does_not_finish_the_running_turn() {
    let option_refused = event(SessionEvent::Acp(AcpEvent::Response {
        request_id: acp::RequestId::Number(7),
        response: Err(acp::Error::new(-32602, "synthetic option refusal")),
    }));
    let transfer = build(vec![
        user("first question"),
        agent_says("first answer"),
        turn_done(1),
        user("running question"),
        agent_says("partial running answer"),
        option_refused,
    ])
    .unwrap();

    assert_eq!(
        (transfer.turns_carried, transfer.unfinished_turn_omitted),
        (1, true)
    );
    assert!(!transfer.context.contains("partial running answer"));
}

#[test]
fn an_oversized_newest_turn_keeps_its_ending_within_the_budget() {
    let transfer = build_fork_transfer(
        &transcript(vec![
            user("explain everything"),
            agent_says(&format!("{} FINAL CONCLUSION", "z".repeat(10_000))),
            turn_done(1),
        ]),
        SOURCE,
        TransferLimits {
            max_chars: 2_000,
            max_item_chars: 100_000,
        },
    )
    .unwrap();

    assert_eq!(transfer.turns_carried, 1);
    assert!(transfer.context.chars().count() <= 2_000);
    assert!(
        transfer.context.contains("FINAL CONCLUSION"),
        "the end of the answer is kept:\n{}",
        transfer.context
    );
    assert!(transfer.context.ends_with('\n'));
}

#[test]
fn limits_too_small_for_the_header_are_refused() {
    let result = build_fork_transfer(
        &transcript(vec![user("q"), agent_says("a"), turn_done(1)]),
        SOURCE,
        TransferLimits {
            max_chars: 50,
            max_item_chars: 50,
        },
    );

    assert_eq!(result, Err(TransferError::LimitsTooSmall));
}

#[test]
fn refuses_when_nothing_has_finished() {
    assert_eq!(build(Vec::new()), Err(TransferError::NothingToCarry));
    assert_eq!(
        build(vec![user("only question"), agent_says("still typing")]),
        Err(TransferError::NothingToCarry)
    );
}

#[test]
fn a_record_carried_into_this_session_is_passed_on() {
    let mut child = transcript(vec![
        user("follow-up on the other agent"),
        agent_says("follow-up answer"),
        turn_done(1),
    ]);
    child.meta.fork = Some(crate::transcript::ForkMeta {
        source_agent: Some("codex".to_string()),
        carried_context: Some("record from grandparent violet".to_string()),
        turns_carried: 1,
        turns_omitted: 0,
    });

    let transfer = build_fork_transfer(&child, SOURCE, TransferLimits::default()).unwrap();

    let context = &transfer.context;
    assert!(
        position(context, "record from grandparent violet")
            < position(context, "follow-up on the other agent"),
        "the inherited record comes first:\n{context}"
    );
}

#[test]
fn an_inherited_record_stays_within_the_budget() {
    let mut child = transcript(vec![
        user("newest question indigo"),
        agent_says("newest answer"),
        turn_done(1),
    ]);
    child.meta.fork = Some(crate::transcript::ForkMeta {
        source_agent: Some("codex".to_string()),
        carried_context: Some("w".repeat(50_000)),
        turns_carried: 9,
        turns_omitted: 0,
    });

    let transfer = build_fork_transfer(
        &child,
        SOURCE,
        TransferLimits {
            max_chars: 4_000,
            max_item_chars: 1_000,
        },
    )
    .unwrap();

    assert!(transfer.context.chars().count() <= 4_000);
    assert!(transfer.context.contains("newest question indigo"));
}

#[test]
fn a_nested_record_ends_once() {
    let grandparent = build(vec![
        user("oldest question"),
        agent_says("oldest answer"),
        turn_done(1),
    ])
    .unwrap();
    let mut child = transcript(vec![
        user("newer question"),
        agent_says("newer answer"),
        turn_done(1),
    ]);
    child.meta.fork = Some(crate::transcript::ForkMeta {
        source_agent: Some("codex".to_string()),
        carried_context: Some(grandparent.context),
        turns_carried: 1,
        turns_omitted: 0,
    });

    let transfer = build_fork_transfer(&child, SOURCE, TransferLimits::default()).unwrap();

    assert_eq!(
        transfer.context.matches("[End of the fork record").count(),
        1,
        "{}",
        transfer.context
    );
    assert!(transfer.context.contains("oldest question"));
}

#[test]
fn a_child_that_never_sent_a_message_passes_its_record_on() {
    let mut child = transcript(Vec::new());
    child.meta.fork = Some(crate::transcript::ForkMeta {
        source_agent: Some("codex".to_string()),
        carried_context: Some("record from an unprompted child".to_string()),
        turns_carried: 1,
        turns_omitted: 0,
    });

    let transfer = build_fork_transfer(&child, SOURCE, TransferLimits::default()).unwrap();

    assert_eq!(
        transfer.turns_carried, 1,
        "the inherited record counts the turn it carried"
    );
    assert!(transfer.context.contains("record from an unprompted child"));
}

#[test]
fn separate_agent_messages_stay_separate() {
    let transfer = build(vec![
        user("may I edit the file"),
        agent_says("Asking first, here"),
        permission_request("Allow once"),
        agent_says("Permission granted, editing."),
        turn_done(1),
    ])
    .unwrap();

    let agent_lines = transfer
        .context
        .lines()
        .filter(|line| line.starts_with("Agent:"))
        .collect::<Vec<_>>();
    assert_eq!(
        agent_lines,
        vec![
            "Agent: Asking first, here",
            "Agent: Permission granted, editing."
        ]
    );
}

#[test]
fn a_chained_record_has_one_header_and_continuous_turn_numbers() {
    let grandparent = build(vec![
        user("first ancestral question"),
        agent_says("first ancestral answer"),
        turn_done(1),
        user("second ancestral question"),
        agent_says("second ancestral answer"),
        turn_done(2),
    ])
    .unwrap();
    let mut child = transcript(vec![
        user("child question"),
        agent_says("child answer"),
        turn_done(1),
    ]);
    child.meta.fork = Some(crate::transcript::ForkMeta {
        source_agent: Some("codex".to_string()),
        carried_context: Some(grandparent.context),
        turns_carried: 2,
        turns_omitted: 0,
    });

    let context = build_fork_transfer(&child, SOURCE, TransferLimits::default())
        .unwrap()
        .context;

    assert_eq!(
        context.matches("[Nori fork record]").count(),
        1,
        "{context}"
    );
    assert_eq!(
        context.matches("reconstructed from").count(),
        1,
        "the explanation appears once:\n{context}"
    );
    let order = [
        position(&context, "[Turn 1]\nUser: first ancestral question"),
        position(&context, "[Turn 2]\nUser: second ancestral question"),
        position(&context, "[Turn 3]\nUser: child question"),
    ];
    assert!(order.is_sorted(), "{context}");
    assert_eq!(context.matches("[Turn 1]").count(), 1, "{context}");
}

fn inherit(record: &ForkTransfer, entries: Vec<TranscriptEntry>) -> Transcript {
    let mut child = transcript(entries);
    child.meta.fork = Some(crate::transcript::ForkMeta {
        source_agent: Some("codex".to_string()),
        carried_context: Some(record.context.clone()),
        turns_carried: record.turns_carried,
        turns_omitted: record.turns_omitted,
    });
    child
}

#[test]
fn a_chained_record_whose_parent_record_lost_its_markers_keeps_one_header() {
    let parent_record = build_fork_transfer(
        &transcript(vec![
            user("one huge question"),
            agent_says(&"q".repeat(5_000)),
            turn_done(1),
        ]),
        SOURCE,
        TransferLimits {
            max_chars: 2_000,
            max_item_chars: 100_000,
        },
    )
    .unwrap();
    let child = inherit(
        &parent_record,
        vec![
            user("child question"),
            agent_says("child answer"),
            turn_done(1),
        ],
    );

    let context = build_fork_transfer(&child, SOURCE, TransferLimits::default())
        .unwrap()
        .context;

    assert_eq!(
        context.matches("[Nori fork record]").count(),
        1,
        "{context}"
    );
    assert_eq!(
        context.matches("reconstructed from").count(),
        1,
        "{context}"
    );
}

#[test]
fn a_cut_inherited_record_states_the_turns_it_still_holds() {
    let mut entries = Vec::new();
    for turn in 1..=6 {
        entries.push(user(&format!(
            "ancestral question {turn} {}",
            "x".repeat(300)
        )));
        entries.push(agent_says(&format!("ancestral answer {turn}")));
        entries.push(turn_done(turn));
    }
    let parent_record = build(entries).unwrap();
    let child = inherit(
        &parent_record,
        vec![
            user("child question"),
            agent_says("child answer"),
            turn_done(1),
        ],
    );

    let transfer = build_fork_transfer(
        &child,
        SOURCE,
        TransferLimits {
            max_chars: 2_400,
            max_item_chars: 1_000,
        },
    )
    .unwrap();

    let context = &transfer.context;
    assert_eq!(
        transfer.turns_carried + transfer.turns_omitted,
        7,
        "{context}"
    );
    assert!(transfer.turns_omitted > 0, "{context}");
    let first_kept = transfer.turns_omitted + 1;
    assert!(
        context.contains(&format!("{} earlier turn", transfer.turns_omitted))
            && context.contains(&format!("[Turn {first_kept}]"))
            && !context.contains("Turns 1 to"),
        "the header and turn numbers agree on what was left out:\n{context}"
    );
    assert!(
        context.contains("[Turn 7]\nUser: child question"),
        "{context}"
    );
}

#[test]
fn a_follow_up_injected_into_an_unfinished_turn_does_not_finish_it() {
    let transfer = build(vec![
        user("first question"),
        agent_says("first answer"),
        turn_done(1),
        user("busy original question"),
        agent_says("partial busy answer"),
        user("injected follow-up"),
    ])
    .unwrap();

    assert_eq!(
        (
            transfer.turns_carried,
            transfer.turns_omitted,
            transfer.unfinished_turn_omitted
        ),
        (1, 0, true)
    );
    assert!(!transfer.context.contains("busy original question"));
    assert!(!transfer.context.contains("partial busy answer"));
}

#[test]
fn finished_history_stops_at_the_last_answered_turn() {
    let entries = vec![
        user("first question"),
        agent_says("first answer"),
        turn_done(1),
        user("busy original question"),
        permission_request("Allow once"),
        user("injected follow-up"),
    ];

    let kept = finished_history(entries);

    assert_eq!(kept.len(), 3);
}

#[test]
fn a_message_line_that_looks_like_a_turn_marker_is_not_counted() {
    let parent_record = build(vec![
        user("notes:\n[Turn 9]\nend of notes"),
        agent_says("noted"),
        turn_done(1),
    ])
    .unwrap();
    let child = inherit(
        &parent_record,
        vec![
            user("child question"),
            agent_says("child answer"),
            turn_done(1),
        ],
    );

    let transfer = build_fork_transfer(&child, SOURCE, TransferLimits::default()).unwrap();

    assert_eq!(transfer.turns_carried, 2, "{}", transfer.context);
    assert!(transfer.context.contains("[Turn 2]\nUser: child question"));
}

#[test]
fn consecutive_legacy_assistant_messages_stay_separate() {
    let assistant = |id: &str, text: &str| {
        TranscriptEntry::Assistant(AssistantEntry {
            id: id.to_string(),
            content: vec![ContentBlock::Text {
                text: text.to_string(),
            }],
            agent: Some(SOURCE.to_string()),
        })
    };
    let transfer = build(vec![
        user("legacy question"),
        assistant("a-1", "first legacy message"),
        assistant("a-2", "second legacy message"),
    ])
    .unwrap();

    assert!(
        transfer
            .context
            .contains("Agent: first legacy message\nAgent: second legacy message"),
        "{}",
        transfer.context
    );
}
