//! Goodbye-card statistics fed by raw ACP tool updates, the way plain `nori`
//! and `nori attach` both deliver them to the chat widget. Every payload is
//! synthetic and shaped after the adapter it names.

use super::*;
use nori_protocol::acp::v1 as acp;
use pretty_assertions::assert_eq;
use std::collections::HashMap;

fn notification(update: acp::SessionUpdate) -> nori_protocol::SessionEvent {
    nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Notification(
        acp::AgentNotification::SessionNotification(acp::SessionNotification::new(
            "session", update,
        )),
    ))
}

fn send(chat: &mut ChatWidget, updates: Vec<acp::SessionUpdate>) {
    let generation = chat.session_generation;
    for update in updates {
        chat.handle_session_event(generation, notification(update));
    }
}

fn start(id: &str, title: &str, kind: acp::ToolKind) -> acp::SessionUpdate {
    acp::SessionUpdate::ToolCall(
        acp::ToolCall::new(acp::ToolCallId::new(id), title)
            .kind(kind)
            .status(acp::ToolCallStatus::Pending)
            .raw_input(serde_json::json!({})),
    )
}

fn update(id: &str, fields: acp::ToolCallUpdateFields) -> acp::SessionUpdate {
    acp::SessionUpdate::ToolCallUpdate(acp::ToolCallUpdate::new(acp::ToolCallId::new(id), fields))
}

fn running() -> acp::ToolCallUpdateFields {
    acp::ToolCallUpdateFields::new().status(acp::ToolCallStatus::InProgress)
}

fn completed() -> acp::ToolCallUpdateFields {
    acp::ToolCallUpdateFields::new().status(acp::ToolCallStatus::Completed)
}

/// One OpenCode web search: the pending call carries the tool ID, the running
/// updates bring the arguments and a quoted title, and the completion renames
/// it once more. The completion is repeated, as a reconnecting client sees it.
fn opencode_web_search(id: &str, query: &str) -> Vec<acp::SessionUpdate> {
    vec![
        start(id, "websearch", acp::ToolKind::Other),
        update(
            id,
            running().raw_input(serde_json::json!({ "query": query, "numResults": 8 })),
        ),
        update(
            id,
            running().title(format!("Parallel Web Search \"{query}\"")),
        ),
        update(
            id,
            completed()
                .title(format!("Parallel Web Search: {query}"))
                .raw_output(serde_json::json!({
                    "output": "synthetic results",
                    "metadata": { "provider": "parallel", "truncated": false }
                })),
        ),
        update(id, completed()),
    ]
}

fn finished(
    id: &str,
    title: &str,
    kind: acp::ToolKind,
    input: serde_json::Value,
) -> Vec<acp::SessionUpdate> {
    vec![
        acp::SessionUpdate::ToolCall(
            acp::ToolCall::new(acp::ToolCallId::new(id), title)
                .kind(kind)
                .status(acp::ToolCallStatus::InProgress)
                .raw_input(input),
        ),
        update(id, completed()),
    ]
}

fn counts(pairs: &[(&str, u32)]) -> HashMap<String, u32> {
    pairs
        .iter()
        .map(|(name, count)| ((*name).to_string(), *count))
        .collect()
}

#[test]
fn web_searches_with_different_queries_count_as_one_tool() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    let queries = [
        "\"Example Widget\" release notes autumn",
        "\"example-widget\" maintainer who built it \"Sample Org\"",
        "Sample Org \"Example Widget\" origin story 2031",
        "site:example.test \"free\" plans \"fastest\" OR benchmark",
    ];
    for (index, query) in queries.iter().enumerate() {
        send(
            &mut chat,
            opencode_web_search(&format!("search-{index}"), query),
        );
    }
    for index in 0..6 {
        send(
            &mut chat,
            finished(
                &format!("fetch-{index}"),
                &format!("https://docs.example.test/page-{index}"),
                acp::ToolKind::Fetch,
                serde_json::json!({ "url": format!("https://docs.example.test/page-{index}") }),
            ),
        );
    }
    send(
        &mut chat,
        finished(
            "shell",
            "printf ok",
            acp::ToolKind::Execute,
            serde_json::json!({ "command": "printf ok" }),
        ),
    );

    assert_eq!(
        chat.session_stats.tool_calls,
        counts(&[("Parallel Web Search", 4), ("fetch", 6), ("execute", 1)])
    );
}

