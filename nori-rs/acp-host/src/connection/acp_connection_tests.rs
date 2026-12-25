use std::sync::Arc;

use super::ConnectionEvent;
use super::DelegatedRequest;
use super::acp_connection::AcpConnection;
use nori_protocol::acp::v1 as acp;
use pretty_assertions::assert_eq;
use serde_json::Value;
use serial_test::serial;
use tempfile::tempdir;

/// Helper: get the mock agent config and skip if binary is not built.
fn mock_agent_config() -> Option<crate::registry::AcpAgentConfig> {
    let config = crate::registry::get_agent_config("mock-model").ok()?;
    if !std::path::Path::new(&config.command).exists() {
        eprintln!(
            "Skipping test: mock_acp_agent not found at {}",
            config.command
        );
        return None;
    }
    Some(config)
}

async fn recv_approval_request(
    event_rx: &mut tokio::sync::mpsc::Receiver<ConnectionEvent>,
) -> DelegatedRequest {
    loop {
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), event_rx.recv())
            .await
            .expect("Approval request should arrive within 5s")
            .expect("Event channel should not be closed");

        if let ConnectionEvent::DelegatedRequest(approval) = event {
            return approval;
        }
    }
}

async fn recv_agent_message_text(
    event_rx: &mut tokio::sync::mpsc::Receiver<ConnectionEvent>,
) -> String {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let event = event_rx
                .recv()
                .await
                .expect("Event channel should stay open");
            if let ConnectionEvent::SessionUpdate(acp::SessionUpdate::AgentMessageChunk(chunk)) =
                event
                && let acp::ContentBlock::Text(text) = chunk.content
            {
                return text.text;
            }
        }
    })
    .await
    .expect("Agent message should arrive within 5s")
}

fn approve_request(approval: DelegatedRequest) {
    let acp::AgentRequest::RequestPermissionRequest(request) = approval.request else {
        panic!("expected a permission request");
    };
    let option_id = request
        .options
        .first()
        .expect("permission request should have an option")
        .option_id
        .clone();
    let response = acp::RequestPermissionResponse::new(acp::RequestPermissionOutcome::Selected(
        acp::SelectedPermissionOutcome::new(option_id),
    ));
    let _ = approval
        .response_tx
        .send(Ok(acp::ClientResponse::RequestPermissionResponse(response)));
}

async fn drive_logged_prompt(
    config: &crate::registry::AcpAgentConfig,
    cwd: &std::path::Path,
    proxy: nori_config::AcpProxyConfig,
) {
    let conn = AcpConnection::spawn(config, cwd, proxy)
        .await
        .expect("spawn logged connection");
    let session_id = conn
        .create_session(cwd, vec![])
        .await
        .expect("create session");
    conn.prompt(
        session_id,
        vec![acp::ContentBlock::Text(acp::TextContent::new("Hello"))],
    )
    .await
    .expect("prompt");
    conn.shutdown().await;
}

fn read_wire_log(path: &std::path::Path) -> Vec<Value> {
    let content = std::fs::read_to_string(path).expect("read wire log");
    content
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("wire log line is json"))
        .collect()
}

/// Test that AcpConnection can spawn a mock agent, perform the initialization
/// handshake, and return a working connection. After spawn, the connection
/// should be able to create a session (proving the transport is alive).
#[tokio::test]
#[serial]
async fn test_spawn_and_create_session() {
    let Some(config) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("Failed to spawn AcpConnection");

    // Verify the connection is functional by creating a session.
    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create_session should succeed on a live connection");

    // Session ID should be a valid non-empty string (mock agent uses incrementing IDs).
    assert!(
        !session_id.to_string().is_empty(),
        "Session ID should be non-empty"
    );
}

#[tokio::test]
#[serial]
async fn test_proxy_logging_records_one_wire_log_per_child_subprocess() {
    let Some(config) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");
    let proxy = nori_config::AcpProxyConfig {
        enabled: true,
        log_dir: temp_dir.path().join("acp-wire"),
    };

    drive_logged_prompt(&config, temp_dir.path(), proxy.clone()).await;
    drive_logged_prompt(&config, temp_dir.path(), proxy.clone()).await;

    let mut log_paths = std::fs::read_dir(&proxy.log_dir)
        .expect("wire log dir exists")
        .map(|entry| entry.expect("wire log entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect::<Vec<_>>();
    log_paths.sort();

    assert_eq!(
        log_paths.len(),
        2,
        "expected one JSONL wire log per spawned ACP child subprocess"
    );

    for path in log_paths {
        let records = read_wire_log(&path);
        assert!(
            records.iter().any(|record| {
                record["direction"] == "client_to_agent"
                    && record["message"]["method"] == "initialize"
            }),
            "expected client initialize request in {path:?}: {records:#?}"
        );
        assert!(
            records.iter().any(|record| {
                record["direction"] == "client_to_agent"
                    && record["message"]["method"] == "session/prompt"
            }),
            "expected client prompt request in {path:?}: {records:#?}"
        );
        assert!(
            records.iter().any(|record| {
                record["direction"] == "agent_to_client"
                    && record["message"]["method"] == "session/update"
            }),
            "expected agent session/update notification in {path:?}: {records:#?}"
        );
    }
}

/// Test the full prompt lifecycle: spawn -> create session -> prompt -> receive
/// text updates -> get stop reason.
#[tokio::test]
#[serial]
async fn test_prompt_receives_text_updates() {
    let Some(config) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");

    let mut conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");

    let mut event_rx = conn.take_event_receiver();

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let prompt = vec![acp::ContentBlock::Text(acp::TextContent::new("Hello"))];

    let stop_reason = conn.prompt(session_id, prompt).await.expect("prompt");

    // Collect all text messages from the ordered event inbox.
    let mut messages = Vec::new();
    while let Ok(event) = event_rx.try_recv() {
        if let ConnectionEvent::SessionUpdate(acp::SessionUpdate::AgentMessageChunk(chunk)) = event
            && let acp::ContentBlock::Text(text) = chunk.content
        {
            messages.push(text.text);
        }
    }

    // Mock agent sends "Test message 1" and "Test message 2" by default.
    assert!(
        !messages.is_empty(),
        "Should have received at least one text message"
    );
    assert!(
        messages.iter().any(|m| m.contains("Test message")),
        "Should contain 'Test message', got: {messages:?}"
    );
    assert_eq!(stop_reason, acp::StopReason::EndTurn);
}

/// Test that the connection exposes one ordered event inbox for prompt updates.
#[tokio::test]
#[serial]
async fn test_event_receiver_forwards_session_updates() {
    let Some(config) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");

    let mut conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");
    let mut event_rx = conn.take_event_receiver();

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let prompt = vec![acp::ContentBlock::Text(acp::TextContent::new("Hello"))];
    let stop_reason = conn.prompt(session_id, prompt).await.expect("prompt");

    let mut messages = Vec::new();
    while let Ok(event) = event_rx.try_recv() {
        if let ConnectionEvent::SessionUpdate(acp::SessionUpdate::AgentMessageChunk(chunk)) = event
            && let acp::ContentBlock::Text(text) = chunk.content
        {
            messages.push(text.text);
        }
    }

    assert_eq!(stop_reason, acp::StopReason::EndTurn);
    assert!(
        messages.iter().any(|m| m.contains("Test message")),
        "Should contain prompt text updates from the ordered inbox, got: {messages:?}"
    );
}

#[tokio::test]
#[serial]
async fn test_tool_call_prompt_delivers_final_text_update() {
    use std::time::Duration;

    let Some(mut config) = mock_agent_config() else {
        return;
    };
    config
        .env
        .insert("MOCK_AGENT_SEND_TOOL_CALL".to_string(), "1".to_string());

    let temp_dir = tempdir().expect("temp dir");

    let mut conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");

    let mut event_rx = conn.take_event_receiver();

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let prompt = vec![acp::ContentBlock::Text(acp::TextContent::new(
        "Do a tool call",
    ))];

    let stop_reason = conn.prompt(session_id, prompt).await.expect("prompt");

    let mut saw_final_text = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_millis(200), event_rx.recv()).await {
            Ok(Some(ConnectionEvent::SessionUpdate(acp::SessionUpdate::AgentMessageChunk(
                chunk,
            )))) => {
                if let acp::ContentBlock::Text(text) = chunk.content
                    && text.text.contains("Tool call completed successfully.")
                {
                    saw_final_text = true;
                    break;
                }
            }
            Ok(Some(_)) => continue,
            Ok(None) => break,
            Err(_) => continue,
        }
    }

    assert_eq!(stop_reason, acp::StopReason::EndTurn);
    assert!(
        saw_final_text,
        "expected tool-call prompt to deliver final assistant text update"
    );
}

