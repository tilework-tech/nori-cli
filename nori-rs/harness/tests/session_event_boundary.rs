use std::sync::Arc;
use std::time::Duration;

use nori_config::NoriConfig;
use nori_harness::SessionContext;
use nori_harness::runtime::AgentPrepareSpec;
use nori_harness::runtime::LaunchedSession;
use nori_harness::runtime::SessionResume;
use nori_harness::runtime::SessionStart;
use nori_harness::runtime::prepare_and_launch_session;
use nori_protocol::AcpEvent;
use nori_protocol::NoriEvent;
use nori_protocol::SessionEvent;
use nori_protocol::acp;
use pretty_assertions::assert_eq;
use serial_test::serial;

struct SessionLaunchSpec {
    config: Arc<NoriConfig>,
    cli_version: String,
    session_context: Option<SessionContext>,
    initial_context: Option<String>,
    resume: Option<SessionResume>,
}

fn launch_session(spec: SessionLaunchSpec) -> LaunchedSession {
    let start = spec
        .resume
        .map(SessionStart::Resume)
        .unwrap_or(SessionStart::New);
    prepare_and_launch_session(
        AgentPrepareSpec {
            config: spec.config,
            cli_version: spec.cli_version,
            session_context: spec.session_context,
            initial_context: spec.initial_context,
        },
        start,
    )
}

struct EnvGuard(&'static str);

impl Drop for EnvGuard {
    fn drop(&mut self) {
        // SAFETY: tests that mutate the mock-agent environment run serially.
        unsafe { std::env::remove_var(self.0) };
    }
}

#[expect(
    clippy::expect_used,
    reason = "this helper turns missing boundary events into focused test failures"
)]
async fn collect_until_session_ended(
    session: &mut nori_harness::runtime::LaunchedSession,
) -> Vec<SessionEvent> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("session event stream closed before SessionEnded");
            let ended = matches!(event, SessionEvent::Nori(NoriEvent::SessionEnded(_)));
            events.push(event);
            if ended {
                return events;
            }
        }
    })
    .await
    .expect("session should reach a terminal lifecycle event")
}

#[expect(
    clippy::expect_used,
    reason = "this helper turns missing boundary events into focused test failures"
)]
fn assert_acp_bootstrap_error_is_not_mirrored(events: &[SessionEvent]) {
    let error_index = events
        .iter()
        .position(|event| {
            matches!(
                event,
                SessionEvent::Acp(AcpEvent::Response {
                    response: Err(_),
                    ..
                })
            )
        })
        .expect("the ACP bootstrap error response must remain observable");
    let ended_index = events
        .iter()
        .position(|event| matches!(event, SessionEvent::Nori(NoriEvent::SessionEnded(_))))
        .expect("bootstrap failure should end the session");
    assert!(error_index < ended_index);
    assert!(
        events
            .iter()
            .all(|event| !matches!(event, SessionEvent::Nori(NoriEvent::RequestFailed(_)))),
        "an ACP error response must not be mirrored as RequestFailed"
    );
}

#[tokio::test]
#[serial]
async fn shutdown_interrupts_a_hung_connection_attempt() {
    // SAFETY: this test is serialized with every other environment-mutating test.
    unsafe { std::env::set_var("MOCK_AGENT_HANG", "1") };
    let _guard = EnvGuard("MOCK_AGENT_HANG");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    tokio::time::timeout(Duration::from_secs(2), session.handle.shutdown())
        .await
        .expect("shutdown must not wait for the connect timeout")
        .expect("shutdown request should succeed");

    let ended = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(SessionEvent::Nori(NoriEvent::SessionEnded(ended))) =
                session.events.recv().await
            {
                return ended;
            }
        }
    })
    .await
    .expect("shutdown should close the public lifecycle");
    assert_eq!(ended.reason, nori_protocol::SessionEndReason::Shutdown);
    let next_event = tokio::time::timeout(Duration::from_secs(2), session.events.recv())
        .await
        .expect("shutdown should close the public event stream");
    assert!(next_event.is_none());
}

#[tokio::test]
#[serial]
async fn initialize_error_remains_raw_without_a_nori_failure_mirror() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_INITIALIZE_FAIL", "1") };
    let _guard = EnvGuard("MOCK_AGENT_INITIALIZE_FAIL");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    let events = collect_until_session_ended(&mut session).await;
    assert_acp_bootstrap_error_is_not_mirrored(&events);
}

#[tokio::test]
#[serial]
async fn list_sessions_error_remains_raw_without_a_nori_failure_mirror() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_SESSION_LIST", "1");
        std::env::set_var("MOCK_AGENT_LIST_SESSIONS_FAIL", "1");
    }
    let _support_guard = EnvGuard("MOCK_AGENT_SUPPORT_SESSION_LIST");
    let _failure_guard = EnvGuard("MOCK_AGENT_LIST_SESSIONS_FAIL");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    let events = collect_until_session_ended(&mut session).await;
    assert!(
        events.iter().any(|event| matches!(
            event,
            SessionEvent::Acp(AcpEvent::Response {
                response: Err(error),
                ..
            }) if error.message == "broker unreachable"
        )),
        "the observed ACP bootstrap error must be the forced session/list failure: {events:?}"
    );
    assert_acp_bootstrap_error_is_not_mirrored(&events);
}

#[tokio::test]
#[serial]
async fn new_session_error_remains_raw_without_a_nori_failure_mirror() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_FAIL_NEW_SESSION_FROM", "0") };
    let _guard = EnvGuard("MOCK_AGENT_FAIL_NEW_SESSION_FROM");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    let events = collect_until_session_ended(&mut session).await;
    assert_acp_bootstrap_error_is_not_mirrored(&events);
}

#[tokio::test]
#[serial]
async fn resume_error_remains_raw_without_a_nori_failure_mirror() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_SESSION_RESUME", "1");
        std::env::set_var("MOCK_AGENT_RESUME_SESSION_FAIL", "1");
    }
    let _resume_guard = EnvGuard("MOCK_AGENT_SUPPORT_SESSION_RESUME");
    let _fail_guard = EnvGuard("MOCK_AGENT_RESUME_SESSION_FAIL");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: Some(SessionResume {
            acp_session_id: Some("missing-session".to_string()),
            transcript: None,
        }),
    });

    let events = collect_until_session_ended(&mut session).await;
    assert_acp_bootstrap_error_is_not_mirrored(&events);
}

