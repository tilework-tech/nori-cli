use super::*;

fn render_bottom_pane(chat: &mut ChatWidget, width: u16) -> String {
    use crate::render::renderable::Renderable;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    let area = Rect::new(0, 0, width, chat.bottom_pane.desired_height(width));
    let mut buffer = Buffer::empty(area);
    chat.bottom_pane.render(area, &mut buffer);
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buffer[(x, y)].symbol().chars().next().unwrap_or(' '))
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn candidate_login_target_survives_failure_and_clears_after_success() {
    let (mut chat, _rx, _unused_rx) = make_chatwidget_manual();
    chat.config.active_agent = "claude-code".to_string();
    chat.set_login_agent_override(Some("codex".to_string()));
    chat.login_handler = Some(crate::login_handler::LoginHandler::new());

    chat.handle_login_complete(false);
    assert_eq!(
        chat.login_target_agent(),
        "codex",
        "a failed login should keep routing a retry to the candidate"
    );

    chat.login_handler = Some(crate::login_handler::LoginHandler::new());
    chat.handle_login_complete(true);
    assert_eq!(
        chat.login_target_agent(),
        "claude-code",
        "successful authentication should restore bare /login to the active agent"
    );
}

#[test]
fn deferred_startup_input_preserves_prompt_and_image_only_semantics_for_resume() {
    let (mut chat, _rx, _unused_rx) = make_cloud_chatwidget_manual();
    chat.first_prompt_text = Some("Continue onboarding".to_string());
    chat.initial_user_message = Some(UserMessage {
        text: "Continue onboarding".to_string(),
        image_paths: vec![PathBuf::from("diagram.png")],
    });

    let (prompt, images) = chat.take_initial_input();

    assert_eq!(prompt.as_deref(), Some("Continue onboarding"));
    assert_eq!(images, vec![PathBuf::from("diagram.png")]);
    assert!(chat.initial_user_message.is_none());

    chat.initial_user_message = Some(UserMessage {
        text: String::new(),
        image_paths: vec![PathBuf::from("screenshot.png")],
    });
    let (prompt, images) = chat.take_initial_input();

    assert_eq!(prompt, None);
    assert_eq!(images, vec![PathBuf::from("screenshot.png")]);

    chat.first_prompt_text = Some("Already submitted".to_string());
    let (prompt, images) = chat.take_initial_input();

    assert_eq!(prompt, None);
    assert!(images.is_empty());
    assert_eq!(chat.first_prompt_text.as_deref(), Some("Already submitted"));
}

#[test]
fn session_started_records_queued_launch_prompt_in_composer_history() {
    let (mut chat, _rx, _unused_rx) = make_chatwidget_manual();
    chat.initial_user_message = Some(UserMessage {
        text: "prompt that activated the session".to_string(),
        image_paths: Vec::new(),
    });
    let generation = chat.session_generation;

    chat.handle_session_event(generation, session_started_event("session-1"));
    let _ = chat
        .bottom_pane
        .handle_key_event(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));

    assert_eq!(
        chat.composer_text(),
        "prompt that activated the session",
        "queued launch input should remain available to shell-style history"
    );
}

#[test]
fn follow_only_attachment_keeps_messages_in_the_composer_but_allows_agent_switching() {
    use crate::render::renderable::Renderable;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    let (mut chat, mut rx, _unused_rx) = make_cloud_chatwidget_manual();
    let generation = chat.session_generation;
    chat.handle_session_event(generation, initialize_follow_only_agent_event());
    while rx.try_recv().is_ok() {}

    chat.set_composer_text("This must stay local".to_string());
    let image_path = PathBuf::from("/tmp/follow-only-draft.png");
    chat.attach_image(image_path.clone(), 32, 16, "PNG");
    chat.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    assert_eq!(
        chat.composer_text(),
        "This must stay local[follow-only-draft.png 32x16]"
    );
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok()).all(|event| !matches!(
            event,
            AppEvent::NewSession | AppEvent::StartForInput | AppEvent::HarnessAction(_)
        )),
        "follow-only input must not start or mutate an ACP session"
    );

    let area = Rect::new(0, 0, 64, chat.bottom_pane.desired_height(64));
    let mut buffer = Buffer::empty(area);
    chat.bottom_pane.render(area, &mut buffer);
    let rendered = (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buffer[(x, y)].symbol().chars().next().unwrap_or(' '))
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    insta::assert_snapshot!(rendered);
    assert_eq!(
        chat.bottom_pane.take_recent_submission_images(),
        vec![image_path],
        "follow-only input must retain draft attachments"
    );

    chat.set_composer_text("/agent".to_string());
    chat.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    assert!(chat.bottom_pane.has_active_overlay_or_popup());
}

#[test]
fn follow_only_attachment_blocks_init_prompt_submission() {
    let (mut chat, mut rx, _unused_rx) = make_cloud_chatwidget_manual();
    let generation = chat.session_generation;
    chat.handle_session_event(generation, initialize_follow_only_agent_event());
    while rx.try_recv().is_ok() {}

    chat.dispatch_command(SlashCommand::Init);

    assert!(
        std::iter::from_fn(|| rx.try_recv().ok()).all(|event| !matches!(
            event,
            AppEvent::NewSession | AppEvent::StartForInput | AppEvent::HarnessAction(_)
        )),
        "follow-only commands must not submit prompts to the ACP session"
    );
}

/// Deliver a prompt completion through the real client-event entry point.
fn deliver_completion(chat: &mut ChatWidget, failure: Option<crate::presentation::TurnFailure>) {
    chat.handle_client_event(crate::presentation::ClientEvent::PromptCompleted(
        crate::presentation::PromptCompleted {
            stop_reason: nori_protocol::acp::v1::StopReason::Cancelled,
            last_agent_message: None,
            failure,
        },
    ));
}

fn history_text(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> String {
    drain_insert_history(rx)
        .iter()
        .map(|cell| lines_to_single_string(cell))
        .collect()
}

/// Scan the app-event stream for the next loop re-fire, if any.
fn next_loop_iteration(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>,
) -> Option<(i32, i32)> {
    while let Ok(ev) = rx.try_recv() {
        if let AppEvent::LoopIteration {
            remaining, total, ..
        } = ev
        {
            return Some((remaining, total));
        }
    }
    None
}

fn drain_loop_iterations_and_history(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>,
) -> (Vec<(i32, i32)>, String) {
    let mut loop_iterations = Vec::new();
    let mut history = String::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            AppEvent::LoopIteration {
                remaining, total, ..
            } => loop_iterations.push((remaining, total)),
            AppEvent::InsertHistoryCell(cell) => {
                for line in cell.display_lines(80) {
                    for span in line.spans {
                        history.push_str(&span.content);
                    }
                    history.push('\n');
                }
            }
            _ => {}
        }
    }
    (loop_iterations, history)
}

fn deliver_prompt_failure(
    chat: &mut ChatWidget,
    request_id: nori_protocol::acp::v1::RequestId,
    kind: nori_protocol::RequestFailureKind,
    raw_error_first: bool,
) {
    let generation = chat.session_generation;
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionPhaseChanged(
            nori_protocol::SessionPhase::Prompting {
                request_id: request_id.clone(),
            },
        )),
    );
    let raw_error = nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
        request_id: request_id.clone(),
        response: Err(nori_protocol::acp::v1::Error::new(
            -32001,
            "raw ACP prompt error",
        )),
    });
    let classified_failure = nori_protocol::SessionEvent::Nori(
        nori_protocol::NoriEvent::RequestFailed(nori_protocol::RequestFailure {
            request_id: Some(request_id),
            message: "classified prompt failure".to_string(),
            kind,
            error: None,
        }),
    );
    let events = if raw_error_first {
        [raw_error, classified_failure]
    } else {
        [classified_failure, raw_error]
    };
    for event in events {
        chat.handle_session_event(generation, event);
    }
}

