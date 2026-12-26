//! `!` commands: a session on the host runs them on that host, and every
//! widget shows the command, its output and how it ended from the session's
//! own `user_shell` events, live or replayed.

use super::*;
use crate::app_event_sender::HostReply;
use crate::host_client::HostCall;
use insta::assert_snapshot;
use nori_protocol::UserShellEvent;
use nori_protocol::UserShellStream;
use pretty_assertions::assert_eq;

fn host_session(chat: &mut ChatWidget) -> String {
    let id = nori_harness::ConversationId::new();
    chat.managed_conversation_id = Some(id);
    id.to_string()
}

/// Act as the App: hand the widget's own harness actions back to it, and
/// return the host requests that result. Nothing may reach an in-process
/// harness.
fn host_requests(
    chat: &mut ChatWidget,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>,
) -> Vec<(HostCall, HostReply)> {
    let mut requests = Vec::new();
    let mut actions = Vec::new();
    let take = |event, actions: &mut Vec<_>, requests: &mut Vec<_>| match event {
        AppEvent::HostRequest { call, reply } => requests.push((call, reply)),
        AppEvent::HarnessAction(action) => actions.push(action),
        _ => {}
    };
    while let Ok(event) = rx.try_recv() {
        take(event, &mut actions, &mut requests);
    }
    for action in std::mem::take(&mut actions) {
        chat.submit_harness_action(action);
    }
    while let Ok(event) = rx.try_recv() {
        take(event, &mut actions, &mut requests);
    }
    assert!(actions.is_empty(), "sent {actions:?} in process");
    requests
}

fn shell_event(chat: &mut ChatWidget, event: UserShellEvent) {
    let generation = chat.session_generation;
    chat.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::UserShell(event)),
    );
}

fn run(chat: &mut ChatWidget, id: &str, command: &str, stdout: &str, stderr: &str, exit: i32) {
    shell_event(
        chat,
        UserShellEvent::Started {
            operation_id: id.into(),
            command: command.into(),
            cwd: PathBuf::from("/srv/lantern"),
            private: false,
        },
    );
    for (stream, text) in [
        (UserShellStream::Stdout, stdout),
        (UserShellStream::Stderr, stderr),
    ] {
        if !text.is_empty() {
            shell_event(
                chat,
                UserShellEvent::Output {
                    operation_id: id.into(),
                    stream,
                    chunk: text.as_bytes().to_vec(),
                },
            );
        }
    }
    shell_event(
        chat,
        UserShellEvent::Finished {
            operation_id: id.into(),
            exit_code: exit,
        },
    );
}

fn transcript(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> String {
    drain_insert_history(rx)
        .iter()
        .map(|lines| lines_to_single_string(lines))
        .collect()
}

#[tokio::test]
async fn a_bang_command_runs_on_the_host_in_the_session_on_screen() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let session = host_session(&mut chat);

    chat.submit_user_message("!ls -la".to_string().into());

    let calls: Vec<(String, String)> = host_requests(&mut chat, &mut rx)
        .into_iter()
        .map(|(call, _)| match call {
            HostCall::Shell {
                session_id,
                command,
                private: false,
            } => (session_id, command),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(calls, vec![(session, "ls -la".to_string())]);
}

#[tokio::test]
async fn a_bang_command_without_a_host_session_stays_in_process() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();

    chat.submit_user_message("!ls".to_string().into());

    let mut in_process = Vec::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            AppEvent::HarnessActionFailed(message) => in_process.push(message),
            AppEvent::HostRequest { call, .. } => panic!("sent {call:?} to a host"),
            _ => {}
        }
    }
    assert_eq!(in_process, vec!["No active harness session".to_string()]);
}

#[tokio::test]
async fn a_refused_bang_command_goes_back_to_the_prompt() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    host_session(&mut chat);
    chat.submit_user_message("!make lint".to_string().into());
    let (_, reply) = host_requests(&mut chat, &mut rx).pop().unwrap();

    reply.deliver(Err(anyhow::anyhow!(
        "watcher is read-only; take control before changing a session"
    )));
    let mut refusals = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match rx.recv().await {
                Some(AppEvent::UserShellRefused { line, .. }) => {
                    chat.on_user_shell_refused(line);
                    return;
                }
                Some(AppEvent::HarnessActionFailed(message)) => refusals.push(message),
                Some(_) => {}
                None => panic!("the widget stopped sending"),
            }
        }
    })
    .await
    .unwrap();

    assert_eq!(
        (chat.composer_text(), refusals.len()),
        ("!make lint".to_string(), 1),
        "{refusals:?}"
    );
}