#[test]
fn a_generic_tool_without_arguments_keeps_the_name_it_started_with() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    for (id, query) in [
        ("bare-1", "first synthetic topic"),
        ("bare-2", "second synthetic topic"),
    ] {
        send(
            &mut chat,
            vec![
                acp::SessionUpdate::ToolCall(
                    acp::ToolCall::new(acp::ToolCallId::new(id), "websearch")
                        .kind(acp::ToolKind::Other)
                        .status(acp::ToolCallStatus::Pending),
                ),
                update(id, running()),
                update(
                    id,
                    completed().title(format!("Parallel Web Search: {query}")),
                ),
            ],
        );
    }

    assert_eq!(chat.session_stats.tool_calls, counts(&[("websearch", 2)]));
}

#[test]
fn distinct_generic_tools_stay_separate_and_argument_text_stays_out() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    send(
        &mut chat,
        finished(
            "alpha",
            "Alpha Lookup: synthetic term",
            acp::ToolKind::Other,
            serde_json::json!({ "term": "synthetic term" }),
        ),
    );
    send(
        &mut chat,
        finished(
            "beta",
            "Beta Lookup: synthetic term",
            acp::ToolKind::Other,
            serde_json::json!({ "term": "synthetic term" }),
        ),
    );
    send(
        &mut chat,
        finished(
            "notes",
            "Gamma: notes",
            acp::ToolKind::Other,
            serde_json::json!({ "limit": 3 }),
        ),
    );
    send(
        &mut chat,
        finished(
            "autofill",
            "autofill",
            acp::ToolKind::Other,
            serde_json::json!({ "mode": "auto" }),
        ),
    );
    send(
        &mut chat,
        finished(
            "top",
            "Top 3 Results",
            acp::ToolKind::Other,
            serde_json::json!({ "limit": 3 }),
        ),
    );
    send(
        &mut chat,
        finished(
            "echo",
            "synthetic echo text",
            acp::ToolKind::Other,
            serde_json::json!({ "text": "synthetic echo text" }),
        ),
    );

    assert_eq!(
        chat.session_stats.tool_calls,
        counts(&[
            ("Alpha Lookup", 1),
            ("Beta Lookup", 1),
            ("Gamma: notes", 1),
            ("autofill", 1),
            ("Top 3 Results", 1),
            ("Other", 1),
        ])
    );
}

/// One OpenCode `task` call: the subagent type and description arrive with
/// the arguments, and the completion reports the child session's metadata.
fn opencode_task(id: &str, input: serde_json::Value) -> Vec<acp::SessionUpdate> {
    let description = input
        .get("description")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("task")
        .to_string();
    vec![
        start(id, "task", acp::ToolKind::Think),
        update(id, running().raw_input(input)),
        update(id, running().title(description.clone())),
        update(
            id,
            completed()
                .title(description)
                .raw_output(serde_json::json!({
                    "output": "synthetic child summary",
                    "metadata": {
                        "parentSessionId": "ses_parent_synthetic",
                        "sessionId": format!("ses_child_{id}"),
                        "model": { "providerID": "example-provider", "modelID": "example-model" },
                        "truncated": false
                    }
                })),
        ),
    ]
}

#[test]
fn subagents_are_listed_once_per_type_in_first_use_order() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    send(
        &mut chat,
        opencode_task(
            "task-1",
            serde_json::json!({
                "description": "Map the synthetic module",
                "prompt": "synthetic prompt one",
                "subagent_type": "explore"
            }),
        ),
    );
    send(
        &mut chat,
        opencode_task(
            "task-2",
            serde_json::json!({
                "description": "Draft the synthetic summary",
                "prompt": "synthetic prompt two",
                "subagent_type": "general"
            }),
        ),
    );
    send(
        &mut chat,
        opencode_task(
            "task-3",
            serde_json::json!({
                "description": "Map another synthetic module",
                "prompt": "synthetic prompt three",
                "subagent_type": "explore"
            }),
        ),
    );
    send(
        &mut chat,
        opencode_task(
            "task-4",
            serde_json::json!({
                "description": "A task with no declared type",
                "prompt": "synthetic prompt four"
            }),
        ),
    );

    send(
        &mut chat,
        opencode_task(
            "task-5",
            serde_json::json!({
                "description": "A task with a blank type",
                "prompt": "synthetic prompt five",
                "subagent_type": "  "
            }),
        ),
    );

    assert_eq!(
        chat.session_stats.subagents_used,
        vec!["explore", "general"]
    );
}