fn replay_message_update(
    update: nori_protocol::acp::v1::SessionUpdate,
) -> nori_protocol::SessionEvent {
    nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Notification(
        nori_protocol::acp::v1::AgentNotification::SessionNotification(
            nori_protocol::acp::v1::SessionNotification::new("session", update),
        ),
    ))
}

fn initialize_agent_event(name: &str, title: &str, version: &str) -> nori_protocol::SessionEvent {
    nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
        request_id: nori_protocol::acp::v1::RequestId::Str("initialize".to_string()),
        response: Ok(nori_protocol::acp::v1::AgentResponse::InitializeResponse(
            nori_protocol::acp::v1::InitializeResponse::new(
                nori_protocol::acp::ProtocolVersion::LATEST,
            )
            .agent_info(nori_protocol::acp::v1::Implementation::new(name, version).title(title)),
        )),
    })
}

pub(super) fn initialize_follow_only_agent_event() -> nori_protocol::SessionEvent {
    let meta = serde_json::json!({
        "nori": { "attachmentMode": "follow" }
    })
    .as_object()
    .cloned()
    .expect("follow-only metadata is an object");
    nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
        request_id: nori_protocol::acp::v1::RequestId::Str("initialize".to_string()),
        response: Ok(nori_protocol::acp::v1::AgentResponse::InitializeResponse(
            nori_protocol::acp::v1::InitializeResponse::new(
                nori_protocol::acp::ProtocolVersion::LATEST,
            )
            .meta(meta),
        )),
    })
}

fn initialize_agent_with_load_and_resume() -> nori_protocol::SessionEvent {
    let capabilities = nori_protocol::acp::v1::AgentCapabilities::new()
        .load_session(true)
        .session_capabilities(
            nori_protocol::acp::v1::SessionCapabilities::new()
                .resume(nori_protocol::acp::v1::SessionResumeCapabilities::new()),
        );
    nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
        request_id: nori_protocol::acp::v1::RequestId::Str("initialize".to_string()),
        response: Ok(nori_protocol::acp::v1::AgentResponse::InitializeResponse(
            nori_protocol::acp::v1::InitializeResponse::new(
                nori_protocol::acp::ProtocolVersion::LATEST,
            )
            .agent_capabilities(capabilities),
        )),
    })
}

fn session_started_event(acp_session_id: &str) -> nori_protocol::SessionEvent {
    nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionStarted(
        nori_protocol::SessionStarted {
            transcript_id: None,
            acp_session_id: nori_protocol::acp::v1::SessionId::new(acp_session_id),
            cwd: std::path::PathBuf::from("/workspace"),
            transcript_path: None,
            history_log_id: 0,
            history_entry_count: 0,
            config_options: Vec::new(),
        },
    ))
}

#[test]
fn cloud_identity_survives_load_session_capability() {
    let (mut chat, _rx, _op_rx) = make_cloud_chatwidget_manual();
    let generation = chat.session_generation;

    chat.handle_session_event(generation, initialize_agent_with_load_and_resume());
    chat.handle_session_event(generation, session_started_event("cloud-session"));

    let identity = chat
        .cloud_session_identity()
        .expect("cloud launch should retain the ACP session identity");
    assert_eq!(identity.id, "cloud-session");
}

#[test]
fn local_mode_does_not_become_cloud_from_capabilities() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;

    chat.handle_session_event(generation, initialize_agent_with_load_and_resume());
    chat.handle_session_event(generation, session_started_event("local-session"));

    assert!(chat.cloud_session_identity().is_none());
    assert!(
        chat.ensure_builtin_command_enabled(crate::slash_command::SlashCommand::Browse),
        "agent capabilities must not disable local commands"
    );
}

#[test]
fn cloud_mode_disables_local_commands_when_load_session_is_supported() {
    let (mut chat, mut rx, _op_rx) = make_cloud_chatwidget_manual();
    let generation = chat.session_generation;

    chat.handle_session_event(generation, initialize_agent_with_load_and_resume());

    assert!(
        !chat.ensure_builtin_command_enabled(crate::slash_command::SlashCommand::Browse),
        "cloud launch origin must disable local-only commands"
    );
    let rendered = history_text(&mut rx);
    assert!(
        rendered
            .contains("/browse runs on the local machine and is unavailable in cloud sessions."),
        "the command error should explain the cloud boundary"
    );
    insta::assert_snapshot!("cloud_local_command_error_with_load_session", rendered);
}

#[test]
fn enter_on_a_greyed_menu_row_explains_why_the_command_cannot_run() {
    let (mut chat, mut rx, _op_rx) = make_cloud_chatwidget_manual();
    let generation = chat.session_generation;
    chat.handle_session_event(generation, initialize_agent_with_load_and_resume());
    chat.handle_session_event(generation, session_started_event("cloud-session"));
    let _ = history_text(&mut rx);

    type_text(&mut chat, "/brows");
    chat.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    let rendered = history_text(&mut rx);
    assert!(
        rendered.contains("/browse is unavailable.")
            && rendered.contains("unavailable in cloud sessions"),
        "{rendered}"
    );
}

#[test]
fn cloud_quit_remains_a_detach_when_load_session_is_supported() {
    let (mut chat, mut rx, _op_rx) = make_cloud_chatwidget_manual();
    let generation = chat.session_generation;

    chat.handle_session_event(generation, initialize_agent_with_load_and_resume());
    chat.handle_session_event(generation, session_started_event("cloud-session"));
    let _ = history_text(&mut rx);
    chat.begin_exit();

    let rendered = history_text(&mut rx);
    assert!(
        rendered.contains("This session keeps running in the cloud."),
        "quitting cloud mode should explain that it detaches"
    );
    insta::assert_snapshot!("cloud_quit_detach_feedback_with_load_session", rendered);
}

#[test]
fn cloud_picker_exit_does_not_claim_an_unattached_session_keeps_running() {
    let (mut chat, mut rx, _op_rx) = make_cloud_chatwidget_manual();

    chat.begin_exit();

    assert!(
        !history_text(&mut rx).contains("This session keeps running in the cloud."),
        "cloud launch origin alone does not mean a session was attached"
    );
}

fn session_info_update(
    update: nori_protocol::acp::v1::SessionInfoUpdate,
) -> nori_protocol::SessionEvent {
    replay_message_update(nori_protocol::acp::v1::SessionUpdate::SessionInfoUpdate(
        update,
    ))
}

#[test]
fn session_info_updates_render_known_codex_fields() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let meta = serde_json::json!({
        "codex": {
            "threadStatus": {
                "type": "active",
                "activeFlags": ["waitingOnApproval"]
            },
            "goal": {
                "objective": "Ship metadata visibility",
                "status": "active",
                "tokenBudget": 20000,
                "timeUsedSeconds": 42,
                "createdAt": 1784977200,
                "controlMethod": "_codex/session/goal_control"
            },
            "error": {
                "message": "temporary overload",
                "turnId": "turn-7",
                "willRetry": true
            },
            "archived": false,
            "closed": false
        }
    })
    .as_object()
    .expect("metadata object")
    .clone();

    chat.handle_session_event(
        generation,
        initialize_agent_event("codex-acp", "Codex ACP", "1.1.4"),
    );
    chat.handle_session_event(
        generation,
        session_info_update(
            nori_protocol::acp::v1::SessionInfoUpdate::new()
                .title("Metadata work")
                .updated_at("2026-07-25T12:00:00Z")
                .meta(meta),
        ),
    );

    let rendered = history_text(&mut rx);
    for expected in [
        "Codex ACP 1.1.4 session updated",
        "title=Metadata work",
        "updated_at=2026-07-25T12:00:00Z",
        "status=active",
        "waiting=approval",
        "goal.objective=Ship metadata visibility",
        "goal.status=active",
        "goal.token_budget=20,000",
        "goal.time_used=42s",
        "error.message=temporary overload",
        "error.turn_id=turn-7",
        "error.will_retry=true",
        "archived=false",
        "closed=false",
    ] {
        assert!(
            rendered.contains(expected),
            "expected {expected:?} in session-info history:\n{rendered}"
        );
    }
    insta::assert_snapshot!("session_info_update_rich_history", rendered);
}