#[tokio::test]
#[serial]
async fn test_session_config_options_after_session_creation() {
    let Some(config) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");

    let _session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let config_options = conn.config_options();
    let option_names = config_options
        .iter()
        .map(|option| option.name.as_str())
        .collect::<Vec<_>>();

    assert_eq!(option_names, vec!["Model", "Thought Level"]);
}

#[tokio::test]
#[serial]
async fn test_set_session_config_option_replaces_connection_state() {
    let Some(config) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    conn.set_config_option(&session_id, "model", "mock-model-fast")
        .await
        .expect("set config option");

    let config_options = conn.config_options();
    let option_names = config_options
        .iter()
        .map(|option| option.name.as_str())
        .collect::<Vec<_>>();

    assert_eq!(option_names, vec!["Model", "Speed"]);
}

/// Test that approval requests flow through the ordered event inbox and the
/// prompt completes after the approval response is sent back.
#[tokio::test]
#[serial]
async fn test_approval_receiver_forwards_requests() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };

    // MOCK_AGENT_REQUEST_PERMISSION triggers the approval flow in the mock agent.
    config
        .env
        .insert("MOCK_AGENT_REQUEST_PERMISSION".to_string(), "1".to_string());

    let temp_dir = tempdir().expect("temp dir");

    let mut conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");

    let mut event_rx = conn.take_event_receiver();

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let prompt = vec![acp::ContentBlock::Text(acp::TextContent::new(
        "do something",
    ))];

    // Drive the prompt concurrently with approval handling.
    // The prompt will block until the approval response is sent.
    let conn = Arc::new(conn);
    let conn_for_prompt = Arc::clone(&conn);
    let prompt_handle =
        tokio::spawn(async move { conn_for_prompt.prompt(session_id, prompt).await });

    let approval = recv_approval_request(&mut event_rx).await;

    approve_request(approval);

    // The prompt should complete (either normally or error) after approval.
    let result = tokio::time::timeout(std::time::Duration::from_secs(10), prompt_handle)
        .await
        .expect("Prompt should complete within 10s after approval")
        .expect("Prompt task should not panic");

    assert!(
        result.is_ok(),
        "Prompt should succeed after approval: {:?}",
        result.err()
    );
}

/// Test that session updates and approval requests share one ordered inbox.
#[tokio::test]
#[serial]
async fn test_event_receiver_preserves_update_then_approval_order() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };
    config
        .env
        .insert("MOCK_AGENT_REQUEST_PERMISSION".to_string(), "1".to_string());

    let temp_dir = tempdir().expect("temp dir");

    let mut conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");
    let mut event_rx = conn.take_event_receiver();

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let prompt = vec![acp::ContentBlock::Text(acp::TextContent::new(
        "do something",
    ))];

    let conn = Arc::new(conn);
    let conn_for_prompt = Arc::clone(&conn);
    let prompt_handle =
        tokio::spawn(async move { conn_for_prompt.prompt(session_id, prompt).await });

    let mut saw_agent_message = false;
    let approval = loop {
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), event_rx.recv())
            .await
            .expect("expected approval event within timeout")
            .expect("event channel should stay open");

        match event {
            ConnectionEvent::SessionUpdate(acp::SessionUpdate::AgentMessageChunk(_)) => {
                saw_agent_message = true;
            }
            ConnectionEvent::DelegatedRequest(approval) => break approval,
            ConnectionEvent::Acp(_)
            | ConnectionEvent::SessionClosed
            | ConnectionEvent::SessionUpdate(_)
            | ConnectionEvent::ChildExited { .. } => {}
        }
    };

    assert!(
        saw_agent_message,
        "expected prompt updates to remain ordered ahead of the approval request"
    );
    approve_request(approval);

    let result = tokio::time::timeout(std::time::Duration::from_secs(10), prompt_handle)
        .await
        .expect("Prompt should complete within 10s after approval")
        .expect("Prompt task should not panic");

    assert!(
        result.is_ok(),
        "Prompt should succeed after approval: {:?}",
        result.err()
    );
}

/// Test that CODEX_HOME is NOT inherited by the spawned agent subprocess.
/// This prevents third-party agents from reading Nori-specific config.
#[tokio::test]
#[serial]
async fn test_codex_home_not_inherited() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };

    // Set CODEX_HOME in current process
    struct EnvGuard(Option<String>);
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match &self.0 {
                Some(val) => unsafe { std::env::set_var("CODEX_HOME", val) },
                None => unsafe { std::env::remove_var("CODEX_HOME") },
            }
        }
    }
    let _guard = EnvGuard(std::env::var("CODEX_HOME").ok());
    unsafe {
        std::env::set_var("CODEX_HOME", "/tmp/fake-nori-home");
    }

    // MOCK_AGENT_ECHO_ENV tells the mock agent to echo the named env var's value.
    config
        .env
        .insert("MOCK_AGENT_ECHO_ENV".to_string(), "CODEX_HOME".to_string());

    let temp_dir = tempdir().expect("temp dir");

    let mut conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");

    let mut event_rx = conn.take_event_receiver();

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let prompt = vec![acp::ContentBlock::Text(acp::TextContent::new("check env"))];

    conn.prompt(session_id, prompt).await.expect("prompt");

    let mut messages = Vec::new();
    while let Ok(event) = event_rx.try_recv() {
        if let ConnectionEvent::SessionUpdate(acp::SessionUpdate::AgentMessageChunk(chunk)) = event
            && let acp::ContentBlock::Text(text) = chunk.content
        {
            messages.push(text.text);
        }
    }

    let combined = messages.join("");
    assert!(
        combined.contains("ENV:CODEX_HOME=<unset>"),
        "CODEX_HOME should NOT be inherited, but agent saw: {combined}"
    );
}