#[tokio::test]
#[serial]
async fn setup_notifications_precede_session_start() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_NEW_SESSION_NOTIFICATION", "1") };
    let _guard = EnvGuard("MOCK_AGENT_NEW_SESSION_NOTIFICATION");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("setup event stream closed");
            let started = matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_)));
            events.push(event);
            if started {
                return events;
            }
        }
    })
    .await
    .expect("session setup should complete");

    let index_of = |predicate: &dyn Fn(&SessionEvent) -> bool, message: &str| {
        events.iter().position(predicate).expect(message)
    };
    let initialize_index = index_of(
        &|event| {
            matches!(
                event,
                SessionEvent::Acp(AcpEvent::Response {
                    response: Ok(acp::v1::AgentResponse::InitializeResponse(_)),
                    ..
                })
            )
        },
        "initialize response should be observable",
    );
    let notification_index = index_of(
        &|event| {
            matches!(
                event,
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(_)
                ))
            )
        },
        "interleaved setup notification should be observable",
    );
    let new_session_index = index_of(
        &|event| {
            matches!(
                event,
                SessionEvent::Acp(AcpEvent::Response {
                    response: Ok(acp::v1::AgentResponse::NewSessionResponse(_)),
                    ..
                })
            )
        },
        "new-session response should be observable",
    );
    let started_index = index_of(
        &|event| matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_))),
        "session should start",
    );
    assert!(initialize_index < notification_index);
    assert!(notification_index < new_session_index);
    assert!(new_session_index < started_index);

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn out_of_catalog_default_model_is_injected_at_spawn() {
    let temp = tempfile::tempdir().expect("create session directory");
    let mut config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    // A model the agent does not advertise in its picker catalog. It can only
    // become the session's current model by being forced through the spawn-time
    // injection channel, not the post-spawn set_config_option RPC.
    config.default_models.insert(
        "mock-model".to_string(),
        "model-that-does-not-exist-yet".to_string(),
    );
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("setup event stream closed");
            let started = matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_)));
            events.push(event);
            if started {
                return events;
            }
        }
    })
    .await
    .expect("session setup should complete even with an out-of-catalog default model");

    let new_session = events
        .iter()
        .find_map(|event| match event {
            SessionEvent::Acp(AcpEvent::Response {
                response: Ok(acp::v1::AgentResponse::NewSessionResponse(resp)),
                ..
            }) => Some(resp),
            _ => None,
        })
        .expect("new-session response should be observable");

    let current_model = new_session
        .config_options
        .iter()
        .flatten()
        .find(|option| option.category == Some(acp::v1::SessionConfigOptionCategory::Model))
        .and_then(|option| match &option.kind {
            acp::v1::SessionConfigKind::Select(select) => Some(select.current_value.to_string()),
            _ => None,
        })
        .expect("model config option should be advertised");
    assert_eq!(
        current_model, "model-that-does-not-exist-yet",
        "the out-of-catalog default model must be injected as the session's current model"
    );

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn out_of_catalog_default_model_is_injected_when_resuming() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1") };
    let _load_guard = EnvGuard("MOCK_AGENT_SUPPORT_LOAD_SESSION");
    let temp = tempfile::tempdir().expect("create session directory");
    let mut config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    // Resuming spawns a fresh subprocess, so env-based injection must be
    // re-applied on the resume path or the resumed agent silently runs the
    // adapter default instead of the persisted out-of-catalog model.
    config.default_models.insert(
        "mock-model".to_string(),
        "model-that-does-not-exist-yet".to_string(),
    );
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: Some(SessionResume {
            acp_session_id: Some("resume-inject-session".to_string()),
            transcript: None,
        }),
    });

    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("resume event stream closed");
            let started = matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_)));
            events.push(event);
            if started {
                return events;
            }
        }
    })
    .await
    .expect("resume should complete with an out-of-catalog default model");

    let load = events
        .iter()
        .find_map(|event| match event {
            SessionEvent::Acp(AcpEvent::Response {
                response: Ok(acp::v1::AgentResponse::LoadSessionResponse(resp)),
                ..
            }) => Some(resp),
            _ => None,
        })
        .expect("load-session response should be observable");

    let current_model = load
        .config_options
        .iter()
        .flatten()
        .find(|option| option.category == Some(acp::v1::SessionConfigOptionCategory::Model))
        .and_then(|option| match &option.kind {
            acp::v1::SessionConfigKind::Select(select) => Some(select.current_value.to_string()),
            _ => None,
        })
        .expect("model config option should be advertised on resume");
    assert_eq!(
        current_model, "model-that-does-not-exist-yet",
        "the out-of-catalog default model must be injected into the resumed session too"
    );

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn rejected_config_option_error_is_not_mirrored_on_public_boundary() {
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    // Drain setup until the session is running.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("setup event stream closed");
            if matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_))) {
                return;
            }
        }
    })
    .await
    .expect("session should start");

    // The mock rejects this model; the error must reach the caller.
    let set_result = session
        .handle
        .set_session_config_option("model".to_string(), "mock-model-rejected".to_string())
        .await;
    assert!(
        set_result.is_err(),
        "the mock must reject an out-of-catalog model over set_config_option"
    );

    // But the rejection must NOT be mirrored onto the public boundary as a raw
    // error response — the `/model` flow renders the outcome itself, so a
    // mirrored error would surface a confusing duplicate cell.
    let mut saw_error_response = false;
    loop {
        match tokio::time::timeout(Duration::from_millis(500), session.events.recv()).await {
            Ok(Some(event)) => {
                if matches!(
                    event,
                    SessionEvent::Acp(AcpEvent::Response {
                        response: Err(_),
                        ..
                    })
                ) {
                    saw_error_response = true;
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    assert!(
        !saw_error_response,
        "a rejected config-option error must not be mirrored on the public boundary"
    );

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn public_boundary_preserves_bootstrap_and_prompt_acp_envelopes() {
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };

    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    tokio::time::timeout(Duration::from_secs(10), session.handle.get_session_config())
        .await
        .expect("session bootstrap should complete before the late consumer starts")
        .expect("session config should be available after bootstrap");

    let bootstrap = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("session event stream closed during bootstrap");
            let started = matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_)));
            events.push(event);
            if started {
                return events;
            }
        }
    })
    .await
    .expect("session bootstrap should complete");

    let initialize_responses = bootstrap
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event {
            SessionEvent::Acp(AcpEvent::Response {
                request_id,
                response: Ok(acp::v1::AgentResponse::InitializeResponse(_)),
            }) => Some((index, request_id)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let new_session_responses = bootstrap
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event {
            SessionEvent::Acp(AcpEvent::Response {
                request_id,
                response: Ok(acp::v1::AgentResponse::NewSessionResponse(response)),
            }) => Some((index, request_id, response)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let session_started_index = bootstrap
        .iter()
        .position(|event| matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_))))
        .expect("session start should follow ACP bootstrap responses");
    let transcript_path = bootstrap
        .iter()
        .find_map(|event| match event {
            SessionEvent::Nori(NoriEvent::SessionStarted(started)) => {
                started.transcript_path.clone()
            }
            SessionEvent::Acp(_) | SessionEvent::Nori(_) => None,
        })
        .expect("session should expose its transcript path");

    assert_eq!(initialize_responses.len(), 1);
    assert_eq!(new_session_responses.len(), 1);
    let (initialize_index, initialize_request_id) = initialize_responses[0];
    let (new_session_index, new_session_request_id, new_session_response) =
        new_session_responses[0];
    assert!(initialize_index < new_session_index);
    assert!(new_session_index < session_started_index);
    assert_ne!(initialize_request_id, new_session_request_id);
    let acp_session_id = new_session_response.session_id.clone();

    let prompt_request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("hello from the boundary test"),
        )])
        .await
        .expect("submit prompt");

    let (chunks, stop_reason, prompting_request_id) =
        tokio::time::timeout(Duration::from_secs(10), async {
        let mut chunks = Vec::new();
        let mut prompting_request_id = None;
        loop {
            match session
                .events
                .recv()
                .await
                .expect("session event stream closed during prompt")
            {
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(notification),
                )) => {
                    assert_eq!(
                        prompting_request_id.as_ref(),
                        Some(&prompt_request_id),
                        "Prompting must be the first public event attributable to the prompt"
                    );
                    assert_eq!(notification.session_id, acp_session_id);
                    if let acp::v1::SessionUpdate::AgentMessageChunk(chunk) = notification.update
                        && let acp::v1::ContentBlock::Text(text) = chunk.content
                    {
                        chunks.push(text.text);
                    }
                }
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Ok(acp::v1::AgentResponse::PromptResponse(response)),
                }) if request_id == prompt_request_id => {
                    assert_eq!(
                        prompting_request_id.as_ref(),
                        Some(&prompt_request_id),
                        "Prompting must precede the correlated prompt response"
                    );
                    return (chunks, response.stop_reason, prompting_request_id);
                }
                SessionEvent::Nori(NoriEvent::SessionPhaseChanged(
                    nori_protocol::SessionPhase::Prompting { request_id },
                )) => prompting_request_id = Some(request_id),
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Err(error),
                }) if request_id == prompt_request_id => {
                    panic!("submitted prompt failed with ACP error: {error:?}");
                }
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Ok(acp::v1::AgentResponse::PromptResponse(_)),
                }) => {
                    panic!(
                        "received prompt response for {request_id:?}, expected {prompt_request_id:?}"
                    );
                }
                SessionEvent::Nori(NoriEvent::RequestFailed(failure)) => {
                    panic!("submitted prompt failed without an ACP response: {failure:?}");
                }
                SessionEvent::Nori(NoriEvent::SessionEnded(ended)) => {
                    panic!("session ended before prompt response: {ended:?}");
                }
                SessionEvent::Acp(_)
                | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("prompt should complete");

    assert_eq!(chunks, vec!["Test message 1", "Test message 2"]);
    assert_eq!(stop_reason, acp::v1::StopReason::EndTurn);
    assert_eq!(prompting_request_id, Some(prompt_request_id));

    tokio::time::timeout(Duration::from_secs(10), session.handle.shutdown())
        .await
        .expect("shutdown should complete")
        .expect("shutdown session");
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if matches!(
                session.events.recv().await,
                Some(SessionEvent::Nori(NoriEvent::SessionEnded(_)))
            ) {
                break;
            }
        }
    })
    .await
    .expect("connected shutdown should emit SessionEnded");
    let next_event = tokio::time::timeout(Duration::from_secs(2), session.events.recv())
        .await
        .expect("connected shutdown should close the public event stream");
    assert!(next_event.is_none());

    let transcript = tokio::fs::read_to_string(transcript_path)
        .await
        .expect("read recorded transcript");
    let records = transcript
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("valid transcript line"))
        .collect::<Vec<_>>();
    assert!(
        records.iter().all(|record| record["type"] != "assistant"),
        "v3 must not duplicate ACP assistant output in a second representation"
    );
    assert!(
        records
            .iter()
            .all(|record| record["type"] != "client_event"),
        "v3 must not persist the retired normalized protocol"
    );
    assert!(records.iter().any(|record| {
        record["type"] == "session_event"
            && record["event"]["source"] == "acp"
            && record["event"]["event"]["message_type"] == "notification"
    }));
    assert!(records.iter().any(|record| {
        record["type"] == "session_event"
            && record["event"]["source"] == "nori"
            && record["event"]["event"]["event_type"] == "session_ended"
    }));
}