#[test]
fn stable_builds_drop_the_metadata_cell_but_keep_the_session_title() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    chat.session_info_detail = crate::nori::session_info::SessionInfoDetail::ErrorsOnly;
    let meta = serde_json::json!({"codex": {"threadStatus": {"type": "idle"}}})
        .as_object()
        .expect("metadata object")
        .clone();

    chat.handle_session_event(
        generation,
        initialize_agent_event("codex-acp", "Codex ACP", "1.1.4"),
    );
    chat.handle_session_event(
        generation,
        session_info_update(
            nori_protocol::acp::v1::SessionInfoUpdate::new()
                .title("Metadata work")
                .updated_at("2026-07-25T12:00:00Z")
                .meta(meta),
        ),
    );

    assert_eq!(history_text(&mut rx), String::new());
    assert_eq!(
        chat.bottom_pane.status_footer_values().session_title,
        Some("Metadata work".to_string())
    );
}

#[test]
fn stable_builds_still_report_agent_errors() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    chat.session_info_detail = crate::nori::session_info::SessionInfoDetail::ErrorsOnly;
    let meta = serde_json::json!({
        "codex": {
            "threadStatus": {"type": "systemError"},
            "error": {"message": "temporary overload", "willRetry": true}
        }
    })
    .as_object()
    .expect("metadata object")
    .clone();

    chat.handle_session_event(
        generation,
        initialize_agent_event("codex-acp", "Codex ACP", "1.1.4"),
    );
    chat.handle_session_event(
        generation,
        session_info_update(nori_protocol::acp::v1::SessionInfoUpdate::new().meta(meta)),
    );

    insta::assert_snapshot!(history_text(&mut rx), @r"
    • Codex ACP 1.1.4 session updated:
      error.message=temporary overload, error.will_retry=true
    ");
}

#[test]
fn session_titles_are_bounded_and_stripped_of_control_characters() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;

    chat.handle_session_event(
        generation,
        session_info_update(
            nori_protocol::acp::v1::SessionInfoUpdate::new()
                .title("Fix the login flake\nin the auth integration test suite before release"),
        ),
    );

    assert_eq!(
        chat.bottom_pane.status_footer_values().session_title,
        Some("Fix the login flake in the auth integration test…".to_string())
    );
}

#[test]
fn nori_connection_status_updates_render_clear_messages() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;

    for status in ["reconnecting", "connected"] {
        let meta = serde_json::json!({
            "nori": {
                "connection": {
                    "status": status
                }
            }
        })
        .as_object()
        .expect("metadata object")
        .clone();
        chat.handle_session_event(
            generation,
            session_info_update(nori_protocol::acp::v1::SessionInfoUpdate::new().meta(meta)),
        );
    }

    let rendered = history_text(&mut rx);
    insta::assert_snapshot!(rendered, @r"
• Cloud connection lost. Reconnecting…

• Cloud connection restored.
");
}

#[test]
fn nori_connection_status_with_other_metadata_uses_standard_rendering() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let meta = serde_json::json!({
        "nori": {
            "connection": {
                "status": "reconnecting"
            }
        },
        "vendor": {
            "field": true
        }
    })
    .as_object()
    .expect("metadata object")
    .clone();

    chat.handle_session_event(
        generation,
        session_info_update(nori_protocol::acp::v1::SessionInfoUpdate::new().meta(meta)),
    );

    let rendered = history_text(&mut rx);
    assert!(
        rendered.contains("nori.connection.status=<string>"),
        "{rendered}"
    );
    assert!(rendered.contains("vendor.field=<boolean>"), "{rendered}");
    assert!(
        !rendered.contains("Cloud connection lost. Reconnecting…"),
        "{rendered}"
    );
}

#[test]
fn unknown_session_info_fields_render_types_without_values_in_stable_order() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let meta = serde_json::json!({
        "codex": {
            "futureField": "must-not-leak"
        },
        "vendor": {
            "empty": {},
            "flag": true,
            "items": ["also-private"],
            "nothing": null,
            "payload": {
                "count": 7
            },
            "secret": "also-must-not-leak"
        }
    })
    .as_object()
    .expect("metadata object")
    .clone();

    chat.handle_session_event(
        generation,
        initialize_agent_event("codex-acp", "Codex ACP", "1.1.4"),
    );
    chat.handle_session_event(
        generation,
        session_info_update(nori_protocol::acp::v1::SessionInfoUpdate::new().meta(meta)),
    );

    let rendered = history_text(&mut rx);
    let expected = [
        "codex.futureField=<string>",
        "vendor.empty=<object>",
        "vendor.flag=<boolean>",
        "vendor.items=<array>",
        "vendor.nothing=<null>",
        "vendor.payload.count=<number>",
        "vendor.secret=<string>",
    ];
    let positions = expected
        .iter()
        .map(|field| {
            rendered
                .find(field)
                .unwrap_or_else(|| panic!("expected {field:?} in:\n{rendered}"))
        })
        .collect::<Vec<_>>();
    assert!(
        positions.windows(2).all(|window| window[0] < window[1]),
        "unknown paths should be sorted:\n{rendered}"
    );
    for private_value in ["must-not-leak", "also-private", "also-must-not-leak"] {
        assert!(!rendered.contains(private_value), "{rendered}");
    }
}

#[test]
fn codex_metadata_from_a_custom_agent_uses_the_unknown_fallback() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let meta = serde_json::json!({
        "codex": {
            "threadStatus": {
                "type": "active",
                "activeFlags": ["waitingOnApproval"]
            }
        }
    })
    .as_object()
    .expect("metadata object")
    .clone();

    chat.handle_session_event(
        generation,
        initialize_agent_event("custom-agent", "Custom Agent", "2.0.0"),
    );
    chat.handle_session_event(
        generation,
        session_info_update(nori_protocol::acp::v1::SessionInfoUpdate::new().meta(meta)),
    );

    let rendered = history_text(&mut rx);
    assert!(
        rendered.contains("codex.threadStatus.activeFlags=<array>"),
        "{rendered}"
    );
    assert!(
        rendered.contains("codex.threadStatus.type=<string>"),
        "{rendered}"
    );
    assert!(!rendered.contains("status=active"), "{rendered}");
    assert!(!rendered.contains("waiting=approval"), "{rendered}");
}

#[test]
fn malformed_known_codex_fields_use_the_unknown_fallback() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let excessive_flags = vec!["waitingOnApproval"; 100];
    let meta = serde_json::json!({
        "codex": {
            "threadStatus": {
                "type": {"unexpected": "must-not-leak"},
                "activeFlags": excessive_flags
            },
            "archived": "must-not-leak"
        }
    })
    .as_object()
    .expect("metadata object")
    .clone();

    chat.handle_session_event(
        generation,
        initialize_agent_event("codex-acp", "Codex ACP", "1.1.4"),
    );
    chat.handle_session_event(
        generation,
        session_info_update(nori_protocol::acp::v1::SessionInfoUpdate::new().meta(meta)),
    );

    let rendered = history_text(&mut rx);
    for expected in [
        "codex.archived=<string>",
        "codex.threadStatus.activeFlags=<array>",
        "codex.threadStatus.type.unexpected=<string>",
    ] {
        assert!(rendered.contains(expected), "{rendered}");
    }
    assert!(!rendered.contains("must-not-leak"), "{rendered}");
}

#[test]
fn session_info_headers_sanitize_and_bound_agent_identity() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let oversized_version = "v".repeat(500);
    let oversized_name = "n".repeat(100_000);
    let meta = serde_json::json!({"vendor": {"field": true}})
        .as_object()
        .expect("metadata object")
        .clone();

    chat.handle_session_event(
        generation,
        initialize_agent_event(
            &oversized_name,
            "Unsafe\nAgent\u{1b}[31m",
            &oversized_version,
        ),
    );
    chat.handle_session_event(
        generation,
        session_info_update(
            nori_protocol::acp::v1::SessionInfoUpdate::new()
                .title("Safe field")
                .meta(meta),
        ),
    );

    let rendered = history_text(&mut rx);
    assert!(!rendered.contains('\u{1b}'), "{rendered:?}");
    assert_eq!(
        rendered.lines().count(),
        2,
        "agent identity must not inject history lines: {rendered:?}"
    );
    assert!(
        rendered.lines().all(|line| line.chars().count() <= 240),
        "agent identity must be bounded: {rendered:?}"
    );
}