/// Test that dropping AcpConnection kills the agent subprocess.
/// We verify this by spawning with MOCK_AGENT_STREAM_UNTIL_CANCEL (which
/// streams indefinitely), starting a prompt, then dropping the connection.
/// The test has a timeout — if drop doesn't kill the subprocess, we'd hang.
#[tokio::test]
#[serial]
async fn test_drop_kills_subprocess() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };

    // The agent will stream indefinitely until cancelled or killed.
    config.env.insert(
        "MOCK_AGENT_STREAM_UNTIL_CANCEL".to_string(),
        "1".to_string(),
    );

    let temp_dir = tempdir().expect("temp dir");

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let prompt = vec![acp::ContentBlock::Text(acp::TextContent::new("stream"))];

    // Start a prompt that will stream forever
    let conn = Arc::new(conn);
    let conn_for_prompt = Arc::clone(&conn);
    let prompt_handle = tokio::spawn(async move {
        let _ = conn_for_prompt.prompt(session_id, prompt).await;
    });

    // Give the prompt time to start streaming
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // Drop our reference to the connection. When the last Arc ref (inside the
    // prompt task) is dropped after the task is aborted/errors, the subprocess
    // should be killed.
    drop(conn);
    prompt_handle.abort();

    // If drop didn't kill the subprocess, this would hang waiting for the
    // prompt to complete. The test timeout will catch this.
}

/// Test that cancel works during an active prompt: the agent stops streaming
/// and returns a Cancelled stop reason.
#[tokio::test]
#[serial]
async fn test_cancel_during_prompt() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };

    // MOCK_AGENT_STREAM_UNTIL_CANCEL makes the agent stream until it gets
    // a cancel notification, then return StopReason::Cancelled.
    config.env.insert(
        "MOCK_AGENT_STREAM_UNTIL_CANCEL".to_string(),
        "1".to_string(),
    );

    let temp_dir = tempdir().expect("temp dir");

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let conn = Arc::new(conn);

    let prompt = vec![acp::ContentBlock::Text(acp::TextContent::new("stream"))];

    // Start the prompt in a background task
    let conn_for_prompt = Arc::clone(&conn);
    let sid = session_id.clone();
    let prompt_task = tokio::spawn(async move { conn_for_prompt.prompt(sid, prompt).await });

    // Give the prompt time to start streaming
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    // Cancel the prompt
    conn.cancel(&session_id)
        .await
        .expect("cancel should succeed");

    // The prompt should complete with Cancelled stop reason
    let result = tokio::time::timeout(std::time::Duration::from_secs(5), prompt_task)
        .await
        .expect("Prompt should complete within 5s after cancel")
        .expect("Prompt task should not panic");
    let stop_reason = result.expect("Prompt should not error after cancel");

    assert_eq!(
        stop_reason,
        acp::StopReason::Cancelled,
        "Stop reason should be Cancelled after cancel"
    );
}

/// Test that a new prompt still receives updates after the previous prompt
/// was cancelled. This covers the user-visible regression where the old
/// prompt's stale cleanup could break the new prompt's update channel.
#[tokio::test]
#[serial]
async fn test_sequential_prompt_after_cancel_receives_response() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };
    config.env.insert(
        "MOCK_AGENT_STREAM_UNTIL_CANCEL".to_string(),
        "1".to_string(),
    );

    let temp_dir = tempdir().expect("temp dir");

    let mut conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");
    let mut event_rx = conn.take_event_receiver();

    let session_id = conn
        .create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");
    let conn = Arc::new(conn);

    let prompt1 = vec![acp::ContentBlock::Text(acp::TextContent::new("hello"))];
    let conn_for_prompt1 = Arc::clone(&conn);
    let session_id_for_prompt1 = session_id.clone();
    let prompt1_task = tokio::spawn(async move {
        conn_for_prompt1
            .prompt(session_id_for_prompt1, prompt1)
            .await
    });

    let first_update = recv_agent_message_text(&mut event_rx).await;
    assert!(!first_update.is_empty());

    conn.cancel(&session_id)
        .await
        .expect("prompt 1 cancel should succeed");

    let stop_reason_1 = tokio::time::timeout(std::time::Duration::from_secs(5), prompt1_task)
        .await
        .expect("Prompt 1 should complete within 5s after cancel")
        .expect("Prompt 1 task should not panic")
        .expect("Prompt 1 should not error after cancel");
    assert_eq!(stop_reason_1, acp::StopReason::Cancelled);

    while tokio::time::timeout(std::time::Duration::from_millis(100), event_rx.recv())
        .await
        .is_ok()
    {}

    let prompt2 = vec![acp::ContentBlock::Text(acp::TextContent::new(
        "hello again",
    ))];
    let conn_for_prompt2 = Arc::clone(&conn);
    let session_id_for_prompt2 = session_id.clone();
    let prompt2_task = tokio::spawn(async move {
        conn_for_prompt2
            .prompt(session_id_for_prompt2, prompt2)
            .await
    });

    let second_text = recv_agent_message_text(&mut event_rx).await;
    assert!(
        !second_text.is_empty(),
        "Prompt 2 should receive non-empty text updates after cancel"
    );

    conn.cancel(&session_id)
        .await
        .expect("prompt 2 cancel should succeed");

    let stop_reason_2 = tokio::time::timeout(std::time::Duration::from_secs(5), prompt2_task)
        .await
        .expect("Prompt 2 should complete within 5s after cancel")
        .expect("Prompt 2 task should not panic")
        .expect("Prompt 2 should not error after cancel");
    assert_eq!(stop_reason_2, acp::StopReason::Cancelled);
}

// ============================================================================
// Child lifecycle: graceful teardown, exit detection, stderr surfacing
// ============================================================================