#[tokio::test]
#[serial]
async fn ordered_prompt_content_reaches_the_acp_agent_unchanged() {
    let temp = tempfile::tempdir().expect("create session directory");
    let wire_log_dir = temp.path().join("acp-wire");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        acp_proxy: nori_config::AcpProxyConfig {
            enabled: true,
            log_dir: wire_log_dir.clone(),
        },
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    tokio::time::timeout(Duration::from_secs(10), session.handle.get_session_config())
        .await
        .expect("session bootstrap should complete")
        .expect("session config should be available");

    let prompt = vec![
        acp::v1::ContentBlock::Image(acp::v1::ImageContent::new("aW1hZ2U=", "image/png")),
        acp::v1::ContentBlock::Text(acp::v1::TextContent::new("first text")),
        acp::v1::ContentBlock::ResourceLink(acp::v1::ResourceLink::new(
            "notes",
            "file:///tmp/notes.md",
        )),
        acp::v1::ContentBlock::Text(acp::v1::TextContent::new("second text")),
    ];
    let prompt_request_id = session
        .handle
        .prompt(prompt.clone())
        .await
        .expect("submit mixed-content prompt");

    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match session
                .events
                .recv()
                .await
                .expect("session event stream closed during prompt")
            {
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Ok(acp::v1::AgentResponse::PromptResponse(_)),
                }) if request_id == prompt_request_id => break,
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Err(error),
                }) if request_id == prompt_request_id => {
                    panic!("mixed-content prompt failed: {error:?}")
                }
                SessionEvent::Nori(NoriEvent::RequestFailed(failure))
                    if failure.request_id.as_ref() == Some(&prompt_request_id) =>
                {
                    panic!("mixed-content prompt failed: {failure:?}")
                }
                _ => {}
            }
        }
    })
    .await
    .expect("mixed-content prompt should complete");

    session.handle.shutdown().await.expect("shutdown session");
    collect_until_session_ended(&mut session).await;

    let mut wire_logs = std::fs::read_dir(&wire_log_dir)
        .expect("wire log directory")
        .map(|entry| entry.expect("wire log entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "jsonl")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        wire_logs.len(),
        1,
        "one ACP child should produce one wire log"
    );
    let wire_log = wire_logs.pop().expect("ACP wire log");
    let expected_request_id =
        serde_json::to_value(&prompt_request_id).expect("serialize prompt request ID");
    let recorded_prompt = std::fs::read_to_string(wire_log)
        .expect("read ACP wire log")
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("valid wire log line"))
        .find(|record| {
            record["direction"] == "client_to_agent"
                && record["message"]["method"] == "session/prompt"
                && record["message"]["id"] == expected_request_id
        })
        .expect("recorded correlated session/prompt request");

    assert_eq!(
        recorded_prompt["message"]["params"]["prompt"],
        serde_json::to_value(prompt).expect("serialize expected prompt")
    );
}

