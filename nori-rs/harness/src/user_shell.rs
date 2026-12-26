//! The user's `!` commands: run on this machine, in a session's folder, as
//! this process's user, with no sandbox, no approval and no agent involved.

pub(crate) mod agent_context;

use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use nori_acp_host::command;
use nori_acp_host::command::CommandEvent;
use nori_acp_host::command::OutputStream;
use nori_protocol::USER_SHELL_META_KEY;
use nori_protocol::UserShellEvent;
use nori_protocol::UserShellStream;
use nori_protocol::acp::v1 as acp;
use tokio::sync::Notify;
use tokio::sync::mpsc;

const MAX_RUNNING: usize = 4;
/// Finished operation IDs are remembered so a resent request runs nothing.
const MAX_REMEMBERED: usize = 1024;
const TIMEOUT: Duration = Duration::from_secs(30 * 60);
const FLUSH_INTERVAL: Duration = Duration::from_millis(250);

/// A command's output is passed on as it comes up to this size. After that
/// only its end is kept, and passed on when the command finishes.
const HEAD_BYTES: usize = 96 * 1024;
const TAIL_BYTES: usize = 32 * 1024;

/// Variables a host sets for itself, which would point `nori` commands the
/// user runs at that host's private home.
const HOST_VARIABLES: [&str; 2] = ["NORI_HOME", "NORI_HOST_STARTED_BY"];

const EXIT_TIMED_OUT: i32 = 124;
const EXIT_CANCELLED: i32 = 130;

pub(crate) struct ShellCommand {
    pub operation_id: String,
    pub command: String,
    pub cwd: PathBuf,
    /// Never share the command or its output with the agent.
    pub private: bool,
    /// Leave out the variables a managed host sets for itself.
    pub managed_host: bool,
}

pub(crate) enum Started {
    /// Announce `started`, then every event from `events`.
    Running {
        started: UserShellEvent,
        events: mpsc::Receiver<UserShellEvent>,
    },
    /// This operation was started before. Nothing ran.
    Repeated,
}

/// The [`UserShellEvent`] a managed host reports for a session, if `event`
/// carries one.
pub(crate) fn reported_event(event: &nori_protocol::AcpEvent) -> Option<UserShellEvent> {
    let nori_protocol::AcpEvent::Notification(acp::AgentNotification::SessionNotification(
        notification,
    )) = event
    else {
        return None;
    };
    let acp::SessionUpdate::SessionInfoUpdate(update) = &notification.update else {
        return None;
    };
    let event = update.meta.as_ref()?.get(USER_SHELL_META_KEY)?;
    serde_json::from_value(event.clone()).ok()
}

/// The commands of one session. Dropping it kills the ones still running.
#[derive(Default)]
pub(crate) struct UserShells {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    running: HashMap<String, Arc<Notify>>,
    seen: HashSet<String>,
    seen_order: VecDeque<String>,
}

impl State {
    fn remember(&mut self, operation_id: &str) -> bool {
        if !self.seen.insert(operation_id.to_owned()) {
            return false;
        }
        self.seen_order.push_back(operation_id.to_owned());
        if self.seen_order.len() > MAX_REMEMBERED
            && let Some(oldest) = self.seen_order.pop_front()
        {
            self.seen.remove(&oldest);
        }
        true
    }
}

impl UserShells {
    /// Start `request`. An error means nothing ran.
    pub(crate) fn start(&self, request: ShellCommand) -> anyhow::Result<Started> {
        self.start_with_timeout(request, TIMEOUT)
    }

    fn start_with_timeout(
        &self,
        request: ShellCommand,
        timeout: Duration,
    ) -> anyhow::Result<Started> {
        let cancel = Arc::new(Notify::new());
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.seen.contains(&request.operation_id) {
                return Ok(Started::Repeated);
            }
            anyhow::ensure!(
                state.running.len() < MAX_RUNNING,
                "{MAX_RUNNING} commands are already running in this session"
            );
            state.remember(&request.operation_id);
            state
                .running
                .insert(request.operation_id.clone(), Arc::clone(&cancel));
        }