/// Write an executable shell script into `dir` and return an agent config
/// that spawns it.
fn script_agent_config(dir: &std::path::Path, body: &str) -> crate::registry::AcpAgentConfig {
    let script = dir.join("script-agent.sh");
    std::fs::write(&script, body).expect("write script agent");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod script agent");
    }
    // Run the shebang's interpreter rather than the script itself: exec'ing a
    // file written moments ago can fail with ETXTBSY while another test
    // thread forks with it still open.
    let mut interpreter = body
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("#!"))
        .expect("script agents start with a shebang")
        .split_whitespace()
        .map(str::to_string);
    let command = interpreter.next().expect("shebang names an interpreter");
    let args = interpreter
        .chain([script.to_string_lossy().to_string()])
        .collect();
    crate::registry::AcpAgentConfig {
        owned_runtime: None,
        launch: Default::default(),
        token_provider: None,
        agent: crate::registry::AgentKind::ClaudeCode, // placeholder, like custom agents
        builtin_kind: None,
        provider_slug: "script-agent".to_string(),
        command,
        args,
        env: std::collections::HashMap::new(),
        provider_info: crate::registry::AcpProviderInfo::default(),
        auth_hint: "run: script-agent login".to_string(),
        display_name: "Script Agent".to_string(),
        install_hint: "none".to_string(),
        model_injection: crate::registry::ModelInjection::None,
        download_notice: None,
    }
}

#[cfg(unix)]
fn process_is_running(pid: libc::pid_t) -> bool {
    let exists = unsafe { libc::kill(pid, 0) } == 0
        || std::io::Error::last_os_error().kind() == std::io::ErrorKind::PermissionDenied;
    if !exists {
        return false;
    }

    std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .is_none_or(|output| {
            !String::from_utf8_lossy(&output.stdout)
                .trim_start()
                .starts_with('Z')
        })
}

#[cfg(unix)]
async fn wait_for_process_to_stop(pid: libc::pid_t) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if !process_is_running(pid) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Cancelling `spawn` during the initialization handshake must still kill and
/// reap the child that has already been moved into the exit watcher.
#[tokio::test]
#[cfg(unix)]
async fn test_cancelled_spawn_reaps_child_during_initialization() {
    let temp_dir = tempdir().expect("temp dir");
    let pidfile = temp_dir.path().join("pid");
    let config = script_agent_config(
        temp_dir.path(),
        &format!(
            "#!/bin/sh\necho $$ > '{pidfile}'\nsleep 600\n",
            pidfile = pidfile.display(),
        ),
    );
    let cwd = temp_dir.path().to_path_buf();
    let spawn = tokio::spawn(async move {
        AcpConnection::spawn(&config, &cwd, nori_config::AcpProxyConfig::disabled()).await
    });

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !pidfile.exists() {
            assert!(
                !spawn.is_finished(),
                "spawn ended before the script agent started"
            );
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("script agent should record its pid during initialization");
    let pid = std::fs::read_to_string(&pidfile)
        .expect("read pid")
        .trim()
        .parse()
        .expect("pid parses");

    spawn.abort();
    let _ = spawn.await;

    assert!(
        wait_for_process_to_stop(pid).await,
        "child {pid} survived cancellation of the initialization handshake"
    );
}

/// Shutdown must close the child's stdin and wait for it to exit on its own —
/// not SIGKILL the process group. The script writes a marker after the mock
/// agent exits (which it does on stdin EOF); a killed group never writes it.
#[tokio::test]
async fn test_shutdown_closes_stdin_and_waits_for_child_exit() {
    let Some(mock) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");
    let marker = temp_dir.path().join("released");
    let config = script_agent_config(
        temp_dir.path(),
        &format!(
            "#!/bin/sh\n'{mock}'\necho done > '{marker}'\n",
            mock = mock.command,
            marker = marker.display(),
        ),
    );

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn script agent");
    conn.create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    conn.shutdown().await;

    // shutdown waited for the child, so the post-EOF marker must exist
    // (allow a brief fs delay).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !marker.exists() && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        marker.exists(),
        "child must get stdin EOF and finish its cleanup before being reaped; \
         a missing marker means shutdown killed the process group immediately"
    );
}

/// A cooperative agent can still leave a server or tool subprocess behind.
/// The watcher must preserve the exited group leader until it has killed that
/// descendant, then reap the leader and complete shutdown.
#[tokio::test]
#[cfg(unix)]
async fn test_shutdown_sweeps_descendant_after_group_leader_exits() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");
    let descendant_pidfile = temp_dir.path().join("descendant-pid");
    config.env.insert(
        "MOCK_AGENT_DESCENDANT_PID_FILE".to_string(),
        descendant_pidfile.to_string_lossy().into_owned(),
    );

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn script agent");
    conn.create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    conn.shutdown().await;

    let descendant_pid: libc::pid_t = std::fs::read_to_string(&descendant_pidfile)
        .expect("mock agent should record its descendant pid before exiting")
        .trim()
        .parse()
        .expect("descendant pid parses");
    assert!(
        wait_for_process_to_stop(descendant_pid).await,
        "descendant process {descendant_pid} remained running after its ACP group leader exited"
    );
}

/// A child that ignores stdin EOF is killed after the grace period — shutdown
/// must wait out the full grace first (not kill instantly), must not hang
/// forever, and the child must actually die.
#[tokio::test]
#[cfg(unix)]
async fn test_shutdown_kills_child_that_outlives_grace() {
    let Some(mock) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");
    let pidfile = temp_dir.path().join("pid");
    let config = script_agent_config(
        temp_dir.path(),
        &format!(
            "#!/bin/sh\necho $$ > '{pidfile}'\n'{mock}'\nsleep 600\n",
            mock = mock.command,
            pidfile = pidfile.display(),
        ),
    );

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn script agent");
    conn.create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");

    let start = std::time::Instant::now();
    conn.shutdown_with_grace(std::time::Duration::from_millis(300))
        .await;
    assert!(
        start.elapsed() >= std::time::Duration::from_millis(300),
        "shutdown must give the child the full grace period before killing, took {:?}",
        start.elapsed()
    );
    assert!(
        start.elapsed() < std::time::Duration::from_secs(5),
        "shutdown must not wait for a hung child beyond the grace period"
    );

    let pid: i32 = std::fs::read_to_string(&pidfile)
        .expect("script should have written its pid")
        .trim()
        .parse()
        .expect("pid parses");
    assert!(
        wait_for_process_to_stop(pid).await,
        "the hung child (pid {pid}) must stop after the grace period"
    );
}

/// An unexpected child death must surface through the connection event
/// stream with the child's recent stderr — not leave the session silently
/// hung.
#[tokio::test]
async fn test_child_exit_emits_event_with_stderr_tail() {
    let Some(mock) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");
    let trigger = temp_dir.path().join("die");
    let config = script_agent_config(
        temp_dir.path(),
        &format!(
            "#!/bin/sh\n\
             ( while [ ! -f '{trigger}' ]; do sleep 0.1; done; \
               echo 'simulated crash' >&2; kill -9 $$ ) &\n\
             exec '{mock}'\n",
            trigger = trigger.display(),
            mock = mock.command,
        ),
    );

    let mut conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn script agent");
    conn.create_session(temp_dir.path(), vec![])
        .await
        .expect("create session");
    std::fs::write(&trigger, "now").expect("write crash trigger");

    let mut event_rx = conn.take_event_receiver();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let exited = loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        let event = tokio::time::timeout(remaining, event_rx.recv())
            .await
            .expect("child exit should surface as an event before the timeout")
            .expect("event channel closed without reporting the child exit");
        match event {
            ConnectionEvent::ChildExited {
                status,
                stderr_tail,
            } => {
                break (status, stderr_tail);
            }
            ConnectionEvent::Acp(_)
            | ConnectionEvent::SessionClosed
            | ConnectionEvent::SessionUpdate(_)
            | ConnectionEvent::DelegatedRequest(_) => {}
        }
    };

    let (status, stderr_tail) = exited;
    assert_eq!(status, None, "a SIGKILLed child has no exit code");
    assert!(
        stderr_tail.contains("simulated crash"),
        "the event must carry the child's recent stderr, got: {stderr_tail:?}"
    );
}