#[tokio::test]
#[serial]
async fn active_prompt_broadcasts_original_content_once_before_agent_output() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_ECHO_USER_PROMPT", "1") };
    let _guard = EnvGuard("MOCK_AGENT_ECHO_USER_PROMPT");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: Some(SessionContext {
            with_http_mcp: "Nori-only injected context".to_string(),
            without_http_mcp: "Nori-only injected context".to_string(),
        }),
        initial_context: None,
        resume: None,
    });

    tokio::time::timeout(Duration::from_secs(10), async {
        while !matches!(
            session.events.recv().await,
            Some(SessionEvent::Nori(NoriEvent::SessionStarted(_)))
        ) {}
    })
    .await
    .expect("session should start");

    let prompt = vec![
        acp::v1::ContentBlock::Text(acp::v1::TextContent::new("visible prompt")),
        acp::v1::ContentBlock::Image(acp::v1::ImageContent::new("aW1hZ2U=", "image/png")),
        acp::v1::ContentBlock::ResourceLink(acp::v1::ResourceLink::new(
            "notes",
            "file:///tmp/notes.md",
        )),
    ];
    let prompt_request_id = session
        .handle
        .prompt(prompt.clone())
        .await
        .expect("submit mixed-content prompt");

    let updates = tokio::time::timeout(Duration::from_secs(10), async {
        let mut updates = Vec::new();
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("session event stream closed during prompt");
            match event {
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(notification),
                )) => updates.push(notification.update),
                SessionEvent::Acp(AcpEvent::Response { request_id, .. })
                    if request_id == prompt_request_id =>
                {
                    break updates;
                }
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("prompt should complete");

    let first_agent_update = updates
        .iter()
        .position(|update| matches!(update, acp::v1::SessionUpdate::AgentMessageChunk(_)))
        .expect("mock agent should stream output");
    let user_positions = updates
        .iter()
        .enumerate()
        .filter_map(|(index, update)| match update {
            acp::v1::SessionUpdate::UserMessageChunk(_) => Some(index),
            _ => None,
        })
        .collect::<Vec<_>>();
    let user_chunks = user_positions
        .iter()
        .map(|index| match &updates[*index] {
            acp::v1::SessionUpdate::UserMessageChunk(chunk) => chunk,
            _ => unreachable!("positions contain only user chunks"),
        })
        .collect::<Vec<_>>();

    assert_eq!(
        user_chunks
            .iter()
            .map(|chunk| chunk.content.clone())
            .collect::<Vec<_>>(),
        prompt,
        "the fan-out must contain only the caller's original ACP content"
    );
    let message_id = user_chunks
        .first()
        .and_then(|chunk| chunk.message_id.clone())
        .expect("broadcast chunks must have a message id");
    assert!(
        user_chunks
            .iter()
            .all(|chunk| chunk.message_id.as_ref() == Some(&message_id)),
        "all content blocks in one prompt must share one message id"
    );
    assert!(
        user_positions
            .last()
            .is_some_and(|last_user_update| *last_user_update < first_agent_update),
        "the complete user prompt must precede agent output"
    );

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn unowned_user_message_notifications_remain_on_the_public_boundary() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_NEW_SESSION_USER_NOTIFICATION", "1") };
    let _guard = EnvGuard("MOCK_AGENT_NEW_SESSION_USER_NOTIFICATION");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            let event = session.events.recv().await.expect("session event stream");
            let started = matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_)));
            events.push(event);
            if started {
                break events;
            }
        }
    })
    .await
    .expect("session should start");

    assert!(events.iter().any(|event| matches!(
        event,
        SessionEvent::Acp(AcpEvent::Notification(
            acp::v1::AgentNotification::SessionNotification(notification)
        )) if matches!(
            &notification.update,
            acp::v1::SessionUpdate::UserMessageChunk(chunk)
                if matches!(
                    &chunk.content,
                    acp::v1::ContentBlock::Text(text)
                        if text.text == "unowned user activity"
                )
        )
    )));

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn unowned_user_message_during_an_active_prompt_is_not_suppressed() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_PROMPT_UNOWNED_USER_NOTIFICATION", "1") };
    let _guard = EnvGuard("MOCK_AGENT_PROMPT_UNOWNED_USER_NOTIFICATION");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    tokio::time::timeout(Duration::from_secs(10), async {
        while !matches!(
            session.events.recv().await,
            Some(SessionEvent::Nori(NoriEvent::SessionStarted(_)))
        ) {}
    })
    .await
    .expect("session should start");

    let request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("owned prompt"),
        )])
        .await
        .expect("submit prompt");
    let user_texts = tokio::time::timeout(Duration::from_secs(10), async {
        let mut texts = Vec::new();
        loop {
            match session.events.recv().await.expect("session event stream") {
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(notification),
                )) => {
                    if let acp::v1::SessionUpdate::UserMessageChunk(chunk) = notification.update
                        && let acp::v1::ContentBlock::Text(text) = chunk.content
                    {
                        texts.push(text.text);
                    }
                }
                SessionEvent::Acp(AcpEvent::Response {
                    request_id: response_id,
                    ..
                }) if response_id == request_id => break texts,
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("prompt should complete");

    assert_eq!(user_texts, vec!["owned prompt", "unowned user activity"]);

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn matching_unowned_user_message_during_an_active_prompt_is_not_suppressed() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe {
        std::env::set_var("MOCK_AGENT_ECHO_USER_PROMPT", "1");
        std::env::set_var("MOCK_AGENT_PROMPT_MATCHING_UNOWNED_USER_NOTIFICATION", "1");
    }
    let _echo_guard = EnvGuard("MOCK_AGENT_ECHO_USER_PROMPT");
    let _unowned_guard = EnvGuard("MOCK_AGENT_PROMPT_MATCHING_UNOWNED_USER_NOTIFICATION");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    tokio::time::timeout(Duration::from_secs(10), async {
        while !matches!(
            session.events.recv().await,
            Some(SessionEvent::Nori(NoriEvent::SessionStarted(_)))
        ) {}
    })
    .await
    .expect("session should start");

    let request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("same text"),
        )])
        .await
        .expect("submit prompt");
    let user_chunks = tokio::time::timeout(Duration::from_secs(10), async {
        let mut chunks = Vec::new();
        loop {
            match session.events.recv().await.expect("session event stream") {
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(notification),
                )) => {
                    if let acp::v1::SessionUpdate::UserMessageChunk(chunk) = notification.update {
                        chunks.push(chunk);
                    }
                }
                SessionEvent::Acp(AcpEvent::Response {
                    request_id: response_id,
                    ..
                }) if response_id == request_id => break chunks,
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("prompt should complete");

    assert_eq!(
        user_chunks.len(),
        2,
        "canonical prompt plus unowned activity"
    );
    assert!(
        user_chunks[0].message_id.is_some(),
        "canonical prompt is identified"
    );
    assert!(
        user_chunks[1].message_id.is_none(),
        "unowned activity is untouched"
    );
    assert!(user_chunks.iter().all(|chunk| {
        matches!(
            &chunk.content,
            acp::v1::ContentBlock::Text(text) if text.text == "same text"
        )
    }));

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn load_replay_user_message_notifications_remain_on_the_public_boundary() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1");
        std::env::set_var("MOCK_AGENT_LOAD_SESSION_USER_NOTIFICATION", "1");
    }
    let _support_guard = EnvGuard("MOCK_AGENT_SUPPORT_LOAD_SESSION");
    let _notification_guard = EnvGuard("MOCK_AGENT_LOAD_SESSION_USER_NOTIFICATION");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: Some(SessionResume {
            acp_session_id: Some("load-user-message".to_string()),
            transcript: None,
        }),
    });

    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            let event = session.events.recv().await.expect("session event stream");
            let replay_finished = matches!(event, SessionEvent::Nori(NoriEvent::ReplayFinished));
            events.push(event);
            if replay_finished {
                break events;
            }
        }
    })
    .await
    .expect("loaded session should finish replay");

    assert!(events.iter().any(|event| matches!(
        event,
        SessionEvent::Acp(AcpEvent::Notification(
            acp::v1::AgentNotification::SessionNotification(notification)
        )) if matches!(
            &notification.update,
            acp::v1::SessionUpdate::UserMessageChunk(chunk)
                if matches!(
                    &chunk.content,
                    acp::v1::ContentBlock::Text(text)
                        if text.text == "loaded user activity"
                )
        )
    )));

    session.handle.shutdown().await.expect("shutdown session");
}

#[expect(
    clippy::expect_used,
    reason = "this helper turns missing ACP wire records into focused test failures"
)]
async fn record_cli_context_prompts(http_mcp: bool) -> Vec<String> {
    let _mcp_guard = http_mcp.then(|| {
        // SAFETY: callers are serialized with every other environment-mutating test.
        unsafe { std::env::set_var("MOCK_AGENT_MCP_HTTP", "1") };
        EnvGuard("MOCK_AGENT_MCP_HTTP")
    });
    let temp = tempfile::tempdir().expect("create session directory");
    let wire_log_dir = temp.path().join("acp-wire");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        acp_proxy: nori_config::AcpProxyConfig {
            enabled: true,
            log_dir: wire_log_dir.clone(),
        },
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: Some(SessionContext {
            with_http_mcp: include_str!("../../tui/session_context_http_mcp.md").to_string(),
            without_http_mcp: include_str!("../../tui/session_context.md").to_string(),
        }),
        initial_context: None,
        resume: None,
    });

    tokio::time::timeout(Duration::from_secs(10), session.handle.get_session_config())
        .await
        .expect("session bootstrap should complete")
        .expect("session config should be available");

    let first_request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("first prompt"),
        )])
        .await
        .expect("submit first prompt");
    let second_request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("second prompt"),
        )])
        .await
        .expect("submit second prompt");

    let mut completed = std::collections::HashSet::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        while completed.len() < 2 {
            if let Some(SessionEvent::Acp(AcpEvent::Response {
                request_id,
                response: Ok(acp::v1::AgentResponse::PromptResponse(_)),
            })) = session.events.recv().await
                && (request_id == first_request_id || request_id == second_request_id)
            {
                completed.insert(request_id);
            }
        }
    })
    .await
    .expect("both prompts should complete");

    session.handle.shutdown().await.expect("shutdown session");
    collect_until_session_ended(&mut session).await;

    let wire_log = std::fs::read_dir(&wire_log_dir)
        .expect("wire log directory")
        .map(|entry| entry.expect("wire log entry").path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "jsonl")
        })
        .expect("ACP wire log");
    std::fs::read_to_string(wire_log)
        .expect("read ACP wire log")
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("valid wire log line"))
        .filter(|record| {
            record["direction"] == "client_to_agent"
                && record["message"]["method"] == "session/prompt"
        })
        .map(|record| {
            record["message"]["params"]["prompt"]
                .as_array()
                .expect("prompt content blocks")
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect::<String>()
        })
        .collect()
}