#[tokio::test]
async fn a_bang_command_whose_reply_was_lost_is_not_put_back() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    host_session(&mut chat);
    chat.submit_user_message("!make lint".to_string().into());
    let (_, reply) = host_requests(&mut chat, &mut rx).pop().unwrap();

    reply.deliver(Err(crate::app::ConnectionLost::for_tests().into()));
    let message = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match rx.recv().await {
                Some(AppEvent::HarnessActionFailed(message)) => return message,
                Some(AppEvent::SessionHistory { event, .. }) => {
                    if let AppEvent::HarnessActionFailed(message) = *event {
                        return message;
                    }
                }
                Some(AppEvent::UserShellRefused { .. }) => panic!("the command was put back"),
                Some(_) => {}
                None => panic!("the widget stopped sending"),
            }
        }
    })
    .await
    .unwrap();
    tokio::task::yield_now().await;

    assert_eq!(
        message,
        "!make lint: lost connection; the command may have run"
    );
    assert!(
        !std::iter::from_fn(|| rx.try_recv().ok())
            .any(|event| matches!(event, AppEvent::UserShellRefused { .. })),
        "the command is not put back"
    );
    assert_eq!(chat.composer_text(), "");
}

#[tokio::test]
async fn a_finished_command_shows_its_output() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();

    run(
        &mut chat,
        "op-1",
        "ls",
        "Cargo.toml\nREADME.md\nsrc\n",
        "",
        0,
    );

    assert_snapshot!(transcript(&mut rx));
}

#[tokio::test]
async fn a_failed_command_shows_its_errors_and_exit_code() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();

    run(
        &mut chat,
        "op-2",
        "cargo check",
        "",
        "error: could not find `Cargo.toml` in `/srv/lantern`\n",
        101,
    );

    let cells = drain_insert_history(&mut rx);
    assert_eq!(
        cells[0][0].spans[0].style.fg,
        Some(ratatui::style::Color::Red),
        "a failed command's bullet is red"
    );
    assert_snapshot!(
        cells
            .iter()
            .map(|lines| lines_to_single_string(lines))
            .collect::<String>()
    );
}

#[tokio::test]
async fn a_command_from_the_replay_shows_like_a_live_one() {
    let (mut live, mut live_rx, _op_rx) = make_chatwidget_manual();
    let (mut replayed, mut replay_rx, _op_rx2) = make_chatwidget_manual();
    run(&mut live, "op-3", "echo hi", "hi\n", "", 0);
    let generation = replayed.session_generation;
    replayed.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::ReplayStarted(
            nori_protocol::ReplayStarted {
                source: nori_protocol::ReplaySource::Transcript,
            },
        )),
    );
    run(&mut replayed, "op-3", "echo hi", "hi\n", "", 0);
    replayed.handle_session_event(
        generation,
        nori_protocol::SessionEvent::Nori(nori_protocol::NoriEvent::ReplayFinished),
    );

    assert_eq!(transcript(&mut replay_rx), transcript(&mut live_rx));
}

#[tokio::test]
async fn a_bang_command_on_an_older_joined_host_is_refused_and_kept() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    host_session(&mut chat);
    chat.set_host_connection(crate::host_client::HostConnection {
        role: nori_protocol::ControlRole::Controller,
        connected: true,
        stopped: None,
        features: crate::host_client::HostFeatures::default(),
        agents: Vec::new(),
    });
    chat.submit_user_message("!make lint".to_string().into());

    let mut refusals = Vec::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            AppEvent::HarnessAction(action) => chat.submit_harness_action(action),
            AppEvent::UserShellRefused { line, .. } => chat.on_user_shell_refused(line),
            AppEvent::HarnessActionFailed(message) => refusals.push(message),
            AppEvent::HostRequest { call, .. } => panic!("sent {call:?} to the host"),
            _ => {}
        }
    }
    assert_eq!(
        (chat.composer_text(), refusals),
        (
            "!make lint".to_string(),
            vec!["!make lint: not available on this host yet".to_string()]
        )
    );
}