/// When the child exits during spawn/initialize (e.g. unauthenticated), the
/// spawn error must include the child's stderr so the real cause is visible
/// and categorizable.
#[tokio::test]
async fn test_spawn_failure_surfaces_child_stderr() {
    let temp_dir = tempdir().expect("temp dir");
    let config = script_agent_config(
        temp_dir.path(),
        "#!/bin/sh\necho 'Error: not authenticated - run: nori-handroll login' >&2\nexit 1\n",
    );

    let result = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        AcpConnection::spawn(
            &config,
            temp_dir.path(),
            nori_config::AcpProxyConfig::disabled(),
        ),
    )
    .await
    .expect("spawn must fail fast when the child exits immediately, not hang");

    let err = result.err().expect("spawn should fail for a dead child");
    let err_text = format!("{err:?}");
    assert!(
        err_text.contains("not authenticated"),
        "spawn error must include the child's stderr, got: {err_text}"
    );
    assert_eq!(
        crate::categorize_acp_error(&err_text),
        crate::AcpErrorCategory::Authentication,
        "the surfaced stderr must drive categorization (auth, not init failure)"
    );
}

/// `list_sessions` drains the agent's `session/list` pages without projecting
/// ACP-owned session data into a host-owned mirror.
#[tokio::test]
#[serial]
async fn test_list_sessions_maps_agent_session_info() {
    let Some(config) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");

    // SAFETY: serialized test; the variable is removed before any assertion
    // that could unwind, and `#[serial]` keeps env mutation isolated.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_SESSION_LIST", "1");
    }

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("Failed to spawn AcpConnection");

    assert!(
        conn.capabilities().session_capabilities.list.is_some(),
        "mock should advertise session/list when env-gated on"
    );

    let summaries = conn
        .list_sessions(temp_dir.path())
        .await
        .expect("list_sessions should succeed against a live agent");

    // SAFETY: cleaning up the env var we set above.
    unsafe {
        std::env::remove_var("MOCK_AGENT_SUPPORT_SESSION_LIST");
    }

    let expected = vec![
        acp::SessionInfo::new("mock-session-1", temp_dir.path())
            .title("First mock session")
            .updated_at("2026-01-02T03:04:05Z"),
        acp::SessionInfo::new("mock-session-2", temp_dir.path()),
    ];
    assert_eq!(summaries, expected);
}

/// A session's ACP `_meta` extension payload survives the trip from the agent's
/// `session/list` response through the schema-native result. The env-gated mock attaches
/// `_meta = {"nori": {"origin": "cloud"}}` to its first row only; the CLI must
/// surface that object (and must not leak it onto other rows) so the resume
/// picker can distinguish cloud sessions without the legacy cwd == "/"
/// sentinel.
#[tokio::test]
#[serial]
async fn test_list_sessions_preserves_session_meta() {
    let Some(config) = mock_agent_config() else {
        return;
    };
    let temp_dir = tempdir().expect("temp dir");

    // SAFETY: serialized test; both variables are removed before any assertion
    // that could unwind, and `#[serial]` keeps env mutation isolated.
    unsafe {
        std::env::set_var("MOCK_AGENT_SUPPORT_SESSION_LIST", "1");
        std::env::set_var(
            "MOCK_AGENT_LIST_SESSIONS_META",
            r#"{"nori":{"origin":"cloud"}}"#,
        );
    }

    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("Failed to spawn AcpConnection");

    let summaries = conn
        .list_sessions(temp_dir.path())
        .await
        .expect("list_sessions should succeed against a live agent");

    // SAFETY: cleaning up the env vars we set above.
    unsafe {
        std::env::remove_var("MOCK_AGENT_SUPPORT_SESSION_LIST");
        std::env::remove_var("MOCK_AGENT_LIST_SESSIONS_META");
    }

    let meta = serde_json::json!({"nori": {"origin": "cloud"}})
        .as_object()
        .cloned()
        .expect("object metadata");
    let expected = vec![
        acp::SessionInfo::new("mock-session-1", temp_dir.path())
            .title("First mock session")
            .updated_at("2026-01-02T03:04:05Z")
            .meta(meta),
        acp::SessionInfo::new("mock-session-2", temp_dir.path()),
    ];
    assert_eq!(summaries, expected);
}

/// `resume_session` reattaches to an agent-side session over ACP
/// `session/resume` — the live reattach path for agents that advertise
/// `sessionCapabilities.resume` without `loadSession`.
/// `MOCK_AGENT_FAIL_NEW_SESSION_FROM=0` makes any silent `session/new`
/// fallback fail loudly.
#[tokio::test]
async fn test_resume_session_reattaches_over_session_resume() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };
    config.env.insert(
        "MOCK_AGENT_SUPPORT_SESSION_RESUME".to_string(),
        "1".to_string(),
    );
    config.env.insert(
        "MOCK_AGENT_FAIL_NEW_SESSION_FROM".to_string(),
        "0".to_string(),
    );

    let temp_dir = tempdir().expect("temp dir");
    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("Failed to spawn AcpConnection");

    assert!(
        conn.capabilities().session_capabilities.resume.is_some(),
        "mock should advertise session/resume when env-gated on"
    );

    let session_id = conn
        .resume_session("mock-session-1", temp_dir.path(), Vec::new())
        .await
        .expect("resume_session should succeed against a live agent");
    assert_eq!(session_id.to_string(), "mock-session-1");
}

/// A structured `session/resume` failure must stay categorizable: the agent's
/// error code (-32002 resource_not_found) and `data.detail` survive the real
/// stdio transport and the anyhow chain so callers can show a precise message.
#[tokio::test]
async fn test_resume_session_failure_categorizes_as_session_not_found() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };
    config.env.insert(
        "MOCK_AGENT_SUPPORT_SESSION_RESUME".to_string(),
        "1".to_string(),
    );
    config.env.insert(
        "MOCK_AGENT_RESUME_SESSION_FAIL".to_string(),
        "1".to_string(),
    );

    let temp_dir = tempdir().expect("temp dir");
    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("Failed to spawn AcpConnection");

    let err = conn
        .resume_session("gone-session", temp_dir.path(), Vec::new())
        .await
        .expect_err("resume_session should fail when the agent rejects the id");
    let details = crate::categorize_acp_error_chain(&err);
    assert_eq!(
        (details.category, details.detail.as_deref()),
        (
            crate::AcpErrorCategory::SessionNotFound,
            Some("the session is no longer claimed")
        )
    );
}