#[tokio::test]
#[serial]
async fn http_mcp_agent_receives_goal_routing_context_once_without_fallback_guidance() {
    assert_eq!(
        record_cli_context_prompts(true).await,
        vec![
            [
                "<context>",
                "Source: this message is from Nori CLI.",
                "",
                "When <goal_context> is present, Nori CLI is its authoritative owner. Do not use native or unqualified goal tools. Read it with `get_goal` from the `nori-client` MCP server, and update it with `update_goal` from the `nori-client` MCP server.",
                "</context>",
                "",
                "first prompt",
            ]
            .join("\n"),
            "second prompt".to_string(),
        ]
    );
}

#[tokio::test]
#[serial]
async fn non_mcp_agent_receives_full_cli_fallback_context_once() {
    assert_eq!(
        record_cli_context_prompts(false).await,
        vec![
            [
                "<context>",
                "Source: this message is from Nori CLI.",
                "",
                "You are operating over ACP.",
                "For Nori CLI implementation questions, use https://github.com/tilework-tech/nori-cli as the stable source reference.",
                "MCP-backed Nori affordances, including /goal completion tools such as update_goal, are unavailable in this session.",
                "</context>",
                "",
                "first prompt",
            ]
            .join("\n"),
            "second prompt".to_string(),
        ]
    );
}

#[tokio::test]
#[serial]
async fn delegated_permission_round_trips_as_raw_acp_with_the_same_request_id() {
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    let acp_session_id = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match session
                .events
                .recv()
                .await
                .expect("session event stream closed during bootstrap")
            {
                SessionEvent::Acp(AcpEvent::Response {
                    response: Ok(acp::v1::AgentResponse::NewSessionResponse(response)),
                    ..
                }) => return response.session_id,
                SessionEvent::Nori(NoriEvent::RequestFailed(failure)) => {
                    panic!("session bootstrap failed: {failure:?}");
                }
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("session bootstrap should complete");

    let prompt_request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("mock:request-permission"),
        )])
        .await
        .expect("submit permission prompt");

    let permission_request_id = tokio::time::timeout(Duration::from_secs(10), async {
        let mut saw_prompting = false;
        loop {
            match session
                .events
                .recv()
                .await
                .expect("session event stream closed before permission request")
            {
                SessionEvent::Acp(AcpEvent::Request {
                    request_id,
                    request: acp::v1::AgentRequest::RequestPermissionRequest(permission_request),
                }) => {
                    assert!(
                        saw_prompting,
                        "Prompting must precede a delegated request from that prompt"
                    );
                    assert_eq!(permission_request.session_id, acp_session_id);
                    assert_eq!(permission_request.options.len(), 2);
                    return request_id;
                }
                SessionEvent::Nori(NoriEvent::SessionPhaseChanged(
                    nori_protocol::SessionPhase::Prompting { request_id },
                )) if request_id == prompt_request_id => saw_prompting = true,
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Ok(acp::v1::AgentResponse::PromptResponse(_)),
                }) if request_id == prompt_request_id => {
                    panic!("prompt completed before delegating its permission request");
                }
                SessionEvent::Nori(NoriEvent::RequestFailed(failure)) => {
                    panic!("permission prompt failed: {failure:?}");
                }
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("permission request should reach the embedder");

    session
        .handle
        .respond_to_agent(
            permission_request_id.clone(),
            Ok(acp::v1::ClientResponse::RequestPermissionResponse(
                acp::v1::RequestPermissionResponse::new(
                    acp::v1::RequestPermissionOutcome::Selected(
                        acp::v1::SelectedPermissionOutcome::new("allow"),
                    ),
                ),
            )),
        )
        .await
        .expect("respond to delegated permission request");

    let confirmation = tokio::time::timeout(Duration::from_secs(10), async {
        let mut confirmation = None;
        loop {
            match session
                .events
                .recv()
                .await
                .expect("session event stream closed before prompt completion")
            {
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(notification),
                )) => {
                    if let acp::v1::SessionUpdate::AgentMessageChunk(chunk) = notification.update
                        && let acp::v1::ContentBlock::Text(text) = chunk.content
                        && text.text.contains("Permission granted with option: allow")
                    {
                        confirmation = Some(text.text);
                    }
                }
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Ok(acp::v1::AgentResponse::PromptResponse(response)),
                }) if request_id == prompt_request_id => {
                    assert_eq!(response.stop_reason, acp::v1::StopReason::EndTurn);
                    return confirmation;
                }
                SessionEvent::Nori(NoriEvent::RequestFailed(failure)) => {
                    panic!("permission response failed: {failure:?}");
                }
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("permission response should let the agent finish");

    assert_eq!(
        confirmation.as_deref(),
        Some("Permission granted with option: allow")
    );

    let rejected_prompt_request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("mock:request-permission"),
        )])
        .await
        .expect("submit second permission prompt");
    let rejected_permission_request_id = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match session
                .events
                .recv()
                .await
                .expect("session event stream closed before second permission request")
            {
                SessionEvent::Acp(AcpEvent::Request {
                    request_id,
                    request: acp::v1::AgentRequest::RequestPermissionRequest(_),
                }) => return request_id,
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Ok(acp::v1::AgentResponse::PromptResponse(_)),
                }) if request_id == rejected_prompt_request_id => {
                    panic!("second prompt completed before delegating its permission request");
                }
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("second permission request should reach the embedder");
    session
        .handle
        .respond_to_agent(
            rejected_permission_request_id,
            Err(acp::v1::Error::invalid_params().data("denied by boundary test")),
        )
        .await
        .expect("send schema-native error response");

    let rejected_confirmation = tokio::time::timeout(Duration::from_secs(10), async {
        let mut rejected_confirmation = None;
        loop {
            match session
                .events
                .recv()
                .await
                .expect("session event stream closed before rejected prompt completion")
            {
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(notification),
                )) => {
                    if let acp::v1::SessionUpdate::AgentMessageChunk(chunk) = notification.update
                        && let acp::v1::ContentBlock::Text(text) = chunk.content
                        && text.text == "Permission request failed"
                    {
                        rejected_confirmation = Some(text.text);
                    }
                }
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Ok(acp::v1::AgentResponse::PromptResponse(response)),
                }) if request_id == rejected_prompt_request_id => {
                    assert_eq!(response.stop_reason, acp::v1::StopReason::EndTurn);
                    return rejected_confirmation;
                }
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("schema error should reach the agent without ending the session");
    assert_eq!(
        rejected_confirmation.as_deref(),
        Some("Permission request failed")
    );

    tokio::time::timeout(Duration::from_secs(10), session.handle.shutdown())
        .await
        .expect("shutdown should complete")
        .expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn typed_session_list_query_also_preserves_the_raw_acp_response() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_SUPPORT_SESSION_LIST", "1") };
    let _guard = EnvGuard("MOCK_AGENT_SUPPORT_SESSION_LIST");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if matches!(
                session.events.recv().await,
                Some(SessionEvent::Nori(NoriEvent::SessionStarted(_)))
            ) {
                break;
            }
        }
    })
    .await
    .expect("session bootstrap should complete");

    let sessions = session
        .handle
        .list_sessions(temp.path().to_path_buf())
        .await
        .expect("typed session list query should succeed");
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].session_id.to_string(), "mock-session-1");

    let raw_response = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match session
                .events
                .recv()
                .await
                .expect("session event stream closed before list response")
            {
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Ok(acp::v1::AgentResponse::ListSessionsResponse(response)),
                }) => return (request_id, response),
                SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
            }
        }
    })
    .await
    .expect("ACP list response should remain observable");
    assert!(!raw_response.0.to_string().is_empty());
    assert_eq!(raw_response.1.sessions, sessions);

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn close_returns_directly_then_ends_the_public_session_as_closed() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_SUPPORT_SESSION_CLOSE", "1") };
    let _guard = EnvGuard("MOCK_AGENT_SUPPORT_SESSION_CLOSE");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if matches!(
                session.events.recv().await,
                Some(SessionEvent::Nori(NoriEvent::SessionStarted(_)))
            ) {
                break;
            }
        }
    })
    .await
    .expect("session bootstrap should complete");

    session
        .handle
        .close_session()
        .await
        .expect("typed close should succeed");

    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("session event stream closed before terminal lifecycle event");
            let ended = matches!(event, SessionEvent::Nori(NoriEvent::SessionEnded(_)));
            events.push(event);
            if ended {
                return events;
            }
        }
    })
    .await
    .expect("close should end the public session");

    let close_response_index = events
        .iter()
        .position(|event| {
            matches!(
                event,
                SessionEvent::Acp(AcpEvent::Response {
                    response: Ok(acp::v1::AgentResponse::CloseSessionResponse(_)),
                    ..
                })
            )
        })
        .expect("raw ACP close response should remain observable");
    let (ended_index, ended) = events
        .iter()
        .enumerate()
        .find_map(|(index, event)| match event {
            SessionEvent::Nori(NoriEvent::SessionEnded(ended)) => Some((index, ended)),
            SessionEvent::Acp(_) | SessionEvent::Nori(_) => None,
        })
        .expect("close should emit its Nori lifecycle result");
    assert!(close_response_index < ended_index);
    assert_eq!(ended.reason, nori_protocol::SessionEndReason::Closed);

    let next_event = tokio::time::timeout(Duration::from_secs(2), session.events.recv())
        .await
        .expect("close should close the public event stream");
    assert!(next_event.is_none());
}