#[test]
fn deeply_nested_unknown_metadata_stops_at_a_bounded_path() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let mut nested = serde_json::json!("private-value");
    for depth in (0..40).rev() {
        nested = serde_json::json!({format!("level{depth}"): nested});
    }
    let meta = serde_json::json!({"vendor": nested})
        .as_object()
        .expect("metadata object")
        .clone();

    chat.handle_session_event(
        generation,
        initialize_agent_event("custom-agent", "Custom Agent", "2.0.0"),
    );
    chat.handle_session_event(
        generation,
        session_info_update(nori_protocol::acp::v1::SessionInfoUpdate::new().meta(meta)),
    );

    let rendered = history_text(&mut rx);
    assert!(rendered.contains("=<object>"), "{rendered}");
    assert!(!rendered.contains("level39=<string>"), "{rendered}");
    assert!(!rendered.contains("private-value"), "{rendered}");
}

#[test]
fn replayed_session_info_updates_identify_the_replay_source() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    chat.handle_session_event(
        generation,
        initialize_agent_event("claude-agent-acp", "Claude Agent ACP", "0.62.0"),
    );
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::ReplayStarted(
            nori_protocol::ReplayStarted {
                source: nori_protocol::ReplaySource::Agent,
            },
        )),
    );
    chat.handle_session_event(
        generation,
        session_info_update(
            nori_protocol::acp::v1::SessionInfoUpdate::new().title("Recovered title"),
        ),
    );
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::ReplayFinished),
    );

    let replayed = history_text(&mut rx);
    assert!(
        replayed.contains("Claude Agent ACP 0.62.0 session updated (agent replay)"),
        "{replayed}"
    );
    assert!(replayed.contains("title=Recovered title"), "{replayed}");

    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::ReplayStarted(
            nori_protocol::ReplayStarted {
                source: nori_protocol::ReplaySource::Transcript,
            },
        )),
    );
    chat.handle_session_event(
        generation,
        session_info_update(
            nori_protocol::acp::v1::SessionInfoUpdate::new().title("Transcript title"),
        ),
    );
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::ReplayFinished),
    );
    let transcript_replay = history_text(&mut rx);
    assert!(
        transcript_replay.contains("Claude Agent ACP 0.62.0 session updated (transcript replay)"),
        "{transcript_replay}"
    );

    chat.handle_session_event(
        generation,
        session_info_update(nori_protocol::acp::v1::SessionInfoUpdate::new().title("Live title")),
    );
    let live = history_text(&mut rx);
    assert!(
        live.contains("Claude Agent ACP 0.62.0 session updated"),
        "{live}"
    );
    assert!(!live.contains("(agent replay)"), "{live}");
    assert!(!live.contains("(transcript replay)"), "{live}");
}

fn replay_text_chunk(
    stream: crate::presentation::MessageStream,
    message_id: &str,
    text: &str,
) -> nori_protocol::SessionEvent {
    let chunk = nori_protocol::acp::v1::ContentChunk::new(
        nori_protocol::acp::v1::ContentBlock::Text(nori_protocol::acp::v1::TextContent::new(text)),
    )
    .message_id(message_id);
    let update = match stream {
        crate::presentation::MessageStream::User => {
            nori_protocol::acp::v1::SessionUpdate::UserMessageChunk(chunk)
        }
        crate::presentation::MessageStream::Answer => {
            nori_protocol::acp::v1::SessionUpdate::AgentMessageChunk(chunk)
        }
        crate::presentation::MessageStream::Reasoning => {
            nori_protocol::acp::v1::SessionUpdate::AgentThoughtChunk(chunk)
        }
    };
    replay_message_update(update)
}

fn nori_status_update(status: &str) -> nori_protocol::SessionEvent {
    let mut meta = serde_json::Map::new();
    meta.insert("nori".to_string(), serde_json::json!({ "status": status }));
    replay_message_update(nori_protocol::acp::v1::SessionUpdate::SessionInfoUpdate(
        nori_protocol::acp::v1::SessionInfoUpdate::new().meta(meta),
    ))
}

#[test]
fn proactive_turn_status_bounds_unowned_output_and_owned_prompt_broadcast_renders_once() {
    let (mut observer, mut observer_rx, _op_rx) = make_chatwidget_manual();
    let observer_generation = observer.session_generation;
    observer.handle_session_event(observer_generation, nori_status_update("working"));
    observer.handle_session_event(
        observer_generation,
        replay_text_chunk(
            crate::presentation::MessageStream::User,
            "proactive-user",
            "what's the status here so far?",
        ),
    );
    observer.handle_session_event(
        observer_generation,
        replay_text_chunk(
            crate::presentation::MessageStream::Answer,
            "proactive-answer",
            "No implementation work has started.",
        ),
    );
    observer.handle_session_event(observer_generation, nori_status_update("idle"));

    let observer_history = drain_insert_history(&mut observer_rx)
        .into_iter()
        .map(|lines| lines_to_single_string(&lines))
        .collect::<String>();
    insta::assert_snapshot!(observer_history, @"
    〉what's the status here so far?


    • No implementation work has started.
    ");

    let (mut initiator, mut initiator_rx, _op_rx) = make_chatwidget_manual();
    let initiator_generation = initiator.session_generation;
    initiator.handle_session_event(
        initiator_generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionPhaseChanged(
            nori_protocol::SessionPhase::Prompting {
                request_id: nori_protocol::acp::v1::RequestId::Str("local-prompt".to_string()),
            },
        )),
    );
    initiator.handle_session_event(
        initiator_generation,
        replay_text_chunk(
            crate::presentation::MessageStream::User,
            "local-user",
            "render this ",
        ),
    );
    initiator.handle_session_event(
        initiator_generation,
        replay_text_chunk(
            crate::presentation::MessageStream::User,
            "local-user",
            "prompt once",
        ),
    );
    initiator.handle_session_event(
        initiator_generation,
        replay_text_chunk(
            crate::presentation::MessageStream::Answer,
            "local-answer",
            "Working on it.",
        ),
    );

    let initiator_history = drain_insert_history(&mut initiator_rx)
        .into_iter()
        .map(|lines| lines_to_single_string(&lines))
        .collect::<String>();
    insta::assert_snapshot!(initiator_history, @r"
〉render this prompt once
");
}

#[tokio::test]
async fn local_submission_waits_for_the_harness_prompt_broadcast() {
    let session = start_mock_session().await;
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.harness_handle = Some(session.handle.clone());

    chat.submit_user_message_text("render from fan-out".to_string());

    assert!(
        drain_insert_history(&mut rx).is_empty(),
        "submitting frontend must not insert its own prompt"
    );

    session.handle.shutdown().await.expect("shutdown session");
}

#[test]
fn proactive_turn_does_not_enable_owned_request_controls() {
    let (mut cancel_chat, mut cancel_rx, _op_rx) = make_chatwidget_manual();
    let cancel_generation = cancel_chat.session_generation;

    cancel_chat.handle_session_event(cancel_generation, nori_status_update("working"));
    cancel_chat.on_ctrl_c();

    let cancel_actions = std::iter::from_fn(|| cancel_rx.try_recv().ok())
        .filter_map(|event| match event {
            AppEvent::HarnessAction(action) => Some(action),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        !cancel_actions
            .iter()
            .any(|action| matches!(action, crate::app_event::HarnessAction::Cancel)),
        "{cancel_actions:#?}"
    );

    let (mut command_chat, mut command_rx, _op_rx) = make_chatwidget_manual();
    let command_generation = command_chat.session_generation;
    command_chat.handle_session_event(command_generation, nori_status_update("working"));
    command_chat.dispatch_command(SlashCommand::New);

    assert!(
        std::iter::from_fn(|| command_rx.try_recv().ok())
            .any(|event| matches!(event, AppEvent::NewSession))
    );
}

#[test]
fn owned_prompt_start_separates_statusless_proactive_output() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let request_id = nori_protocol::acp::v1::RequestId::Str("local-prompt".to_string());

    chat.handle_session_event(
        generation,
        replay_text_chunk(
            crate::presentation::MessageStream::Answer,
            "proactive-answer",
            "Agent-initiated update.",
        ),
    );
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionPhaseChanged(
            nori_protocol::SessionPhase::Prompting {
                request_id: request_id.clone(),
            },
        )),
    );
    chat.handle_session_event(
        generation,
        replay_text_chunk(
            crate::presentation::MessageStream::Answer,
            "owned-answer",
            "Owned response.",
        ),
    );
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
            request_id,
            response: Ok(nori_protocol::acp::v1::AgentResponse::PromptResponse(
                nori_protocol::acp::v1::PromptResponse::new(
                    nori_protocol::acp::v1::StopReason::EndTurn,
                ),
            )),
        }),
    );

    let answers = drain_insert_history(&mut rx)
        .into_iter()
        .map(|lines| lines_to_single_string(&lines))
        .filter(|cell| cell.contains("Agent-initiated update.") || cell.contains("Owned response."))
        .collect::<Vec<_>>();
    assert_eq!(answers.len(), 2, "{answers:#?}");
    assert!(answers[0].contains("Agent-initiated update."));
    assert!(answers[1].contains("Owned response."));
}