        let argv = shell_argv(&request.command);
        let mut command = tokio::process::Command::new(&argv[0]);
        command.args(&argv[1..]).current_dir(&request.cwd);
        if request.managed_host {
            for name in HOST_VARIABLES {
                command.env_remove(name);
            }
        }
        let started = UserShellEvent::Started {
            operation_id: request.operation_id.clone(),
            command: request.command,
            cwd: request.cwd,
            private: request.private,
        };
        let (events_tx, events) = mpsc::channel(16);
        let state = Arc::clone(&self.state);
        let operation_id = request.operation_id;
        let spawned = command::spawn(command);
        tokio::spawn(async move {
            let exit_code = match spawned {
                Ok((handle, output)) => {
                    follow(&operation_id, handle, output, cancel, timeout, &events_tx).await
                }
                Err(error) => {
                    let message = format!("{error}\n").into_bytes();
                    emit(&operation_id, UserShellStream::Stderr, message, &events_tx).await;
                    1
                }
            };
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .running
                .remove(&operation_id);
            let _ = events_tx
                .send(UserShellEvent::Finished {
                    operation_id,
                    exit_code,
                })
                .await;
        });
        Ok(Started::Running { started, events })
    }

    /// Kill one running command, or all of them. A finished one is ignored.
    pub(crate) fn cancel(&self, operation_id: Option<&str>) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        for (id, cancel) in &state.running {
            if operation_id.is_none_or(|wanted| wanted == id) {
                cancel.notify_one();
            }
        }
    }
}

impl Drop for UserShells {
    fn drop(&mut self) {
        self.cancel(None);
    }
}

async fn follow(
    operation_id: &str,
    handle: nori_acp_host::connection::ChildHandle,
    mut output: mpsc::Receiver<CommandEvent>,
    cancel: Arc<Notify>,
    timeout: Duration,
    events: &mpsc::Sender<UserShellEvent>,
) -> i32 {
    let mut pending = Output::default();
    let mut flush = tokio::time::interval(FLUSH_INTERVAL);
    flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let mut stopped: Option<(i32, String)> = None;
    let status = loop {
        tokio::select! {
            event = output.recv() => match event {
                Some(CommandEvent::Output { stream, bytes }) => {
                    let stream = match stream {
                        OutputStream::Stdout => UserShellStream::Stdout,
                        OutputStream::Stderr => UserShellStream::Stderr,
                    };
                    pending.push(stream, &bytes);
                }
                Some(CommandEvent::Exited(status)) => break status,
                None => break None,
            },
            _ = flush.tick() => {
                for (stream, chunk) in pending.take_head() {
                    emit(operation_id, stream, chunk, events).await;
                }
            }
            () = cancel.notified(), if stopped.is_none() => {
                stopped = Some((EXIT_CANCELLED, "\nCancelled.\n".to_owned()));
                handle.request_kill();
            }
            () = &mut deadline, if stopped.is_none() => {
                let minutes = timeout.as_secs() / 60;
                stopped = Some((
                    EXIT_TIMED_OUT,
                    format!("\nStopped: still running after {minutes} minutes.\n"),
                ));
                handle.request_kill();
            }
        }
    };
    for (stream, chunk) in pending.finish() {
        emit(operation_id, stream, chunk, events).await;
    }
    match stopped {
        Some((code, message)) => {
            emit(
                operation_id,
                UserShellStream::Stderr,
                message.into_bytes(),
                events,
            )
            .await;
            code
        }
        None => exit_code(status),
    }
}

async fn emit(
    operation_id: &str,
    stream: UserShellStream,
    chunk: Vec<u8>,
    events: &mpsc::Sender<UserShellEvent>,
) {
    let _ = events
        .send(UserShellEvent::Output {
            operation_id: operation_id.to_owned(),
            stream,
            chunk,
        })
        .await;
}