/// `close_session` releases an agent-side session over ACP `session/close`.
#[tokio::test]
async fn test_close_session_round_trips() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };
    config.env.insert(
        "MOCK_AGENT_SUPPORT_SESSION_CLOSE".to_string(),
        "1".to_string(),
    );

    let temp_dir = tempdir().expect("temp dir");
    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("Failed to spawn AcpConnection");

    assert!(
        conn.capabilities().session_capabilities.close.is_some(),
        "mock should advertise session/close when env-gated on"
    );

    conn.close_session("mock-session-1")
        .await
        .expect("close_session should succeed against a live agent");
}

/// A structured `session/close` failure propagates — proving the request
/// actually crosses the process boundary (a no-op `close_session` could not
/// observe the agent-side error).
#[tokio::test]
async fn test_close_session_failure_categorizes_as_session_not_found() {
    let Some(mut config) = mock_agent_config() else {
        return;
    };
    config.env.insert(
        "MOCK_AGENT_SUPPORT_SESSION_CLOSE".to_string(),
        "1".to_string(),
    );
    config
        .env
        .insert("MOCK_AGENT_CLOSE_SESSION_FAIL".to_string(), "1".to_string());

    let temp_dir = tempdir().expect("temp dir");
    let conn = AcpConnection::spawn(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("Failed to spawn AcpConnection");

    let err = conn
        .close_session("gone-session")
        .await
        .expect_err("close_session should fail when the agent rejects the id");
    assert_eq!(
        crate::categorize_acp_error_chain(&err).category,
        crate::AcpErrorCategory::SessionNotFound
    );
}

#[cfg(unix)]
#[tokio::test]
async fn authenticated_load_reports_both_attempts_with_their_wire_ids() {
    let temp = tempdir().unwrap();
    let mut config = script_agent_config(
        temp.path(),
        r#"#!/usr/bin/env python3
import json, sys
authenticated = False
for raw in sys.stdin:
    msg = json.loads(raw)
    reply = {"jsonrpc":"2.0", "id":msg["id"]}
    if msg["method"] == "initialize":
        reply["result"] = {"protocolVersion":1,"agentCapabilities":{"loadSession":True},"authMethods":[{"id":"gemini-api-key","name":"Test key"}]}
    elif msg["method"] == "session/load":
        if authenticated:
            reply["result"] = {}
        else:
            reply["error"] = {"code":-32000,"message":"Key method required"}
    elif msg["method"] == "authenticate" and msg["params"]["methodId"] == "gemini-api-key":
        authenticated = True
        reply["result"] = {}
    print(json.dumps(reply), flush=True)
"#,
    );
    config.builtin_kind = Some(crate::registry::AgentKind::Gemini);
    config
        .env
        .insert("GEMINI_API_KEY".into(), "synthetic".into());
    let mut connection = AcpConnection::spawn(
        &config,
        temp.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .unwrap();
    let mut events = connection.take_event_receiver();
    let (started, mut ids) = tokio::sync::mpsc::unbounded_channel();
    connection
        .load_session("synthetic-session", temp.path(), vec![], Some(started))
        .await
        .unwrap();
    let first = ids.try_recv().expect("initial load");
    let retry = ids.try_recv().expect("retried load");
    assert_ne!(first, retry);
    let mut completed = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let ConnectionEvent::Acp(event) = event
            && let nori_protocol::AcpEvent::Response {
                request_id,
                response,
            } = *event
            && (request_id == first || request_id == retry)
        {
            completed.push((request_id, response.is_ok()));
        }
    }
    assert_eq!(completed, [(first, false), (retry, true)]);
    // The provider already has a selected sign-in on this connection.
    let (started, mut ids) = tokio::sync::mpsc::unbounded_channel();
    connection
        .load_session("synthetic-session", temp.path(), vec![], Some(started))
        .await
        .unwrap();
    assert!(ids.try_recv().is_ok());
    assert!(ids.try_recv().is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn fork_at_prior_cursor_and_close_private_checkpoint_without_ending_chat() {
    let temp = tempdir().unwrap();
    let config = script_agent_config(
        temp.path(),
        r#"#!/usr/bin/env python3
import json, sys
turn = 0
closed = False
def emit(obj):
    print(json.dumps({"jsonrpc":"2.0", **obj}), flush=True)
def update(session, kind, **fields):
    emit({"method":"session/update","params":{"sessionId":session,"update":{"sessionUpdate":kind, **fields}}})
for raw in sys.stdin:
    msg = json.loads(raw)
    params = msg["params"]
    method = msg["method"]
    if method == "initialize":
        cursors = params["clientCapabilities"].get("session",{}).get("cursors")
        result = {"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"fork":{},"close":{}}}}
    elif method == "session/prompt":
        turn += 1
        name = "msg" + str(turn)
        update("main", "agent_message_chunk", messageId=name, content={"type":"text","text":"done"})
        if cursors == {} and turn <= 2:
            update("main","cursor_update",cursorId="cursor"+str(turn),capabilities={"fork":{}},
                   anchor={"type":"agent_message","position":"after","messageId":name})
        if turn == 3:
            update("main","cursor_update",cursorId="cursor2",capabilities=None)
            update("main","cursor_update",cursorId="stale",capabilities={"fork":{}},
                   anchor={"type":"agent_message","position":"after","messageId":"msg1"})
        result = {"stopReason":"end_turn"}
    elif method == "session/fork":
        if "cursorId" in params:
            result = {"sessionId":"earlier" if closed and params["sessionId"]=="main" and params["cursorId"]=="cursor1" else "wrong"}
        else:
            update("private","agent_message_chunk",content={"type":"text","text":"hidden"})
            result = {"sessionId":"private"}
    elif method == "session/close":
        closed = params["sessionId"] == "private"
        result = {}
    emit({"id":msg["id"],"result":result})
"#,
    );
    let mut connection = AcpConnection::spawn(
        &config,
        temp.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .unwrap();
    let mut events = connection.take_event_receiver();
    for expected in [Some("cursor1"), Some("cursor2"), None] {
        connection
            .prompt(
                "main".to_string().into(),
                vec![acp::ContentBlock::Text(acp::TextContent::new("hello"))],
            )
            .await
            .unwrap();
        assert_eq!(connection.turn_cursor("main").as_deref(), expected);
    }
    assert!(
        connection
            .fork_session_at("main", temp.path(), vec![], Some("cursor2"))
            .await
            .is_err()
    );
    while events.try_recv().is_ok() {}
    let checkpoint = connection
        .checkpoint_session("main", temp.path(), vec![])
        .await
        .unwrap();
    assert_eq!(checkpoint.to_string(), "private");
    assert!(
        events.try_recv().is_err(),
        "private forks must not affect the foreground event stream"
    );
    let fork = connection
        .fork_session_at("main", temp.path(), vec![], Some("cursor1"))
        .await
        .unwrap();
    assert_eq!(fork.to_string(), "earlier");
}

/// An agent that never answers `initialize` fails spawn after the
/// initialize timeout, naming the agent and the step and carrying its
/// recent stderr, instead of hanging until an outer caller gives up.
#[tokio::test]
async fn test_unanswered_initialize_times_out_with_child_stderr() {
    let temp_dir = tempdir().expect("temp dir");
    let config = script_agent_config(
        temp_dir.path(),
        "#!/bin/sh\necho 'Resolving dependencies' >&2\nexec cat >/dev/null\n",
    );

    let started = std::time::Instant::now();
    let error = AcpConnection::spawn_with_initialize_timeout(
        &config,
        temp_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
        std::time::Duration::from_secs(1),
    )
    .await
    .err()
    .expect("spawn should fail when initialize is never answered");

    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    assert_eq!(
        format!("{error:#}"),
        "Script Agent did not answer ACP initialize within 1s. \
         Last agent output:\nResolving dependencies"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn terminal_capabilities_advertised_and_round_trip_lifecycle() {
    let temp = tempdir().expect("temp dir");
    let config = script_agent_config(
        temp.path(),
        r#"#!/usr/bin/env python3
import json, sys

next_id = 100
def emit(obj):
    print(json.dumps({"jsonrpc": "2.0", **obj}), flush=True)

def call_client(method, params):
    global next_id
    req_id = next_id
    next_id += 1
    emit({"id": req_id, "method": method, "params": params})
    for raw in sys.stdin:
        msg = json.loads(raw)
        if msg.get("id") == req_id:
            return msg

def update(session, update_kind, **fields):
    emit({"method": "session/update", "params": {"sessionId": session, "update": {"sessionUpdate": update_kind, **fields}}})

terminal_cap = None
for raw in sys.stdin:
    msg = json.loads(raw)
    method = msg.get("method")
    params = msg.get("params", {})
    if method == "initialize":
        terminal_cap = params.get("clientCapabilities", {}).get("terminal")
        emit({"id": msg["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        emit({"id": msg["id"], "result": {"sessionId": "sess-term"}})
    elif method == "session/prompt":
        sid = params["sessionId"]
        assert terminal_cap is True, f"expected terminal capability true, got {terminal_cap}"
        created = call_client("terminal/create", {
            "sessionId": sid,
            "command": "sh",
            "args": ["-c", "printf 'hello:%s' \"$GREETING\""],
            "env": [{"name": "GREETING", "value": "acp-world"}],
        })
        tid = created["result"]["terminalId"]
        update(sid, "tool_call", toolCallId="tc-1", title="Run echo", kind="execute", status="in_progress",
               content=[{"type": "terminal", "terminalId": tid}])
        waited = call_client("terminal/wait_for_exit", {"sessionId": sid, "terminalId": tid})
        out = call_client("terminal/output", {"sessionId": sid, "terminalId": tid})
        rel = call_client("terminal/release", {"sessionId": sid, "terminalId": tid})
        after_rel = call_client("terminal/output", {"sessionId": sid, "terminalId": tid})
        update(sid, "tool_call_update", toolCallId="tc-1", status="completed",
               content=[{"type": "terminal", "terminalId": tid}])
        summary = json.dumps({
            "exit": waited["result"],
            "output": out["result"],
            "released": rel["result"],
            "after_release_code": after_rel["error"]["code"],
        })
        update(sid, "agent_message_chunk", content={"type": "text", "text": summary})
        emit({"id": msg["id"], "result": {"stopReason": "end_turn"}})
"#,
    );

    let mut conn = AcpConnection::spawn(
        &config,
        temp.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn script agent");
    let mut events = conn.take_event_receiver();
    let session_id = conn
        .create_session(temp.path(), vec![])
        .await
        .expect("create session");
    let prompt_result = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        conn.prompt(
            session_id,
            vec![acp::ContentBlock::Text(acp::TextContent::new("go"))],
        ),
    )
    .await;
    let stderr_tail = conn.stderr_tail().snapshot();
    prompt_result
        .unwrap_or_else(|_| panic!("prompt timed out; agent stderr:\n{stderr_tail}"))
        .unwrap_or_else(|e| panic!("prompt failed: {e:#}; agent stderr:\n{stderr_tail}"));

    let mut final_message = None;
    let mut saw_completed_embedded_output = false;
    while let Ok(event) = events.try_recv() {
        match event {
            ConnectionEvent::SessionUpdate(acp::SessionUpdate::AgentMessageChunk(chunk)) => {
                if let acp::ContentBlock::Text(text) = chunk.content {
                    final_message = Some(text.text);
                }
            }
            ConnectionEvent::SessionUpdate(acp::SessionUpdate::ToolCallUpdate(update))
                if update.fields.status == Some(acp::ToolCallStatus::Completed) =>
            {
                if let Some(items) = update.fields.content {
                    saw_completed_embedded_output = items.iter().any(|item| {
                        matches!(
                            item,
                            acp::ToolCallContent::Content(acp::Content {
                                content: acp::ContentBlock::Text(text),
                                ..
                            }) if text.text == "hello:acp-world"
                        )
                    });
                }
            }
            _ => {}
        }
    }

    let summary: Value =
        serde_json::from_str(&final_message.expect("agent summary")).expect("valid json");
    assert_eq!(summary["exit"]["exitCode"], 0);
    assert_eq!(summary["output"]["output"], "hello:acp-world");
    assert_eq!(summary["output"]["truncated"], false);
    assert_eq!(summary["output"]["exitStatus"]["exitCode"], 0);
    assert_eq!(summary["after_release_code"], -32002);
    assert!(
        saw_completed_embedded_output,
        "post-release tool_call_update should retain embedded terminal output"
    );
    conn.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn terminal_wait_for_exit_does_not_block_concurrent_output_and_kill() {
    let temp = tempdir().expect("temp dir");
    let config = script_agent_config(
        temp.path(),
        r#"#!/usr/bin/env python3
import json, sys, time

next_id = 200
pending = {}

def emit(obj):
    print(json.dumps({"jsonrpc": "2.0", **obj}), flush=True)

def send_req(method, params):
    global next_id
    req_id = next_id
    next_id += 1
    emit({"id": req_id, "method": method, "params": params})
    return req_id

def wait_for(target_id):
    if target_id in pending:
        return pending.pop(target_id)
    for raw in sys.stdin:
        msg = json.loads(raw)
        if msg.get("id") == target_id:
            return msg
        if "id" in msg:
            pending[msg["id"]] = msg

for raw in sys.stdin:
    msg = json.loads(raw)
    method = msg.get("method")
    params = msg.get("params", {})
    if method == "initialize":
        emit({"id": msg["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        emit({"id": msg["id"], "result": {"sessionId": "sess-concurrent"}})
    elif method == "session/prompt":
        sid = params["sessionId"]
        tid = wait_for(send_req("terminal/create", {
            "sessionId": sid,
            "command": "sh",
            "args": ["-c", "echo alive; sleep 30"],
        }))["result"]["terminalId"]

        # Start wait_for_exit first, WITHOUT reading its response yet.
        wait_id = send_req("terminal/wait_for_exit", {"sessionId": sid, "terminalId": tid})

        # While wait_for_exit is in flight, poll terminal/output and then call terminal/kill.
        out_text = ""
        for _ in range(50):
            resp = wait_for(send_req("terminal/output", {"sessionId": sid, "terminalId": tid}))
            out_text = resp["result"]["output"]
            if "alive" in out_text:
                break
            time.sleep(0.02)

        wait_for(send_req("terminal/kill", {"sessionId": sid, "terminalId": tid}))
        wait_resp = wait_for(wait_id)
        final_out = wait_for(send_req("terminal/output", {"sessionId": sid, "terminalId": tid}))
        wait_for(send_req("terminal/release", {"sessionId": sid, "terminalId": tid}))

        summary = json.dumps({
            "signal": wait_resp["result"].get("signal"),
            "exitCode": wait_resp["result"].get("exitCode"),
            "output": final_out["result"]["output"],
        })
        emit({"method": "session/update", "params": {
            "sessionId": sid,
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": summary}}
        }})
        emit({"id": msg["id"], "result": {"stopReason": "end_turn"}})
"#,
    );

    let mut conn = AcpConnection::spawn(
        &config,
        temp.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn script agent");
    let mut events = conn.take_event_receiver();
    let session_id = conn
        .create_session(temp.path(), vec![])
        .await
        .expect("create session");
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        conn.prompt(
            session_id,
            vec![acp::ContentBlock::Text(acp::TextContent::new("go"))],
        ),
    )
    .await
    .expect("prompt must not deadlock while wait_for_exit is pending")
    .expect("prompt ok");

    let text = recv_agent_message_text(&mut events).await;
    let summary: Value = serde_json::from_str(&text).expect("json summary");
    assert_eq!(summary["signal"], "SIGKILL");
    assert_eq!(summary["exitCode"], Value::Null);
    assert!(summary["output"].as_str().unwrap().contains("alive"));
    conn.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn terminal_close_session_sweeps_leaked_terminals_and_disabled_services_rejects() {
    let temp = tempdir().expect("temp dir");
    let pid_file = temp.path().join("leaked.pid");
    let pid_file_str = pid_file.display().to_string();

    // Part 1: close_session sweeps an unreleased terminal process.
    let script = format!(
        r#"#!/usr/bin/env python3
import json, sys, time

next_id = 300
def emit(obj):
    print(json.dumps({{"jsonrpc": "2.0", **obj}}), flush=True)

def call_client(method, params):
    global next_id
    req_id = next_id
    next_id += 1
    emit({{"id": req_id, "method": method, "params": params}})
    for raw in sys.stdin:
        msg = json.loads(raw)
        if msg.get("id") == req_id:
            return msg

for raw in sys.stdin:
    msg = json.loads(raw)
    method = msg.get("method")
    params = msg.get("params", {{}})
    if method == "initialize":
        emit({{"id": msg["id"], "result": {{"protocolVersion": 1, "agentCapabilities": {{"sessionCapabilities": {{"close": {{}}}}}}}}}})
    elif method == "session/new":
        emit({{"id": msg["id"], "result": {{"sessionId": "sess-leak"}}}})
    elif method == "session/prompt":
        sid = params["sessionId"]
        call_client("terminal/create", {{
            "sessionId": sid,
            "command": "sh",
            "args": ["-c", "echo $$ > {pid_file_str}; exec sleep 60"],
        }})
        emit({{"id": msg["id"], "result": {{"stopReason": "end_turn"}}}})
    elif method == "session/close":
        emit({{"id": msg["id"], "result": {{}}}})
"#
    );
    let config = script_agent_config(temp.path(), &script);
    let conn = AcpConnection::spawn(
        &config,
        temp.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn");
    let sid = conn
        .create_session(temp.path(), vec![])
        .await
        .expect("session");
    conn.prompt(
        sid.clone(),
        vec![acp::ContentBlock::Text(acp::TextContent::new("leak"))],
    )
    .await
    .expect("prompt");

    let leaked_pid: i32 = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Ok(content) = std::fs::read_to_string(&pid_file)
                && let Ok(pid) = content.trim().parse::<i32>()
            {
                return pid;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("child should write its pid");

    conn.close_session(sid.0.as_ref())
        .await
        .expect("close session");

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let alive = unsafe { libc::kill(leaked_pid, 0) } == 0;
            if !alive {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("close_session should kill unreleased terminal process");
    conn.shutdown().await;

    // Part 2: spawn_without_client_services does not advertise terminal and rejects calls.
    let disabled_dir = tempdir().expect("temp dir 2");
    let disabled_config = script_agent_config(
        disabled_dir.path(),
        r#"#!/usr/bin/env python3
import json, sys

def emit(obj):
    print(json.dumps({"jsonrpc": "2.0", **obj}), flush=True)

terminal_cap = None
for raw in sys.stdin:
    msg = json.loads(raw)
    method = msg.get("method")
    params = msg.get("params", {})
    if method == "initialize":
        terminal_cap = params.get("clientCapabilities", {}).get("terminal")
        emit({"id": msg["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        emit({"id": msg["id"], "result": {"sessionId": "sess-no-svc"}})
    elif method == "session/prompt":
        sid = params["sessionId"]
        emit({"id": 999, "method": "terminal/create", "params": {"sessionId": sid, "command": "true"}})
        for reply_raw in sys.stdin:
            reply = json.loads(reply_raw)
            if reply.get("id") == 999:
                summary = json.dumps({"cap": terminal_cap, "code": reply["error"]["code"]})
                emit({"method": "session/update", "params": {
                    "sessionId": sid,
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": summary}}
                }})
                emit({"id": msg["id"], "result": {"stopReason": "end_turn"}})
                break
"#,
    );
    let mut disabled_conn = AcpConnection::spawn_without_client_services(
        &disabled_config,
        disabled_dir.path(),
        nori_config::AcpProxyConfig::disabled(),
    )
    .await
    .expect("spawn without client services");
    let mut events = disabled_conn.take_event_receiver();
    let sid2 = disabled_conn
        .create_session(disabled_dir.path(), vec![])
        .await
        .expect("session");
    disabled_conn
        .prompt(
            sid2,
            vec![acp::ContentBlock::Text(acp::TextContent::new("check"))],
        )
        .await
        .expect("prompt");
    let text = recv_agent_message_text(&mut events).await;
    let summary: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(summary["cap"], false);
    assert_eq!(summary["code"], -32601);
    disabled_conn.shutdown().await;
}