#[tokio::test]
async fn a_remote_terminal_shows_a_gray_hint_and_runs_nothing() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    host_session(&mut chat);
    chat.submit_user_message("!touch marker".to_string().into());
    let (_, reply) = host_requests(&mut chat, &mut rx).pop().unwrap();

    reply.deliver(Err(anyhow::Error::new(crate::host_client::HostError {
        code: Some(-32018),
        message: Some("Remote shell commands are not yet supported.".into()),
        data: None,
    })));
    let mut errors = Vec::new();
    let mut hints = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match rx.recv().await {
                Some(AppEvent::InsertHistoryCell(cell)) => hints.push(cell.display_lines(80)),
                Some(AppEvent::HarnessActionFailed(message)) => errors.push(message),
                Some(AppEvent::HarnessAction(action)) => panic!("ran {action:?} in process"),
                Some(AppEvent::UserShellRefused { line, .. }) => {
                    chat.on_user_shell_refused(line);
                    return;
                }
                Some(_) => {}
                None => panic!("the widget stopped sending"),
            }
        }
    })
    .await
    .unwrap();

    assert_eq!(
        (errors, hints.len(), chat.composer_text()),
        (Vec::<String>::new(), 1, "!touch marker".to_string())
    );
    assert!(
        hints[0][0]
            .spans
            .iter()
            .all(|span| span.style.fg == Some(ratatui::style::Color::DarkGray)),
        "the hint is gray: {:?}",
        hints[0][0]
    );
    assert_snapshot!(lines_to_single_string(&hints[0]));
}

#[tokio::test]
async fn a_remote_joined_terminal_shows_the_gray_hint_without_asking_the_host() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    host_session(&mut chat);
    chat.set_host_connection(crate::host_client::HostConnection {
        role: nori_protocol::ControlRole::Controller,
        connected: true,
        stopped: None,
        features: crate::host_client::HostFeatures {
            remote: true,
            ..Default::default()
        },
        agents: Vec::new(),
    });
    chat.submit_user_message("!touch marker".to_string().into());

    let mut errors = Vec::new();
    let mut hints = Vec::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            AppEvent::HarnessAction(action) => chat.submit_harness_action(action),
            AppEvent::UserShellRefused { line, .. } => chat.on_user_shell_refused(line),
            AppEvent::HarnessActionFailed(message) => errors.push(message),
            AppEvent::InsertHistoryCell(cell) => {
                hints.push(lines_to_single_string(&cell.display_lines(80)))
            }
            AppEvent::HostRequest { call, .. } => panic!("sent {call:?} to the host"),
            _ => {}
        }
    }
    assert_eq!(
        (chat.composer_text(), errors, hints),
        (
            "!touch marker".to_string(),
            Vec::<String>::new(),
            vec!["• Remote shell commands are not yet supported.\n".to_string()]
        )
    );
}

fn started(chat: &mut ChatWidget, id: &str, command: &str, private: bool) {
    shell_event(
        chat,
        UserShellEvent::Started {
            operation_id: id.into(),
            command: command.into(),
            cwd: PathBuf::from("/srv/lantern"),
            private,
        },
    );
}

#[tokio::test]
async fn a_running_command_shows_its_output_so_far() {
    let (mut chat, _rx, _op_rx) = make_chatwidget_manual();
    started(&mut chat, "op", "make test", false);
    for chunk in ["first ok\n", "second ok\n"] {
        shell_event(
            &mut chat,
            UserShellEvent::Output {
                operation_id: "op".into(),
                stream: UserShellStream::Stdout,
                chunk: chunk.as_bytes().to_vec(),
            },
        );
    }
    let running = chat
        .active_cell
        .as_ref()
        .map(|cell| lines_to_single_string(&cell.display_lines(80)));
    assert_snapshot!(running.unwrap_or_default());
}

#[tokio::test]
async fn a_double_bang_command_is_sent_and_shown_as_private() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let session = host_session(&mut chat);

    chat.submit_user_message("!!env".to_string().into());
    let calls: Vec<HostCall> = host_requests(&mut chat, &mut rx)
        .into_iter()
        .map(|(call, _)| call)
        .collect();
    assert!(
        matches!(&calls[..], [HostCall::Shell { session_id, command, private: true }]
            if *session_id == session && command == "env"),
        "{calls:?}"
    );

    started(&mut chat, "op", "env", true);
    shell_event(
        &mut chat,
        UserShellEvent::Finished {
            operation_id: "op".into(),
            exit_code: 0,
        },
    );
    assert_snapshot!(transcript(&mut rx));
}

#[tokio::test]
async fn ctrl_c_stops_a_running_command_once_before_it_quits() {
    let (mut chat, mut rx, _op_rx) = make_chatwidget_manual();
    let session = host_session(&mut chat);
    started(&mut chat, "op", "sleep 60", false);

    chat.on_ctrl_c();
    let calls: Vec<HostCall> = host_requests(&mut chat, &mut rx)
        .into_iter()
        .map(|(call, _)| call)
        .collect();
    assert!(
        matches!(&calls[..], [HostCall::CancelShell { session_id, operation_id }]
            if *session_id == session && operation_id == "op"),
        "{calls:?}"
    );
    assert!(!chat.exiting);

    chat.on_ctrl_c();
    assert!(
        chat.exiting,
        "a command that will not stop cannot trap the user"
    );
}