#[test]
fn replayed_turns_render_as_separate_ordered_history() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;

    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::ReplayStarted(
            nori_protocol::ReplayStarted {
                source: nori_protocol::ReplaySource::Agent,
            },
        )),
    );
    for event in [
        replay_text_chunk(
            crate::presentation::MessageStream::User,
            "user-1",
            "First question",
        ),
        replay_text_chunk(
            crate::presentation::MessageStream::Answer,
            "answer-1",
            "First ",
        ),
        replay_text_chunk(
            crate::presentation::MessageStream::Answer,
            "answer-1",
            "answer",
        ),
        replay_text_chunk(
            crate::presentation::MessageStream::User,
            "user-2",
            "Second question",
        ),
        replay_text_chunk(
            crate::presentation::MessageStream::Answer,
            "answer-2",
            "Second answer",
        ),
    ] {
        chat.handle_session_event(generation, event);
    }
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::ReplayFinished),
    );

    let expected = [
        "First question",
        "First answer",
        "Second question",
        "Second answer",
    ];
    let rendered = drain_insert_history(&mut rx)
        .into_iter()
        .map(|lines| lines_to_single_string(&lines))
        .collect::<Vec<_>>();
    let message_cells = rendered
        .iter()
        .filter(|cell| expected.iter().any(|message| cell.contains(message)))
        .collect::<Vec<_>>();

    assert_eq!(message_cells.len(), expected.len(), "{rendered:#?}");
    for (index, expected_message) in expected.iter().enumerate() {
        assert!(
            message_cells[index].contains(expected_message),
            "{rendered:#?}"
        );
        for other_message in expected
            .iter()
            .filter(|message| message != &expected_message)
        {
            assert!(
                !message_cells[index].contains(other_message),
                "{rendered:#?}"
            );
        }
        assert_eq!(
            rendered
                .iter()
                .map(|cell| cell.matches(expected_message).count())
                .sum::<usize>(),
            1
        );
    }
    insta::assert_snapshot!(message_cells.into_iter().cloned().collect::<String>(), @"
    〉First question


    • First answer


    〉Second question


    • Second answer
    ");
}

#[test]
fn stale_session_events_do_not_reach_the_current_widget() {
    let (old_chat, _old_rx, _old_op_rx) = make_chatwidget_manual();
    let stale_generation = old_chat.session_generation;
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let current_generation = chat.session_generation;

    chat.handle_session_event(
        stale_generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::Notice(
            nori_protocol::Notice {
                message: "stale session output".to_string(),
            },
        )),
    );
    chat.handle_session_event(
        current_generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::Notice(
            nori_protocol::Notice {
                message: "current session output".to_string(),
            },
        )),
    );

    let rendered = history_text(&mut rx);
    assert!(!rendered.contains("stale session output"), "{rendered}");
    assert!(rendered.contains("current session output"), "{rendered}");

    chat.handle_session_event(
        stale_generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionEnded(
            nori_protocol::SessionEnded {
                reason: nori_protocol::SessionEndReason::Shutdown,
                message: None,
            },
        )),
    );

    let stale_terminal_events = std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>();
    assert!(
        stale_terminal_events
            .iter()
            .all(|event| !matches!(event, AppEvent::ExitRequest)),
        "a stale shutdown must not exit the replacement session: {stale_terminal_events:#?}"
    );

    chat.handle_session_event(
        current_generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionEnded(
            nori_protocol::SessionEnded {
                reason: nori_protocol::SessionEndReason::Shutdown,
                message: None,
            },
        )),
    );
    let current_terminal_events = std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>();
    assert_eq!(
        current_terminal_events
            .iter()
            .filter(|event| matches!(event, AppEvent::ExitRequest))
            .count(),
        1,
        "the current shutdown must still exit: {current_terminal_events:#?}"
    );
}

#[tokio::test]
async fn session_shutdown_reaches_the_live_session_before_it_reports_a_conversation_id() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    let temp = tempfile::tempdir().expect("create session directory");
    let config = nori_config::NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = chat
        .session_manager
        .as_ref()
        .expect("test widgets have a session manager")
        .start(nori_harness::session_manager::StartSession {
            agent: nori_harness::session_manager::SessionAgent::Prepare(
                nori_harness::runtime::AgentPrepareSpec {
                    config: std::sync::Arc::new(config),
                    cli_version: "tui-test".to_string(),
                    session_context: None,
                    initial_context: None,
                },
            ),
            start: nori_harness::runtime::SessionStart::New,
            parent: None,
            source: nori_harness::session_manager::SessionSource::User,
        })
        .expect("start mock session");
    assert_eq!(chat.conversation_id(), None);
    chat.managed_conversation_id = Some(session.conversation_id);

    chat.shutdown_harness_session();

    let ended = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let Some(nori_protocol::SessionEvent::Nori(
                nori_protocol::NoriEvent::SessionEnded(ended),
            )) = session.events.recv().await.map(|envelope| envelope.event)
            {
                break ended;
            }
        }
    })
    .await
    .expect("shutdown should reach the live harness session");
    assert_eq!(ended.reason, nori_protocol::SessionEndReason::Shutdown);
}

#[tokio::test]
async fn a_session_on_an_agent_prepared_for_a_fork_is_registered_as_a_fork_of_its_parent() {
    let (chat, _rx, _op_rx) = make_chatwidget_manual();
    let temp = tempfile::tempdir().expect("create session directory");
    let spec = || nori_harness::runtime::AgentPrepareSpec {
        config: std::sync::Arc::new(nori_config::NoriConfig {
            active_agent: "mock-model".to_string(),
            cwd: temp.path().to_path_buf(),
            nori_home: temp.path().to_path_buf(),
            ..Default::default()
        }),
        cli_version: "tui-test".to_string(),
        session_context: None,
        initial_context: Some("earlier conversation".to_string()),
    };
    let parent = chat
        .session_manager
        .as_ref()
        .expect("test widgets have a session manager")
        .start(nori_harness::session_manager::StartSession {
            agent: nori_harness::session_manager::SessionAgent::Prepare(spec()),
            start: nori_harness::runtime::SessionStart::New,
            parent: None,
            source: nori_harness::session_manager::SessionSource::User,
        })
        .expect("start parent session");
    let agent = nori_harness::runtime::prepare_agent(spec())
        .await
        .expect("prepare fork agent")
        .with_fork_parent(parent.conversation_id);

    let fork = crate::chatwidget::agent::launch_prepared_agent(
        chat.session_manager.as_ref(),
        agent,
        nori_harness::runtime::SessionStart::New,
        chat.app_event_tx.clone(),
        crate::chatwidget::agent::next_session_generation(),
        None,
    );

    let record = fork
        .conversation_id
        .and_then(|id| {
            chat.session_manager
                .as_ref()
                .expect("test widgets have a session manager")
                .get(&id)
        })
        .map(|record| (record.parent, record.source));
    assert_eq!(
        record,
        Some((
            Some(parent.conversation_id),
            nori_harness::session_manager::SessionSource::Fork,
        ))
    );
    chat.session_manager
        .as_ref()
        .expect("test widgets have a session manager")
        .shutdown(std::time::Duration::ZERO)
        .await;
}