fn exit_code(status: Option<ExitStatus>) -> i32 {
    let Some(status) = status else { return 1 };
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    status.code().unwrap_or(1)
}

type Chunks = Vec<(UserShellStream, Vec<u8>)>;

/// Output waiting to be passed on, in the order it was read.
#[derive(Default)]
struct Output {
    ready: Chunks,
    head: usize,
    tail: VecDeque<(UserShellStream, Vec<u8>)>,
    tail_bytes: usize,
    omitted: usize,
}

impl Output {
    fn push(&mut self, stream: UserShellStream, bytes: &[u8]) {
        let room = (HEAD_BYTES - self.head).min(bytes.len());
        let (head, rest) = bytes.split_at(room);
        self.head += room;
        append(&mut self.ready, stream, head);
        if rest.is_empty() {
            return;
        }
        self.tail.push_back((stream, rest.to_vec()));
        self.tail_bytes += rest.len();
        while self.tail_bytes > TAIL_BYTES
            && let Some((_, first)) = self.tail.front_mut()
        {
            let excess = (self.tail_bytes - TAIL_BYTES).min(first.len());
            first.drain(..excess);
            self.tail_bytes -= excess;
            self.omitted += excess;
            if first.is_empty() {
                self.tail.pop_front();
            }
        }
    }

    fn take_head(&mut self) -> Chunks {
        std::mem::take(&mut self.ready)
    }

    fn finish(mut self) -> Chunks {
        let mut chunks = self.take_head();
        if self.omitted > 0 {
            let marker = format!("\n… {} bytes omitted …\n", self.omitted);
            append(&mut chunks, UserShellStream::Stderr, marker.as_bytes());
        }
        for (stream, bytes) in self.tail {
            append(&mut chunks, stream, &bytes);
        }
        chunks
    }
}

fn append(chunks: &mut Chunks, stream: UserShellStream, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    match chunks.last_mut() {
        Some((last, chunk)) if *last == stream => chunk.extend_from_slice(bytes),
        _ => chunks.push((stream, bytes.to_vec())),
    }
}

#[cfg(windows)]
fn shell_argv(command: &str) -> Vec<String> {
    vec!["cmd".to_string(), "/C".to_string(), command.to_string()]
}