#[tokio::test]
#[serial]
async fn resumed_load_preserves_bootstrap_response_and_brackets_raw_replay() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1");
        std::env::set_var("MOCK_AGENT_LOAD_SESSION_NOTIFICATION_COUNT", "2");
    }
    let _load_guard = EnvGuard("MOCK_AGENT_SUPPORT_LOAD_SESSION");
    let _count_guard = EnvGuard("MOCK_AGENT_LOAD_SESSION_NOTIFICATION_COUNT");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: Some(SessionResume {
            acp_session_id: Some("existing-session".to_string()),
            transcript: None,
        }),
    });

    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        let mut saw_load_response = false;
        let mut saw_replay_finished = false;
        while !(saw_load_response && saw_replay_finished) {
            let event = session
                .events
                .recv()
                .await
                .expect("resume event stream closed");
            saw_load_response |= matches!(
                event,
                SessionEvent::Acp(AcpEvent::Response {
                    response: Ok(acp::v1::AgentResponse::LoadSessionResponse(_)),
                    ..
                })
            );
            saw_replay_finished |= matches!(event, SessionEvent::Nori(NoriEvent::ReplayFinished));
            events.push(event);
        }
        events
    })
    .await
    .expect("load replay should complete");

    let initialize_index = events
        .iter()
        .position(|event| {
            matches!(
                event,
                SessionEvent::Acp(AcpEvent::Response {
                    response: Ok(acp::v1::AgentResponse::InitializeResponse(_)),
                    ..
                })
            )
        })
        .expect("initialize response must survive resume bootstrap");
    let started_index = events
        .iter()
        .position(|event| matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_))))
        .expect("resumed session should start");
    assert!(initialize_index < started_index);

    let replay_started_index = events
        .iter()
        .position(|event| matches!(event, SessionEvent::Nori(NoriEvent::ReplayStarted(_))))
        .expect("replay should be bracketed");
    let replay_finished_index = events
        .iter()
        .position(|event| matches!(event, SessionEvent::Nori(NoriEvent::ReplayFinished)))
        .expect("replay should finish");
    let (load_response_index, load_request_id) = events
        .iter()
        .enumerate()
        .find_map(|(index, event)| match event {
            SessionEvent::Acp(AcpEvent::Response {
                request_id,
                response: Ok(acp::v1::AgentResponse::LoadSessionResponse(_)),
            }) => Some((index, request_id.clone())),
            SessionEvent::Acp(_) | SessionEvent::Nori(_) => None,
        })
        .expect("load response should remain observable");
    let loading_request_id = events.iter().find_map(|event| match event {
        SessionEvent::Nori(NoriEvent::SessionPhaseChanged(
            nori_protocol::SessionPhase::Loading { request_id },
        )) => Some(request_id.clone()),
        SessionEvent::Acp(_) | SessionEvent::Nori(_) => None,
    });
    assert_eq!(loading_request_id, Some(load_request_id));
    assert!(load_response_index < started_index);
    assert!(
        load_response_index < replay_started_index || load_response_index > replay_finished_index,
        "the current load response must not be labeled as historical replay"
    );
    let replay_notifications = events
        .iter()
        .enumerate()
        .filter(|(_, event)| {
            matches!(
                event,
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(_)
                ))
            )
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    assert_eq!(replay_notifications.len(), 2);
    assert!(
        replay_notifications
            .iter()
            .all(|index| replay_started_index < *index && *index < replay_finished_index)
    );

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn busy_agent_load_refusal_ends_the_session_instead_of_forking_from_the_transcript() {
    // SAFETY: this test is serialized with every other environment-mutating test.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1");
        std::env::set_var("MOCK_AGENT_LOAD_SESSION_BUSY", "1");
    }
    let _load_guard = EnvGuard("MOCK_AGENT_SUPPORT_LOAD_SESSION");
    let _busy_guard = EnvGuard("MOCK_AGENT_LOAD_SESSION_BUSY");
    let temp = tempfile::tempdir().expect("create session directory");
    let recorder = nori_harness::TranscriptRecorder::new(
        temp.path(),
        temp.path(),
        Some("mock-model".to_string()),
        "boundary-test",
        Some("busy-session".to_string()),
    )
    .await
    .expect("create local transcript");
    recorder
        .record_user_message("saved-user", "saved local user turn", Vec::new())
        .await
        .expect("record local user turn");
    recorder.flush().await.expect("flush local transcript");
    let transcript = nori_harness::TranscriptLoader::new(temp.path().to_path_buf())
        .load_transcript(recorder.project_id(), recorder.session_id())
        .await
        .expect("load local transcript");
    recorder.shutdown().await.expect("close local transcript");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: Some(SessionResume {
            acp_session_id: Some("busy-session".to_string()),
            transcript: Some(transcript),
        }),
    });

    let events = collect_until_session_ended(&mut session).await;

    assert!(
        events.iter().all(|event| !matches!(
            event,
            SessionEvent::Acp(AcpEvent::Response {
                response: Ok(acp::v1::AgentResponse::NewSessionResponse(_)),
                ..
            })
        )),
        "a busy agent must not be replaced by a new session replaying the transcript"
    );
    let ended_message = events.iter().find_map(|event| match event {
        SessionEvent::Nori(NoriEvent::SessionEnded(ended)) => ended.message.clone(),
        _ => None,
    });
    assert!(
        ended_message
            .as_deref()
            .is_some_and(|message| message.contains("try again")),
        "the session must end asking for a retry, got: {ended_message:?}"
    );
}