/// A transient (retryable) turn failure must leave the loop armed: the next
/// iteration fires when the turn completes.
#[test]
fn loop_survives_retryable_failure() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.first_prompt_text = Some("hi".to_string());
    chat.loop_remaining = Some(5);
    chat.loop_total = Some(10);

    deliver_completion(&mut chat, Some(crate::presentation::TurnFailure::Retryable));

    assert_eq!(next_loop_iteration(&mut rx), Some((4, 10)));
}

/// A fatal turn failure disarms the loop before it can re-fire.
#[test]
fn loop_stops_on_fatal_failure() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.first_prompt_text = Some("hi".to_string());
    chat.loop_remaining = Some(5);
    chat.loop_total = Some(10);

    deliver_completion(&mut chat, Some(crate::presentation::TurnFailure::Fatal));

    assert_eq!(chat.loop_remaining, None);
    assert_eq!(next_loop_iteration(&mut rx), None);
}

#[test]
fn raw_retryable_prompt_error_completes_and_retries_the_loop_once() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.first_prompt_text = Some("hi".to_string());
    chat.loop_remaining = Some(5);
    chat.loop_total = Some(10);

    deliver_prompt_failure(
        &mut chat,
        nori_protocol::acp::v1::RequestId::Str("prompt-retryable".to_string()),
        nori_protocol::RequestFailureKind::Retryable,
        true,
    );

    let (loop_iterations, rendered) = drain_loop_iterations_and_history(&mut rx);
    assert_eq!(loop_iterations, vec![(4, 10)]);
    assert!(rendered.contains("classified prompt failure"), "{rendered}");
    assert!(!rendered.contains("raw ACP prompt error"), "{rendered}");
}

#[test]
fn raw_fatal_prompt_error_completes_and_disarms_the_loop() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.first_prompt_text = Some("hi".to_string());
    chat.loop_remaining = Some(5);
    chat.loop_total = Some(10);

    deliver_prompt_failure(
        &mut chat,
        nori_protocol::acp::v1::RequestId::Str("prompt-fatal".to_string()),
        nori_protocol::RequestFailureKind::Fatal,
        false,
    );

    let (loop_iterations, rendered) = drain_loop_iterations_and_history(&mut rx);
    assert_eq!(chat.loop_remaining, None);
    assert!(loop_iterations.is_empty(), "{loop_iterations:?}");
    assert!(rendered.contains("classified prompt failure"), "{rendered}");
    assert!(!rendered.contains("raw ACP prompt error"), "{rendered}");
}

#[test]
fn failed_prompt_keeps_the_streamed_setup_instruction_before_the_error() {
    use nori_protocol::NoriEvent;
    use nori_protocol::SessionEvent;

    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let request_id = nori_protocol::acp::v1::RequestId::Str("first-prompt".into());
    for event in [
        SessionEvent::Nori(NoriEvent::SessionPhaseChanged(
            nori_protocol::SessionPhase::Prompting {
                request_id: request_id.clone(),
            },
        )),
        replay_text_chunk(
            crate::presentation::MessageStream::Answer,
            "setup",
            "Run `hermes model` to choose a provider.",
        ),
        SessionEvent::Nori(NoriEvent::RequestFailed(nori_protocol::RequestFailure {
            request_id: Some(request_id),
            message: "ACP prompt failed: Internal error".into(),
            kind: nori_protocol::RequestFailureKind::Fatal,
            error: None,
        })),
    ] {
        chat.handle_session_event(chat.session_generation, event);
    }

    let history = history_text(&mut rx);
    assert!(history.contains("hermes model"), "{history}");
    insta::assert_snapshot!("streamed_setup_before_prompt_error", history);
}

#[test]
fn delayed_raw_errors_from_multiple_failed_prompts_are_not_rendered() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let request_ids = [
        nori_protocol::acp::v1::RequestId::Str("prompt-a".to_string()),
        nori_protocol::acp::v1::RequestId::Str("prompt-b".to_string()),
    ];

    for (index, request_id) in request_ids.iter().cloned().enumerate() {
        chat.handle_session_event(
            generation,
            nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionPhaseChanged(
                nori_protocol::SessionPhase::Prompting {
                    request_id: request_id.clone(),
                },
            )),
        );
        chat.handle_session_event(
            generation,
            nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::RequestFailed(
                nori_protocol::RequestFailure {
                    request_id: Some(request_id),
                    message: format!("classified failure {index}"),
                    kind: nori_protocol::RequestFailureKind::Fatal,
                    error: None,
                },
            )),
        );
    }

    for (index, request_id) in request_ids.into_iter().enumerate() {
        chat.handle_session_event(
            generation,
            nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
                request_id,
                response: Err(nori_protocol::acp::v1::Error::new(
                    -32001,
                    format!("delayed raw error {index}"),
                )),
            }),
        );
    }

    let rendered = history_text(&mut rx);
    assert!(rendered.contains("classified failure 0"), "{rendered}");
    assert!(rendered.contains("classified failure 1"), "{rendered}");
    assert!(!rendered.contains("delayed raw error"), "{rendered}");
}

#[test]
fn unrelated_request_failure_does_not_complete_the_active_prompt() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.first_prompt_text = Some("hi".to_string());
    chat.loop_remaining = Some(5);
    chat.loop_total = Some(10);
    let generation = chat.session_generation;
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionPhaseChanged(
            nori_protocol::SessionPhase::Prompting {
                request_id: nori_protocol::acp::v1::RequestId::Str("active-prompt".to_string()),
            },
        )),
    );
    assert!(chat.bottom_pane.is_task_running());

    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::RequestFailed(
            nori_protocol::RequestFailure {
                request_id: Some(nori_protocol::acp::v1::RequestId::Str(
                    "unrelated-request".to_string(),
                )),
                message: "unrelated failure".to_string(),
                kind: nori_protocol::RequestFailureKind::Fatal,
                error: None,
            },
        )),
    );

    assert!(chat.bottom_pane.is_task_running());
    assert_eq!(chat.loop_remaining, Some(5));
    assert_eq!(next_loop_iteration(&mut rx), None);
}

#[test]
fn startup_request_failure_stops_the_connecting_indicator() {
    let (mut chat, mut rx, _op_rx) = make_cloud_chatwidget_manual();
    let generation = chat.session_generation;
    chat.set_composer_text("draft while connecting".to_string());
    chat.show_connecting_status("Nori Cloud");
    assert!(chat.bottom_pane.status_indicator_visible());
    insta::assert_snapshot!(
        "cloud_connecting_bottom_pane",
        render_bottom_pane(&mut chat, 80)
    );
    insta::assert_snapshot!("cloud_connecting_history", history_text(&mut rx));

    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::RequestFailed(
            nori_protocol::RequestFailure {
                request_id: None,
                message: "Connection timed out. The agent did not respond.".to_string(),
                kind: nori_protocol::RequestFailureKind::Retryable,
                error: None,
            },
        )),
    );

    assert!(!chat.bottom_pane.status_indicator_visible());
    insta::assert_snapshot!(
        "cloud_connection_failure_bottom_pane",
        render_bottom_pane(&mut chat, 80)
    );
    insta::assert_snapshot!("cloud_connection_failure_history", history_text(&mut rx));
}