#[test]
fn agent_fields_nested_inside_ordinary_tool_arguments_are_not_subagents() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    send(
        &mut chat,
        finished(
            "query",
            "issues_search",
            acp::ToolKind::Other,
            serde_json::json!({
                "filter": { "agent_type": "synthetic-queue", "state": "open" },
                "rows": [{ "subagent_type": "synthetic-row" }]
            }),
        ),
    );

    assert_eq!(chat.session_stats.subagents_used, Vec::<String>::new());
    assert_eq!(
        chat.session_stats.tool_calls,
        counts(&[("issues_search", 1)])
    );
}

#[test]
fn an_argument_that_repeats_a_word_of_the_tool_name_does_not_shorten_it() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    for (id, query) in [("word-1", "Search"), ("word-2", "Web"), ("word-3", "P")] {
        send(&mut chat, opencode_web_search(id, query));
    }
    send(
        &mut chat,
        finished(
            "extract",
            "Parallel Extract: https://docs.example.test/a",
            acp::ToolKind::Other,
            serde_json::json!({ "url": "https://docs.example.test/a" }),
        ),
    );

    assert_eq!(
        chat.session_stats.tool_calls,
        counts(&[("Parallel Web Search", 3), ("Parallel Extract", 1)])
    );
}

#[test]
fn a_title_that_only_quotes_its_argument_counts_under_the_kind() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    send(
        &mut chat,
        finished(
            "quoted",
            "\"synthetic quoted text\"",
            acp::ToolKind::Other,
            serde_json::json!({ "text": "synthetic quoted text" }),
        ),
    );

    assert_eq!(chat.session_stats.tool_calls, counts(&[("Other", 1)]));
}

#[test]
fn failed_and_replayed_calls_count_under_the_same_name() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    send(
        &mut chat,
        vec![
            start("failed", "websearch", acp::ToolKind::Other),
            update(
                "failed",
                running().raw_input(serde_json::json!({ "query": "synthetic failing topic" })),
            ),
            update(
                "failed",
                acp::ToolCallUpdateFields::new()
                    .status(acp::ToolCallStatus::Failed)
                    .title("Parallel Web Search: synthetic failing topic"),
            ),
        ],
    );
    send(
        &mut chat,
        vec![acp::SessionUpdate::ToolCall(
            acp::ToolCall::new(
                acp::ToolCallId::new("replayed"),
                "Parallel Web Search: synthetic replayed topic",
            )
            .kind(acp::ToolKind::Other)
            .status(acp::ToolCallStatus::Completed)
            .raw_input(serde_json::json!({ "query": "synthetic replayed topic" })),
        )],
    );

    assert_eq!(
        chat.session_stats.tool_calls,
        counts(&[("Parallel Web Search", 2)])
    );
}

#[test]
fn a_one_word_argument_that_ends_the_tool_name_does_not_cut_it() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    for (id, title, input) in [
        (
            "w-1",
            "Weather Report",
            serde_json::json!({ "format": "Report" }),
        ),
        (
            "w-2",
            "Weather Report",
            serde_json::json!({ "format": "Report" }),
        ),
        (
            "w-3",
            "Weather Alert",
            serde_json::json!({ "level": "Alert" }),
        ),
        (
            "w-4",
            "Weather Lookup synthetic harbor town",
            serde_json::json!({ "place": "synthetic harbor town" }),
        ),
    ] {
        send(&mut chat, finished(id, title, acp::ToolKind::Other, input));
    }

    assert_eq!(
        chat.session_stats.tool_calls,
        counts(&[
            ("Weather Report", 2),
            ("Weather Alert", 1),
            ("Weather Lookup", 1)
        ])
    );
}