#[tokio::test]
#[serial]
async fn failed_load_preserves_response_order_and_separates_replay_sources() {
    // SAFETY: this test is serialized with every other environment-mutating test.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1");
        std::env::set_var("MOCK_AGENT_LOAD_SESSION_FAIL", "1");
        std::env::set_var("MOCK_AGENT_LOAD_SESSION_NOTIFICATION_COUNT", "2");
    }
    let _load_guard = EnvGuard("MOCK_AGENT_SUPPORT_LOAD_SESSION");
    let _fail_guard = EnvGuard("MOCK_AGENT_LOAD_SESSION_FAIL");
    let _count_guard = EnvGuard("MOCK_AGENT_LOAD_SESSION_NOTIFICATION_COUNT");
    let temp = tempfile::tempdir().expect("create session directory");
    let recorder = nori_harness::TranscriptRecorder::new(
        temp.path(),
        temp.path(),
        Some("mock-model".to_string()),
        "boundary-test",
        Some("missing-session".to_string()),
    )
    .await
    .expect("create fallback transcript");
    recorder
        .record_user_message("saved-user", "saved local user turn", Vec::new())
        .await
        .expect("record fallback user turn");
    recorder.flush().await.expect("flush fallback transcript");
    let transcript = nori_harness::TranscriptLoader::new(temp.path().to_path_buf())
        .load_transcript(recorder.project_id(), recorder.session_id())
        .await
        .expect("load fallback transcript");
    recorder
        .shutdown()
        .await
        .expect("close fallback transcript");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: Some(SessionResume {
            acp_session_id: Some("missing-session".to_string()),
            transcript: Some(transcript),
        }),
    });

    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        let mut replay_finished = 0;
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("fallback event stream closed");
            if matches!(event, SessionEvent::Nori(NoriEvent::ReplayFinished)) {
                replay_finished += 1;
            }
            events.push(event);
            if replay_finished == 2 {
                return events;
            }
        }
    })
    .await
    .expect("agent and transcript replay batches should finish");

    let failed_load_index = events
        .iter()
        .position(|event| {
            matches!(
                event,
                SessionEvent::Acp(AcpEvent::Response {
                    response: Err(_),
                    ..
                })
            )
        })
        .expect("failed load must remain a raw ACP response");
    let fallback_new_index = events
        .iter()
        .position(|event| {
            matches!(
                event,
                SessionEvent::Acp(AcpEvent::Response {
                    response: Ok(acp::v1::AgentResponse::NewSessionResponse(_)),
                    ..
                })
            )
        })
        .expect("fallback session/new response must remain observable");
    let started_index = events
        .iter()
        .position(|event| matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_))))
        .expect("fallback session should start");
    assert!(failed_load_index < fallback_new_index);
    assert!(fallback_new_index < started_index);

    let mut batches = Vec::new();
    let mut active_batch = None;
    for event in &events {
        match event {
            SessionEvent::Nori(NoriEvent::ReplayStarted(started)) => {
                assert!(active_batch.is_none(), "replay batches must not nest");
                active_batch = Some((started.source, Vec::new()));
            }
            SessionEvent::Acp(AcpEvent::Notification(
                acp::v1::AgentNotification::SessionNotification(notification),
            )) => {
                let (_, texts) = active_batch
                    .as_mut()
                    .expect("historical notifications must be inside replay markers");
                if let acp::v1::SessionUpdate::AgentMessageChunk(chunk) = &notification.update
                    && let acp::v1::ContentBlock::Text(text) = &chunk.content
                {
                    texts.push(text.text.clone());
                }
                if let acp::v1::SessionUpdate::UserMessageChunk(chunk) = &notification.update
                    && let acp::v1::ContentBlock::Text(text) = &chunk.content
                {
                    texts.push(text.text.clone());
                }
            }
            SessionEvent::Nori(NoriEvent::ReplayFinished) => {
                batches.push(active_batch.take().expect("ReplayFinished needs a batch"));
            }
            SessionEvent::Acp(_) | SessionEvent::Nori(_) => {}
        }
    }
    assert_eq!(
        batches,
        vec![
            (
                nori_protocol::ReplaySource::Agent,
                vec!["replay chunk 0".to_string(), "replay chunk 1".to_string()],
            ),
            (
                nori_protocol::ReplaySource::Transcript,
                vec!["saved local user turn".to_string()],
            ),
        ]
    );

    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn failed_load_without_transcript_does_not_start_a_replacement_session() {
    // SAFETY: this test is serialized with every other environment-mutating test.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_LOAD_SESSION", "1");
        std::env::set_var("MOCK_AGENT_LOAD_SESSION_FAIL", "1");
    }
    let _load_guard = EnvGuard("MOCK_AGENT_SUPPORT_LOAD_SESSION");
    let _fail_guard = EnvGuard("MOCK_AGENT_LOAD_SESSION_FAIL");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: Some(SessionResume {
            acp_session_id: Some("missing-session".to_string()),
            transcript: None,
        }),
    });

    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("resume event stream closed");
            let bootstrap_finished = matches!(
                event,
                SessionEvent::Nori(NoriEvent::SessionStarted(_) | NoriEvent::SessionEnded(_))
            );
            events.push(event);
            if bootstrap_finished {
                return events;
            }
        }
    })
    .await
    .expect("failed resume should finish bootstrap");

    assert!(
        events.iter().any(|event| matches!(
            event,
            SessionEvent::Acp(AcpEvent::Response {
                response: Err(_),
                ..
            })
        )),
        "the session/load error must remain visible"
    );
    assert!(
        events.iter().all(|event| !matches!(
            event,
            SessionEvent::Acp(AcpEvent::Response {
                response: Ok(acp::v1::AgentResponse::NewSessionResponse(_)),
                ..
            }) | SessionEvent::Nori(NoriEvent::SessionStarted(_))
        )),
        "a failed reattach without replayable history must not create a session"
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            SessionEvent::Nori(NoriEvent::SessionEnded(ended))
                if ended.reason == nori_protocol::SessionEndReason::SpawnFailed
        )),
        "the failed reattach must end instead of silently starting over"
    );
}

#[tokio::test]
#[serial]
async fn prompt_error_emits_a_correlated_classified_request_failure() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_PROMPT_FAIL", "1") };
    let _guard = EnvGuard("MOCK_AGENT_PROMPT_FAIL");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    loop {
        if matches!(
            session.events.recv().await,
            Some(SessionEvent::Nori(NoriEvent::SessionStarted(_)))
        ) {
            break;
        }
    }
    let prompt_request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("fail this prompt"),
        )])
        .await
        .expect("transport should assign the prompt ID before the agent responds");

    let (raw_error, failure) = tokio::time::timeout(Duration::from_secs(10), async {
        let mut raw_error = None;
        let mut failure = None;
        let mut saw_prompting = false;
        while raw_error.is_none() || failure.is_none() {
            match session
                .events
                .recv()
                .await
                .expect("session event stream closed during prompt failure")
            {
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Err(error),
                }) if request_id == prompt_request_id => {
                    assert!(saw_prompting, "Prompting must precede the raw prompt error");
                    raw_error = Some(error);
                }
                SessionEvent::Nori(NoriEvent::RequestFailed(request_failure))
                    if request_failure.request_id.as_ref() == Some(&prompt_request_id) =>
                {
                    assert!(
                        saw_prompting,
                        "Prompting must precede the classified prompt failure"
                    );
                    failure = Some(request_failure)
                }
                SessionEvent::Nori(NoriEvent::SessionPhaseChanged(
                    nori_protocol::SessionPhase::Prompting { request_id },
                )) if request_id == prompt_request_id => saw_prompting = true,
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Ok(acp::v1::AgentResponse::PromptResponse(response)),
                }) if request_id == prompt_request_id => {
                    panic!("failing prompt unexpectedly completed: {response:?}")
                }
                _ => {}
            }
        }
        (
            raw_error.expect("raw ACP error"),
            failure.expect("request failure"),
        )
    })
    .await
    .expect("prompt failure should publish both protocol and lifecycle events");

    assert_eq!(
        raw_error.code,
        nori_protocol::acp::v1::ErrorCode::from(-32001)
    );
    assert_eq!(failure.request_id.as_ref(), Some(&prompt_request_id));
    assert_eq!(failure.kind, nori_protocol::RequestFailureKind::Fatal);
    assert!(
        failure.message.contains(&raw_error.message),
        "classified failure should retain the agent's message: {failure:?}"
    );

    session.handle.shutdown().await.expect("shutdown session");
}