#[test]
fn startup_session_end_stops_the_connecting_indicator_without_a_request_failure() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    let generation = chat.session_generation;
    chat.show_connecting_status("Nori Cloud");
    assert!(chat.bottom_pane.status_indicator_visible());

    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionEnded(
            nori_protocol::SessionEnded {
                reason: nori_protocol::SessionEndReason::SpawnFailed,
                message: Some("Failed to create session".to_string()),
            },
        )),
    );

    assert!(!chat.bottom_pane.status_indicator_visible());
}

#[test]
fn only_the_correlated_successful_prompt_response_completes_the_turn() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.first_prompt_text = Some("hi".to_string());
    chat.loop_remaining = Some(5);
    chat.loop_total = Some(10);
    let generation = chat.session_generation;
    let active_request_id = nori_protocol::acp::v1::RequestId::Str("active-prompt".to_string());
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionPhaseChanged(
            nori_protocol::SessionPhase::Prompting {
                request_id: active_request_id.clone(),
            },
        )),
    );
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
            request_id: nori_protocol::acp::v1::RequestId::Str("unrelated-request".to_string()),
            response: Ok(nori_protocol::acp::v1::AgentResponse::PromptResponse(
                nori_protocol::acp::v1::PromptResponse::new(
                    nori_protocol::acp::v1::StopReason::EndTurn,
                ),
            )),
        }),
    );
    assert_eq!(next_loop_iteration(&mut rx), None);

    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
            request_id: active_request_id,
            response: Ok(nori_protocol::acp::v1::AgentResponse::PromptResponse(
                nori_protocol::acp::v1::PromptResponse::new(
                    nori_protocol::acp::v1::StopReason::EndTurn,
                ),
            )),
        }),
    );
    assert_eq!(next_loop_iteration(&mut rx), Some((4, 10)));
}

/// A turn that ended in a failure must not also render the generic
/// "Conversation interrupted" cell — the surfaced error already explains it.
#[test]
fn failure_completion_does_not_add_interrupted_cell() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();

    deliver_completion(&mut chat, Some(crate::presentation::TurnFailure::Fatal));

    assert!(
        !history_text(&mut rx).contains("Conversation interrupted"),
        "a failure completion should not add the interrupted cell"
    );
}

/// A genuine user cancellation (no failure) still renders the interrupted cell.
#[test]
fn user_cancellation_adds_interrupted_cell() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();

    deliver_completion(&mut chat, None);

    assert!(
        history_text(&mut rx).contains("Conversation interrupted"),
        "a clean user cancellation should add the interrupted cell"
    );
}

/// Launch a live mock-agent session and wait for it to start, returning its
/// handle for driving session-config operations.
async fn start_mock_session() -> nori_harness::runtime::LaunchedSession {
    let temp = tempfile::tempdir().expect("create session directory");
    let config = nori_config::NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let agent = nori_harness::runtime::prepare_agent(nori_harness::runtime::AgentPrepareSpec {
        config: std::sync::Arc::new(config),
        cli_version: "tui-test".to_string(),
        session_context: None,
        initial_context: None,
    })
    .await
    .expect("prepare test agent");
    let mut session =
        nori_harness::runtime::launch_session(nori_harness::runtime::SessionLaunchSpec {
            agent,
            start: nori_harness::runtime::SessionStart::New,
        });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !matches!(
            session.events.recv().await,
            Some(nori_protocol::SessionEvent::Nori(
                nori_protocol::NoriEvent::SessionStarted(_)
            ))
        ) {}
    })
    .await
    .expect("mock session should start");
    session
}

/// Selecting a value in the `/config` picker returns the user to the config
/// panel with the just-edited option selected.
#[tokio::test]
async fn config_value_selection_reopens_panel_focused_on_edited_option() {
    let session = start_mock_session().await;
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.harness_handle = Some(session.handle.clone());

    chat.set_acp_session_config_option(
        "thought_level".to_string(),
        "high".to_string(),
        "Thought Level".to_string(),
        "High".to_string(),
        false,
    );

    let focus = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let Some(AppEvent::OpenAcpSessionConfigPicker {
                focus_config_id, ..
            }) = rx.recv().await
            {
                break focus_config_id;
            }
        }
    })
    .await
    .expect("the config panel should reopen after a value is chosen");

    assert_eq!(focus, Some("thought_level".to_string()));
}

/// Cycling the agent mode via its hotkey performs a real config set but must
/// NOT pop the `/config` panel open (that reopen is exclusive to the picker).
#[tokio::test]
async fn mode_cycle_does_not_reopen_config_panel() {
    let session = start_mock_session().await;
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.harness_handle = Some(session.handle.clone());

    // Seed a Mode-category option the mock accepts as settable so cycling
    // actually performs a set instead of the no-op "no mode available" branch.
    let mode_option = nori_protocol::acp::v1::SessionConfigOption::select(
        "thought_level",
        "Thought Level",
        "medium",
        vec![
            nori_protocol::acp::v1::SessionConfigSelectOption::new("low", "Low"),
            nori_protocol::acp::v1::SessionConfigSelectOption::new("medium", "Medium"),
            nori_protocol::acp::v1::SessionConfigSelectOption::new("high", "High"),
        ],
    )
    .category(nori_protocol::acp::v1::SessionConfigOptionCategory::Mode);
    chat.acp_mode_config =
        crate::nori::session_config_mode::acp_mode_config_from_options(&[mode_option]);
    assert!(
        chat.acp_mode_config.is_some(),
        "seeded mode config should parse"
    );

    chat.cycle_acp_mode_config();

    // Stream events through the successful set result and assert that no
    // config-panel reopen was requested along the way.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match rx.recv().await {
                Some(AppEvent::AcpSessionConfigSetResult { success, .. }) => {
                    assert!(success, "mode cycle set should succeed against the mock");
                    break;
                }
                Some(AppEvent::OpenAcpSessionConfigPicker { .. }) => {
                    panic!("cycling mode must not reopen the /config panel");
                }
                Some(_) => continue,
                None => panic!("event channel closed before the set completed"),
            }
        }
    })
    .await
    .expect("mode cycle should complete");
}

#[test]
fn session_forked_shows_resume_hint_for_previous_conversation() {
    let (mut chat, mut rx, _unused) = make_chatwidget_manual();
    let generation = chat.session_generation;

    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionForked(
            nori_protocol::SessionForked {
                previous_conversation_id: "11111111-1111-1111-1111-111111111111".to_string(),
                new_conversation_id: "22222222-2222-2222-2222-222222222222".to_string(),
                new_acp_session_id: nori_protocol::acp::v1::SessionId::from(
                    "acp-forked".to_string(),
                ),
            },
        )),
    );

    let rendered = history_text(&mut rx);
    assert!(
        rendered.contains("Session forked. To resume previous:"),
        "fork should add the resume-hint cell, got:\n{rendered}"
    );
    assert!(
        rendered.contains("nori resume 11111111-1111-1111-1111-111111111111"),
        "fork hint should offer a copy-pasteable resume command for the previous conversation, got:\n{rendered}"
    );
}

fn external_state(
    id: &str,
    state: nori_protocol::ExternalTurnState,
) -> nori_protocol::SessionEvent {
    nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::ExternalTurnChanged(
        nori_protocol::ExternalTurn {
            id: id.to_owned(),
            state,
        },
    ))
}

fn assert_spinning_title(chat: &ChatWidget, idle: &str) {
    let working = chat.last_terminal_title.as_deref().expect("working title");
    let (frame, name) = working.split_once(' ').expect("spinner before the title");
    assert!(crate::terminal_title::SPINNER_FRAMES.contains(&frame));
    assert_eq!(name, idle);
}