#[cfg(not(windows))]
fn shell_argv(command: &str) -> Vec<String> {
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.trim().is_empty())
        .unwrap_or_else(|| "/bin/sh".to_string());
    vec![shell, "-lc".to_string(), command.to_string()]
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn request(id: &str, command: &str) -> ShellCommand {
        ShellCommand {
            operation_id: id.to_owned(),
            command: command.to_owned(),
            cwd: std::env::temp_dir(),
            private: false,
            managed_host: false,
        }
    }

    fn running(started: Started) -> mpsc::Receiver<UserShellEvent> {
        match started {
            Started::Running { events, .. } => events,
            Started::Repeated => panic!("the command should have started"),
        }
    }

    /// The command's whole output and exit code.
    async fn finish(mut events: mpsc::Receiver<UserShellEvent>) -> (String, i32) {
        let collect = async {
            let mut output = Vec::new();
            while let Some(event) = events.recv().await {
                match event {
                    UserShellEvent::Started { .. } => {}
                    UserShellEvent::Output { chunk, .. } => output.extend(chunk),
                    UserShellEvent::Finished { exit_code, .. } => {
                        return (String::from_utf8_lossy(&output).into_owned(), exit_code);
                    }
                }
            }
            panic!("the command never finished");
        };
        tokio::time::timeout(Duration::from_secs(20), collect)
            .await
            .expect("the command should finish")
    }

    #[tokio::test]
    async fn a_command_reports_its_folder_output_and_exit_code() {
        let shells = UserShells::default();
        let dir = tempfile::tempdir().expect("temp dir");
        let cwd = dir.path().canonicalize().expect("real path");
        let Started::Running { started, events } = shells
            .start(ShellCommand {
                cwd: cwd.clone(),
                ..request("op", "pwd; echo problem >&2; exit 3")
            })
            .expect("start")
        else {
            panic!("the command should have started");
        };
        assert_eq!(
            started,
            UserShellEvent::Started {
                operation_id: "op".into(),
                command: "pwd; echo problem >&2; exit 3".into(),
                cwd: cwd.clone(),
                private: false,
            }
        );
        let (output, code) = finish(events).await;
        assert!(output.contains(&format!("{}\n", cwd.display())), "{output}");
        assert!(output.contains("problem\n"), "{output}");
        assert_eq!(code, 3);
    }

    #[tokio::test]
    async fn output_is_reported_while_the_command_runs() {
        let shells = UserShells::default();
        let mut events = running(
            shells
                .start(request("op", "echo early; sleep 30"))
                .expect("start"),
        );
        let first = tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("output should not wait for the command to end");
        assert_eq!(
            first,
            Some(UserShellEvent::Output {
                operation_id: "op".into(),
                stream: UserShellStream::Stdout,
                chunk: b"early\n".to_vec(),
            })
        );
    }

    #[tokio::test]
    async fn long_output_keeps_its_start_and_end() {
        let shells = UserShells::default();
        let events = running(shells.start(request("op", "seq 1 200000")).expect("start"));
        let (output, code) = finish(events).await;
        assert_eq!(code, 0);
        assert!(output.starts_with("1\n2\n3\n"));
        assert!(output.ends_with("199999\n200000\n"));
        assert!(output.contains("bytes omitted"));
        assert!(
            output.len() < HEAD_BYTES + TAIL_BYTES + 100,
            "{}",
            output.len()
        );
    }

    #[tokio::test]
    async fn cancelling_and_dropping_stop_a_command() {
        let shells = UserShells::default();
        let one = running(shells.start(request("one", "sleep 60")).expect("start"));
        let two = running(shells.start(request("two", "sleep 60")).expect("start"));
        shells.cancel(Some("one"));
        assert_eq!(
            finish(one).await,
            ("\nCancelled.\n".to_string(), EXIT_CANCELLED)
        );
        drop(shells);
        assert_eq!(finish(two).await.1, EXIT_CANCELLED);
    }

    #[tokio::test]
    async fn a_command_that_runs_too_long_is_stopped() {
        let shells = UserShells::default();
        let events = running(
            shells
                .start_with_timeout(request("op", "sleep 60"), Duration::from_millis(200))
                .expect("start"),
        );
        assert_eq!(finish(events).await.1, EXIT_TIMED_OUT);
    }

    #[tokio::test]
    async fn a_repeated_operation_runs_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let line = format!("echo run >> '{}'", dir.path().join("log").display());
        let shells = UserShells::default();
        finish(running(shells.start(request("op", &line)).expect("start"))).await;
        assert!(matches!(
            shells.start(request("op", &line)).expect("repeat"),
            Started::Repeated
        ));
        let log = std::fs::read_to_string(dir.path().join("log")).expect("log");
        assert_eq!(log, "run\n");
    }

    #[tokio::test]
    async fn only_a_few_commands_run_at_once() {
        let shells = UserShells::default();
        let mut open = Vec::new();
        for id in ["a", "b", "c", "d"] {
            open.push(running(
                shells.start(request(id, "sleep 60")).expect("start"),
            ));
        }
        assert!(shells.start(request("e", "true")).is_err());
        shells.cancel(Some("a"));
        finish(open.remove(0)).await;
        let retried = running(shells.start(request("e", "true")).expect("retry"));
        assert_eq!(finish(retried).await, (String::new(), 0));
    }
}