/// Clients stop listening to a turn once it is reported failed or idle, so
/// everything the agent sent for the turn has to come first.
#[tokio::test]
#[serial]
async fn a_failed_turn_reports_the_agents_text_then_the_failure_then_idle() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_PROMPT_ERROR_TEXT", "Almost done.") };
    let _guard = EnvGuard("MOCK_AGENT_PROMPT_ERROR_TEXT");
    let temp = tempfile::tempdir().expect("create session directory");
    let hook = temp.path().join("slow-hook.sh");
    let hook_ran = temp.path().join("hook-ran");
    std::fs::write(
        &hook,
        format!("touch '{}'\nsleep 0.5\n", hook_ran.display()),
    )
    .expect("write hook");
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(NoriConfig {
            active_agent: "mock-model".to_string(),
            cwd: temp.path().to_path_buf(),
            nori_home: temp.path().to_path_buf(),
            post_user_prompt_hooks: vec![hook],
            ..Default::default()
        }),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });
    let prompt = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new(
                r#"mock:prompt-error {"code":-32603,"message":"Internal error","data":"No key found"}"#,
            ),
        )])
        .await
        .expect("the prompt reaches the agent");

    let order = tokio::time::timeout(Duration::from_secs(10), async {
        let mut order = Vec::new();
        let mut prompting = false;
        loop {
            match session.events.recv().await.expect("session event stream") {
                SessionEvent::Nori(NoriEvent::SessionPhaseChanged(
                    nori_protocol::SessionPhase::Prompting { .. },
                )) => prompting = true,
                SessionEvent::Acp(AcpEvent::Notification(
                    acp::v1::AgentNotification::SessionNotification(notification),
                )) => {
                    if let acp::v1::SessionUpdate::AgentMessageChunk(chunk) = notification.update
                        && let acp::v1::ContentBlock::Text(text) = chunk.content
                    {
                        order.push(format!("agent text: {}", text.text));
                    }
                }
                SessionEvent::Acp(AcpEvent::Response {
                    request_id,
                    response: Err(_),
                }) if request_id == prompt => order.push("agent error".to_string()),
                SessionEvent::Nori(NoriEvent::RequestFailed(failure)) => {
                    assert_eq!(failure.request_id.as_ref(), Some(&prompt));
                    order.push("turn failed".to_string());
                }
                SessionEvent::Nori(NoriEvent::SessionPhaseChanged(
                    nori_protocol::SessionPhase::Idle,
                )) if prompting => {
                    order.push("idle".to_string());
                    return order;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("the failed turn ends");

    assert!(hook_ran.exists(), "the slow hook must run during the turn");
    assert_eq!(
        order,
        [
            "agent text: Almost done.",
            "agent error",
            "turn failed",
            "idle"
        ]
    );
    session.handle.shutdown().await.expect("shutdown session");
}

#[tokio::test]
#[serial]
async fn child_loss_correlates_request_failure_with_the_active_wire_prompt() {
    // SAFETY: tests that mutate the mock-agent environment run serially.
    unsafe { std::env::set_var("MOCK_AGENT_EXIT_DURING_PROMPT", "1") };
    let _guard = EnvGuard("MOCK_AGENT_EXIT_DURING_PROMPT");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });

    loop {
        if matches!(
            session.events.recv().await,
            Some(SessionEvent::Nori(NoriEvent::SessionStarted(_)))
        ) {
            break;
        }
    }
    let prompt_request_id = session
        .handle
        .prompt(vec![acp::v1::ContentBlock::Text(
            acp::v1::TextContent::new("exit during this prompt"),
        )])
        .await
        .expect("transport should assign the prompt ID before the child exits");
    let events = collect_until_session_ended(&mut session).await;
    let failure = events
        .iter()
        .find_map(|event| match event {
            SessionEvent::Nori(NoriEvent::RequestFailed(failure)) => Some(failure),
            SessionEvent::Acp(_) | SessionEvent::Nori(_) => None,
        })
        .expect("child loss should fail the active prompt");
    assert_eq!(failure.request_id.as_ref(), Some(&prompt_request_id));
    assert!(matches!(
        events.last(),
        Some(SessionEvent::Nori(NoriEvent::SessionEnded(ended)))
            if ended.reason == nori_protocol::SessionEndReason::ConnectionLost
    ));
}

/// Start a mock session, ask it to switch model, and return the refusal as
/// the caller sees it.
#[expect(
    clippy::expect_used,
    reason = "focused failures for a session that does not start or refuse"
)]
async fn refused_model_change(refusal_json: &str) -> String {
    unsafe { std::env::set_var("MOCK_AGENT_CONFIG_REFUSAL_JSON", refusal_json) };
    let _guard = EnvGuard("MOCK_AGENT_CONFIG_REFUSAL_JSON");
    let temp = tempfile::tempdir().expect("create session directory");
    let config = NoriConfig {
        active_agent: "mock-model".to_string(),
        cwd: temp.path().to_path_buf(),
        nori_home: temp.path().to_path_buf(),
        ..Default::default()
    };
    let mut session = launch_session(SessionLaunchSpec {
        config: Arc::new(config),
        cli_version: "boundary-test".to_string(),
        session_context: None,
        initial_context: None,
        resume: None,
    });
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let event = session
                .events
                .recv()
                .await
                .expect("setup event stream closed");
            if matches!(event, SessionEvent::Nori(NoriEvent::SessionStarted(_))) {
                return;
            }
        }
    })
    .await
    .expect("session should start");
    let error = session
        .handle
        .set_session_config_option("model".to_string(), "mock-model-fast".to_string())
        .await
        .expect_err("the mock refuses the change");
    session.handle.shutdown().await.expect("shutdown session");
    // The chain as printed with `{:#}` must read the same as the top error.
    assert_eq!(format!("{error:#}"), error.to_string());
    error.to_string()
}

#[tokio::test]
#[serial]
async fn a_refused_config_change_reads_as_the_agents_reason() {
    assert_eq!(
        refused_model_change(
            r#"{"code":-32603,"message":"Internal error","data":{"details":"Rate limit reached for synthetic-fast; try again in 20s"}}"#
        )
        .await,
        "Rate limit reached for synthetic-fast; try again in 20s"
    );
    assert_eq!(
        refused_model_change(
            r#"{"code":-32602,"message":"Model synthetic-fast needs a paid plan","data":"Upgrade at example.test/plans"}"#
        )
        .await,
        "Model synthetic-fast needs a paid plan: Upgrade at example.test/plans"
    );
}

#[tokio::test]
#[serial]
async fn a_refusal_without_a_reason_says_so() {
    assert_eq!(
        refused_model_change(r#"{"code":-32603,"message":""}"#).await,
        "the agent gave no reason (error -32603)"
    );
    assert_eq!(
        refused_model_change(r#"{"code":-32603,"message":"Internal error"}"#).await,
        "the agent gave no reason (error -32603)"
    );
}