#[test]
fn terminal_title_spins_only_while_the_external_turn_is_active() {
    use nori_protocol::ExternalTurnState as State;

    for end in [State::Idle, State::Superseded, State::Cancelled] {
        let (mut chat, _rx, _) = make_chatwidget_manual();
        chat.config.animations = true;
        chat.set_foreground(true);
        let idle = chat.last_terminal_title.clone().unwrap();
        let generation = chat.session_generation;

        chat.handle_session_event(generation, external_state("turn-a", State::Working));
        assert_spinning_title(&chat, &idle);

        chat.handle_session_event(generation, external_state("turn-a", end));
        assert_eq!(
            chat.last_terminal_title.as_deref(),
            Some(idle.as_str()),
            "{end:?}"
        );
    }
}

#[test]
fn terminal_title_honors_animations_and_stops_on_disconnect_without_a_turn_id() {
    let (mut chat, _rx, _) = make_chatwidget_manual();
    chat.config.animations = false;
    chat.set_foreground(true);
    let idle = chat.last_terminal_title.clone().unwrap();
    let generation = chat.session_generation;
    chat.handle_session_event(generation, nori_status_update("working"));
    assert_eq!(chat.last_terminal_title.as_deref(), Some(idle.as_str()));
    chat.handle_session_event(generation, nori_status_update("idle"));

    chat.config.animations = true;
    chat.handle_session_event(generation, nori_status_update("working"));
    assert_spinning_title(&chat, &idle);
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionEnded(
            nori_protocol::SessionEnded {
                reason: nori_protocol::SessionEndReason::ConnectionLost,
                message: None,
            },
        )),
    );
    assert_eq!(chat.last_terminal_title.as_deref(), Some(idle.as_str()));
}

#[test]
fn external_turn_cancel_tracks_the_displayed_turn_until_confirmation() {
    use nori_protocol::ExternalTurnState as State;

    let (mut chat, mut rx, _) = make_chatwidget_manual();
    let generation = chat.session_generation;
    let session = nori_harness::ConversationId::new();
    chat.managed_conversation_id = Some(session);
    chat.config.custom_working_messages = false;
    chat.set_composer_text("Draft for later".to_owned());
    chat.handle_session_event(generation, external_state("turn-a", State::Working));
    let working = render_bottom_pane(&mut chat, 80);
    assert!(working.contains("esc to interrupt"), "{working}");
    chat.handle_key_event(KeyEvent::new_with_kind(
        KeyCode::Esc,
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ));
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok()).all(|event| !matches!(
            event,
            AppEvent::HarnessAction(crate::app_event::HarnessAction::Cancel)
                | AppEvent::HostRequest { .. }
        ))
    );
    chat.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(|event| matches!(
        event, AppEvent::HostRequest { call: crate::host_client::HostCall::CancelObserved { session_id, observed_turn_id }, .. }
        if observed_turn_id == "turn-a" && session_id == session.to_string()
    )));
    chat.handle_session_event(generation, external_state("turn-a", State::CancelRequested));
    chat.handle_session_event(
        generation,
        replay_text_chunk(
            crate::presentation::MessageStream::Reasoning,
            "thought",
            "Still finishing.",
        ),
    );
    let pending = render_bottom_pane(&mut chat, 80);
    insta::assert_snapshot!("external_cancel_requested", pending);
    chat.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok()).all(|event| !matches!(
            event,
            AppEvent::HarnessAction(_) | AppEvent::HostRequest { .. }
        ))
    );
    chat.handle_session_event(generation, external_state("turn-a", State::Unconfirmed));
    assert!(render_bottom_pane(&mut chat, 80).contains("unconfirmed"));
    chat.handle_session_event(generation, external_state("turn-a", State::Idle));
    assert!(history_text(&mut rx).contains("Agent is idle. Cancellation was not confirmed."));
    chat.handle_session_event(generation, external_state("turn-b", State::Working));
    chat.handle_session_event(generation, external_state("turn-a", State::Cancelled));
    assert!(render_bottom_pane(&mut chat, 80).contains("esc to interrupt"));
    chat.handle_session_event(generation, external_state("turn-b", State::Cancelled));
    assert!(history_text(&mut rx).contains("Agent confirmed cancellation."));
}

#[test]
fn follow_only_external_activity_has_no_cancel_control() {
    let (mut chat, mut rx, _) = make_cloud_chatwidget_manual();
    let generation = chat.session_generation;
    chat.handle_session_event(generation, initialize_follow_only_agent_event());
    chat.handle_session_event(
        generation,
        external_state("turn-a", nori_protocol::ExternalTurnState::Working),
    );
    let rendered = render_bottom_pane(&mut chat, 80);
    assert!(!rendered.contains("esc to interrupt"), "{rendered}");
    chat.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok()).all(|event| !matches!(
            event,
            AppEvent::HarnessAction(_) | AppEvent::HostRequest { .. }
        ))
    );
}

#[test]
fn disconnected_external_turn_releases_the_interrupt_control() {
    use nori_protocol::ExternalTurnState as State;

    let (mut chat, mut rx, _) = make_chatwidget_manual();
    let generation = chat.session_generation;
    chat.handle_session_event(generation, external_state("turn-a", State::Working));
    chat.handle_session_event(generation, external_state("turn-a", State::CancelRequested));
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionEnded(
            nori_protocol::SessionEnded {
                reason: nori_protocol::SessionEndReason::ConnectionLost,
                message: None,
            },
        )),
    );
    assert!(history_text(&mut rx).contains("Session ended. Cancellation was not confirmed."));
    assert!(chat.is_normal_backtrack_mode());
    assert!(!render_bottom_pane(&mut chat, 80).contains("Cancel requested"));
}

/// History after `raw`, the agent's own error, and `explained`, Nori's
/// account of it, arrive for one prompt in either order.
fn prompt_error_history(show_payloads: bool, raw_error_first: bool) -> String {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    chat.show_error_payloads = show_payloads;
    let request_id = nori_protocol::acp::v1::RequestId::Str("prompt".into());
    let raw = nori_protocol::SessionEvent::Acp(nori_protocol::AcpEvent::Response {
        request_id: request_id.clone(),
        response: Err(nori_protocol::acp::v1::Error::new(-32603, "Internal error")
            .data(serde_json::json!({"details": "No key found", "hints": ["set EXAMPLE_KEY"]}))),
    });
    let explained = nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::RequestFailed(
        nori_protocol::RequestFailure {
            request_id: Some(request_id.clone()),
            message: "Example couldn't complete the request: No key found".into(),
            kind: nori_protocol::RequestFailureKind::Fatal,
            error: None,
        },
    ));
    let started = nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::SessionPhaseChanged(
        nori_protocol::SessionPhase::Prompting { request_id },
    ));
    let mut events = vec![started, raw, explained];
    if !raw_error_first {
        events.swap(1, 2);
    }
    for event in events {
        chat.handle_session_event(chat.session_generation, event);
    }
    history_text(&mut rx)
}

#[test]
fn debug_logging_quotes_the_agents_payload_under_its_error() {
    insta::assert_snapshot!("agent_error_payload", prompt_error_history(true, true));
    assert_eq!(
        prompt_error_history(true, true),
        prompt_error_history(true, false)
    );
}

#[test]
fn an_error_has_no_payload_block_without_debug_logging() {
    let history = prompt_error_history(false, true);
    assert!(history.contains("No key found"), "{history}");
    assert!(!history.contains("hints"), "{history}");
}

/// An approval that opens over the sign-in panel closes it when answered, so
/// neither form of `/login` starts during a turn.
#[test]
fn login_is_refused_during_a_turn_with_or_without_an_agent_name() {
    for command in ["/login", "/login gemini"] {
        let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
        chat.bottom_pane.set_task_running(true);

        chat.set_composer_text(command.to_string());
        chat.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        let printed = drain_insert_history(&mut rx)
            .iter()
            .map(|lines| lines_to_single_string(lines))
            .collect::<String>();
        assert!(
            printed.contains("'/login' is disabled while a task is in progress."),
            "{command}: {printed}"
        );
        assert!(!chat.bottom_pane.has_active_view());
    }
}
