//! Client-side ACP `terminal/*` command execution and output buffering.
//!
//! # Security & Scope Caveat
//!
//! Implementing the ACP v1 `terminal/*` client methods (`terminal/create`,
//! `terminal/output`, `terminal/wait_for_exit`, `terminal/kill`, and
//! `terminal/release`) is an **opt-in client execution service**, **not** a
//! sandbox or shell-interception boundary.
//!
//! Whether an agent actually routes shell commands through these methods
//! depends entirely on how the ACP agent server is implemented:
//! - Agents that delegate execution to the client (such as Grok Build) call
//!   `terminal/*` when `clientCapabilities.terminal` is `true`.
//! - Agents whose harness runs commands directly inside its own process or
//!   sandbox (such as Claude Code via `claude-agent-acp` and Codex via
//!   `codex-acp`) ignore `clientCapabilities.terminal` and execute shell
//!   commands themselves. Advertising or disabling `terminal/*` therefore does
//!   **not** restrict or intercept terminal execution for those agents.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Duration;
use std::time::Instant;

use nori_protocol::AcpEvent;
use nori_protocol::acp::v1 as acp;
use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tokio::sync::watch;
use tracing::debug;

use super::ConnectionEvent;
use super::child_lifecycle::ChildHandle;
use super::child_lifecycle::configure_process_group;

/// Default output buffer cap when `CreateTerminalRequest::output_byte_limit` is omitted.
const DEFAULT_OUTPUT_BYTE_LIMIT: usize = 1024 * 1024;

/// Hard upper bound on a single terminal's retained output buffer.
const MAX_OUTPUT_BYTE_LIMIT: usize = 16 * 1024 * 1024;

/// Maximum number of unreleased terminals allowed concurrently on one connection.
const MAX_ACTIVE_TERMINALS: usize = 64;

/// Maximum number of post-release output snapshots retained for embedded tool calls.
const MAX_RELEASED_SNAPSHOTS: usize = 64;

/// Minimum interval between live synthetic `tool_call_update` emissions per terminal.
const STREAM_FLUSH_INTERVAL: Duration = Duration::from_millis(100);

/// Chunk size used when draining piped stdout/stderr.
const READ_CHUNK_BYTES: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ToolAttachment {
    session_id: acp::SessionId,
    tool_call_id: acp::ToolCallId,
}

#[derive(Debug)]
struct OutputBuffer {
    bytes: Vec<u8>,
    limit: usize,
    truncated: bool,
    generation: i64,
    last_flushed_generation: i64,
    last_flush: Option<Instant>,
}

impl OutputBuffer {
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
            truncated: false,
            generation: 0,
            last_flushed_generation: 0,
            last_flush: None,
        }
    }

    fn push(&mut self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        if self.limit == 0 {
            self.truncated = true;
            return;
        }

        if chunk.len() >= self.limit {
            self.bytes.clear();
            let start = chunk.len() - self.limit;
            self.bytes.extend_from_slice(&chunk[start..]);
            self.truncated = true;
            self.trim_leading_utf8_continuations();
            return;
        }

        self.bytes.extend_from_slice(chunk);
        if self.bytes.len() > self.limit {
            let excess = self.bytes.len() - self.limit;
            self.bytes.drain(..excess);
            self.truncated = true;
            self.trim_leading_utf8_continuations();
        }
    }

    fn trim_leading_utf8_continuations(&mut self) {
        let cont = self
            .bytes
            .iter()
            .take_while(|&&b| (b & 0b1100_0000) == 0b1000_0000)
            .count();
        if cont > 0 {
            self.bytes.drain(..cont);
        }
    }

    fn snapshot(&self) -> (String, bool) {
        let text = String::from_utf8_lossy(&self.bytes);
        if text.len() <= self.limit {
            return (text.into_owned(), self.truncated);
        }
        // Invalid binary bytes can expand to 3-byte U+FFFD; trim from the front
        // on a UTF-8 character boundary to guarantee `output.len() <= limit`.
        let mut start = text.len() - self.limit;
        while start < text.len() && !text.is_char_boundary(start) {
            start += 1;
        }
        (text[start..].to_string(), true)
    }

    fn take_throttled_snapshot(&mut self, force: bool) -> Option<String> {
        if self.generation == self.last_flushed_generation {
            return None;
        }
        let now = Instant::now();
        if !force
            && let Some(last) = self.last_flush
            && now.saturating_duration_since(last) < STREAM_FLUSH_INTERVAL
        {
            return None;
        }
        self.last_flushed_generation = self.generation;
        self.last_flush = Some(now);
        let (text, _) = self.snapshot();
        (!text.is_empty()).then_some(text)
    }
}

pub(super) struct TerminalEntry {
    session_id: acp::SessionId,
    handle: ChildHandle,
    output: Arc<Mutex<OutputBuffer>>,
    exit_rx: watch::Receiver<Option<acp::TerminalExitStatus>>,
}

impl TerminalEntry {
    pub(super) fn output_snapshot(&self) -> acp::TerminalOutputResponse {
        let (output, truncated) = self
            .output
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .snapshot();
        let exit_status = self.exit_rx.borrow().clone();
        acp::TerminalOutputResponse::new(output, truncated).exit_status(exit_status)
    }

    pub(super) async fn wait_for_exit(&self) -> acp::TerminalExitStatus {
        let mut exit_rx = self.exit_rx.clone();
        let _ = exit_rx.wait_for(Option::is_some).await;
        exit_rx.borrow().clone().unwrap_or_default()
    }

    pub(super) fn kill(&self) {
        self.handle.request_kill();
    }
}

#[derive(Default)]
struct RegistryState {
    active: HashMap<acp::TerminalId, Arc<TerminalEntry>>,
    attachments: HashMap<acp::TerminalId, Vec<ToolAttachment>>,
    released_snapshots: VecDeque<(acp::TerminalId, String)>,
}

impl RegistryState {
    fn snapshot_text(&self, terminal_id: &acp::TerminalId) -> Option<String> {
        if let Some(entry) = self.active.get(terminal_id) {
            let (text, _) = entry
                .output
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .snapshot();
            return (!text.is_empty()).then_some(text);
        }
        self.released_snapshots
            .iter()
            .rev()
            .find(|(id, _)| id == terminal_id)
            .map(|(_, text)| text.clone())
            .filter(|text| !text.is_empty())
    }

    fn record_released_snapshot(&mut self, terminal_id: acp::TerminalId, text: String) {
        if text.is_empty() {
            return;
        }
        if self.released_snapshots.len() >= MAX_RELEASED_SNAPSHOTS {
            self.released_snapshots.pop_front();
        }
        self.released_snapshots.push_back((terminal_id, text));
    }

    fn attach(&mut self, terminal_id: acp::TerminalId, attachment: ToolAttachment) {
        let list = self.attachments.entry(terminal_id).or_default();
        if !list.contains(&attachment) {
            list.push(attachment);
        }
    }

    fn detach_tool_call(&mut self, session_id: &acp::SessionId, tool_call_id: &acp::ToolCallId) {
        self.attachments.retain(|_, list| {
            list.retain(|item| {
                !(item.session_id == *session_id && item.tool_call_id == *tool_call_id)
            });
            !list.is_empty()
        });
    }
}

/// Manages client-side ACP `terminal/*` processes for a single [`AcpConnection`].
///
/// See the module documentation for the scope caveat: this only handles commands
/// delegated by agents that call ACP `terminal/*` methods, and does not restrict
/// agents that execute commands in their own harness or sandbox.
pub(super) struct TerminalRegistry {
    default_cwd: PathBuf,
    worktree: Arc<OnceLock<PathBuf>>,
    event_tx: mpsc::Sender<ConnectionEvent>,
    state: Arc<Mutex<RegistryState>>,
}

impl TerminalRegistry {
    pub(super) fn new(
        default_cwd: PathBuf,
        worktree: Arc<OnceLock<PathBuf>>,
        event_tx: mpsc::Sender<ConnectionEvent>,
    ) -> Self {
        Self {
            default_cwd,
            worktree,
            event_tx,
            state: Arc::new(Mutex::new(RegistryState::default())),
        }
    }

    pub(super) fn create(
        &self,
        request: acp::CreateTerminalRequest,
    ) -> Result<acp::CreateTerminalResponse, acp::Error> {
        if request.command.trim().is_empty() {
            return Err(acp::Error::invalid_params().data("terminal command must not be empty"));
        }

        let cwd = match request.cwd {
            Some(path) => {
                if !path.is_absolute() {
                    return Err(
                        acp::Error::invalid_params().data("terminal cwd must be an absolute path")
                    );
                }
                if !path.is_dir() {
                    return Err(acp::Error::invalid_params().data(format!(
                        "terminal cwd is not a directory: {}",
                        path.display()
                    )));
                }
                path
            }
            None => self
                .worktree
                .get()
                .cloned()
                .unwrap_or_else(|| self.default_cwd.clone()),
        };

        {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.active.len() >= MAX_ACTIVE_TERMINALS {
                return Err(acp::Error::internal_error().data(format!(
                    "maximum active terminals ({MAX_ACTIVE_TERMINALS}) reached"
                )));
            }
        }

        let output_byte_limit =
            request
                .output_byte_limit
                .map_or(DEFAULT_OUTPUT_BYTE_LIMIT, |limit| {
                    usize::try_from(limit)
                        .unwrap_or(MAX_OUTPUT_BYTE_LIMIT)
                        .min(MAX_OUTPUT_BYTE_LIMIT)
                });

        // ACP v1 describes `command` as a program with separate `args`, but Grok
        // Build sends a whole command line in `command` and leaves `args` empty.
        // Checking for a program file first keeps paths with spaces working.
        let mut cmd = if request.args.is_empty() && !cwd.join(&request.command).is_file() {
            shell_command(&request.command)
        } else {
            let mut cmd = tokio::process::Command::new(&request.command);
            cmd.args(&request.args);
            cmd
        };
        cmd.current_dir(&cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for var in &request.env {
            cmd.env(&var.name, &var.value);
        }
        configure_process_group(&mut cmd);

        let mut child = cmd.spawn().map_err(|err| {
            acp::Error::internal_error().data(format!(
                "Failed to spawn terminal command '{}': {err}",
                request.command
            ))
        })?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let handle = ChildHandle::monitor(child, ()).map_err(|err| {
            acp::Error::internal_error().data(format!("Failed to monitor terminal process: {err}"))
        })?;

        let terminal_id = acp::TerminalId::new(format!("term_{}", uuid::Uuid::new_v4().simple()));
        let output = Arc::new(Mutex::new(OutputBuffer::new(output_byte_limit)));
        let (exit_tx, exit_rx) = watch::channel(None);

        let stdout_task = stdout.map(|reader| {
            tokio::spawn(drain_stream(
                reader,
                Arc::clone(&output),
                Arc::clone(&self.state),
                terminal_id.clone(),
                self.event_tx.clone(),
            ))
        });
        let stderr_task = stderr.map(|reader| {
            tokio::spawn(drain_stream(
                reader,
                Arc::clone(&output),
                Arc::clone(&self.state),
                terminal_id.clone(),
                self.event_tx.clone(),
            ))
        });

        let mut process_exit_rx = handle.exit_rx.clone();
        let output_for_exit = Arc::clone(&output);
        let state_for_exit = Arc::clone(&self.state);
        let id_for_exit = terminal_id.clone();
        let event_tx_for_exit = self.event_tx.clone();
        tokio::spawn(async move {
            let _ = process_exit_rx.wait_for(Option::is_some).await;
            if let Some(task) = stdout_task {
                let _ = task.await;
            }
            if let Some(task) = stderr_task {
                let _ = task.await;
            }
            // Flush final embedded tool-call output before publishing exit status
            // so `wait_for_exit` callers always observe drained output first.
            flush_attachments(
                &output_for_exit,
                &state_for_exit,
                &id_for_exit,
                &event_tx_for_exit,
                true,
            )
            .await;

            let raw_status = *process_exit_rx.borrow();
            exit_tx.send_replace(Some(to_terminal_exit_status(raw_status)));
        });

        let entry = Arc::new(TerminalEntry {
            session_id: request.session_id,
            handle,
            output,
            exit_rx,
        });

        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .active
            .insert(terminal_id.clone(), entry);

        Ok(acp::CreateTerminalResponse::new(terminal_id))
    }

    pub(super) fn get(
        &self,
        session_id: &acp::SessionId,
        terminal_id: &acp::TerminalId,
    ) -> Result<Arc<TerminalEntry>, acp::Error> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(entry) = state.active.get(terminal_id) else {
            return Err(acp::Error::resource_not_found(Some(
                terminal_id.to_string(),
            )));
        };
        if entry.session_id != *session_id {
            return Err(acp::Error::resource_not_found(Some(
                terminal_id.to_string(),
            )));
        }
        Ok(Arc::clone(entry))
    }

    pub(super) fn output(
        &self,
        request: &acp::TerminalOutputRequest,
    ) -> Result<acp::TerminalOutputResponse, acp::Error> {
        let entry = self.get(&request.session_id, &request.terminal_id)?;
        Ok(entry.output_snapshot())
    }

    pub(super) fn kill(
        &self,
        request: &acp::KillTerminalRequest,
    ) -> Result<acp::KillTerminalResponse, acp::Error> {
        let entry = self.get(&request.session_id, &request.terminal_id)?;
        entry.kill();
        Ok(acp::KillTerminalResponse::new())
    }

    pub(super) fn release(
        &self,
        request: &acp::ReleaseTerminalRequest,
    ) -> Result<acp::ReleaseTerminalResponse, acp::Error> {
        let entry = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match state.active.get(&request.terminal_id) {
                Some(entry) if entry.session_id == request.session_id => {}
                _ => {
                    return Err(acp::Error::resource_not_found(Some(
                        request.terminal_id.to_string(),
                    )));
                }
            }
            let entry = state.active.remove(&request.terminal_id);
            let had_attachments = state.attachments.remove(&request.terminal_id).is_some();
            if had_attachments && let Some(ref entry) = entry {
                let (text, _) = entry
                    .output
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .snapshot();
                state.record_released_snapshot(request.terminal_id.clone(), text);
            }
            entry
        };

        if let Some(entry) = entry {
            entry.kill();
        }
        Ok(acp::ReleaseTerminalResponse::new())
    }

    /// Kill and drop every unreleased terminal owned by `session_id`.
    pub(super) fn release_session(&self, session_id: &str) {
        let mut removed = Vec::new();
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut removed_ids = Vec::new();
            state.active.retain(|id, entry| {
                if entry.session_id.0.as_ref() == session_id {
                    removed_ids.push(id.clone());
                    removed.push(Arc::clone(entry));
                    false
                } else {
                    true
                }
            });
            for id in removed_ids {
                state.attachments.remove(&id);
            }
        }
        for entry in removed {
            entry.kill();
        }
    }

    /// Kill and drop all active terminals on connection shutdown or drop.
    pub(super) fn kill_all(&self) {
        let removed: Vec<Arc<TerminalEntry>> = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.attachments.clear();
            state.active.drain().map(|(_, entry)| entry).collect()
        };
        for entry in removed {
            entry.kill();
        }
    }

    /// Track embedded `ToolCallContent::Terminal` references and inline captured
    /// text output so every downstream client (TUI, `nori attach`, `nori exec`,
    /// Nori Native, and replay) renders live and post-release terminal output.
    pub(super) fn enrich_notification(&self, notification: &mut acp::SessionNotification) {
        let session_id = notification.session_id.clone();
        match &mut notification.update {
            acp::SessionUpdate::ToolCall(tool_call) => {
                let is_final = matches!(
                    tool_call.status,
                    acp::ToolCallStatus::Completed | acp::ToolCallStatus::Failed
                );
                self.enrich_tool_content(
                    &session_id,
                    &tool_call.tool_call_id,
                    &mut tool_call.content,
                    is_final,
                );
            }
            acp::SessionUpdate::ToolCallUpdate(update) => {
                let is_final = matches!(
                    update.fields.status,
                    Some(acp::ToolCallStatus::Completed | acp::ToolCallStatus::Failed)
                );
                if let Some(content) = update.fields.content.as_mut() {
                    self.enrich_tool_content(&session_id, &update.tool_call_id, content, is_final);
                } else if is_final {
                    self.state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .detach_tool_call(&session_id, &update.tool_call_id);
                }
            }
            _ => {}
        }
    }

    fn enrich_tool_content(
        &self,
        session_id: &acp::SessionId,
        tool_call_id: &acp::ToolCallId,
        content: &mut Vec<acp::ToolCallContent>,
        is_final: bool,
    ) {
        let terminal_ids: Vec<acp::TerminalId> = content
            .iter()
            .filter_map(|item| match item {
                acp::ToolCallContent::Terminal(t) => Some(t.terminal_id.clone()),
                _ => None,
            })
            .collect();
        if terminal_ids.is_empty() {
            if is_final {
                self.state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .detach_tool_call(session_id, tool_call_id);
            }
            return;
        }

        let has_text = content.iter().any(|item| {
            matches!(
                item,
                acp::ToolCallContent::Content(acp::Content {
                    content: acp::ContentBlock::Text(_),
                    ..
                })
            )
        });

        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut combined = String::new();
        for id in &terminal_ids {
            if !is_final {
                state.attach(
                    id.clone(),
                    ToolAttachment {
                        session_id: session_id.clone(),
                        tool_call_id: tool_call_id.clone(),
                    },
                );
            }
            if !has_text && let Some(text) = state.snapshot_text(id) {
                combined.push_str(&text);
            }
        }
        if is_final {
            state.detach_tool_call(session_id, tool_call_id);
        }
        drop(state);

        if !has_text && !combined.is_empty() {
            content.push(acp::ToolCallContent::Content(acp::Content::new(
                acp::ContentBlock::Text(acp::TextContent::new(combined)),
            )));
        }
    }
}

/// Run `line` in the platform's standard shell. Agents quote command lines for
/// a POSIX shell, so this does not use `$SHELL`, which may be fish or similar.
#[cfg(not(windows))]
fn shell_command(line: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new("/bin/sh");
    cmd.arg("-c").arg(line);
    cmd
}

#[cfg(windows)]
fn shell_command(line: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new("cmd");
    // `cmd` parses the rest of its command line itself, so the line must not
    // get the C runtime's argument quoting.
    cmd.arg("/C").raw_arg(line);
    cmd
}

async fn drain_stream<R: AsyncRead + Unpin>(
    mut reader: R,
    output: Arc<Mutex<OutputBuffer>>,
    state: Arc<Mutex<RegistryState>>,
    terminal_id: acp::TerminalId,
    event_tx: mpsc::Sender<ConnectionEvent>,
) {
    let mut buf = [0u8; READ_CHUNK_BYTES];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                output
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(&buf[..n]);
                flush_attachments(&output, &state, &terminal_id, &event_tx, false).await;
            }
            Err(err) => {
                debug!("Terminal {terminal_id} stream read ended with error: {err}");
                break;
            }
        }
    }
}

async fn flush_attachments(
    output: &Arc<Mutex<OutputBuffer>>,
    state: &Arc<Mutex<RegistryState>>,
    terminal_id: &acp::TerminalId,
    event_tx: &mpsc::Sender<ConnectionEvent>,
    force: bool,
) {
    let attachments: Vec<ToolAttachment> = {
        let guard = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .attachments
            .get(terminal_id)
            .cloned()
            .unwrap_or_default()
    };
    if attachments.is_empty() {
        return;
    }

    let Some(text) = output
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take_throttled_snapshot(force)
    else {
        return;
    };

    for attachment in attachments {
        let fields = acp::ToolCallUpdateFields::new().content(vec![
            acp::ToolCallContent::Terminal(acp::Terminal::new(terminal_id.clone())),
            acp::ToolCallContent::Content(acp::Content::new(acp::ContentBlock::Text(
                acp::TextContent::new(text.clone()),
            ))),
        ]);
        let update = acp::SessionUpdate::ToolCallUpdate(acp::ToolCallUpdate::new(
            attachment.tool_call_id,
            fields,
        ));
        let notification = acp::SessionNotification::new(attachment.session_id, update.clone());
        let _ = event_tx
            .send(ConnectionEvent::Acp(Box::new(AcpEvent::Notification(
                acp::AgentNotification::SessionNotification(notification),
            ))))
            .await;
        let _ = event_tx.send(ConnectionEvent::SessionUpdate(update)).await;
    }
}

fn to_terminal_exit_status(status: Option<std::process::ExitStatus>) -> acp::TerminalExitStatus {
    let Some(status) = status else {
        return acp::TerminalExitStatus::new();
    };
    let exit_code = status.code().and_then(|code| u32::try_from(code).ok());
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.signal().map(unix_signal_name)
    };
    #[cfg(not(unix))]
    let signal: Option<String> = None;

    acp::TerminalExitStatus::new()
        .exit_code(exit_code)
        .signal(signal)
}

#[cfg(unix)]
fn unix_signal_name(sig: i32) -> String {
    match sig {
        libc::SIGHUP => "SIGHUP".to_string(),
        libc::SIGINT => "SIGINT".to_string(),
        libc::SIGQUIT => "SIGQUIT".to_string(),
        libc::SIGILL => "SIGILL".to_string(),
        libc::SIGABRT => "SIGABRT".to_string(),
        libc::SIGFPE => "SIGFPE".to_string(),
        libc::SIGKILL => "SIGKILL".to_string(),
        libc::SIGSEGV => "SIGSEGV".to_string(),
        libc::SIGPIPE => "SIGPIPE".to_string(),
        libc::SIGALRM => "SIGALRM".to_string(),
        libc::SIGTERM => "SIGTERM".to_string(),
        other => format!("SIG{other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use tempfile::tempdir;

    fn test_registry(cwd: PathBuf) -> (TerminalRegistry, mpsc::Receiver<ConnectionEvent>) {
        let (tx, rx) = mpsc::channel(64);
        (
            TerminalRegistry::new(cwd, Arc::new(OnceLock::new()), tx),
            rx,
        )
    }

    #[test]
    fn output_buffer_truncates_from_front_on_utf8_char_boundary() {
        let mut buf = OutputBuffer::new(5);
        // "a" (1) + "🦀" (4) + "b" (1) = 6 bytes; keeping tail of <=5 bytes leaves "🦀b" (5 bytes).
        buf.push("a🦀b".as_bytes());
        assert_eq!(buf.snapshot(), ("🦀b".to_string(), true));

        let mut buf_mid = OutputBuffer::new(4);
        // Tail of 4 bytes cuts into "🦀"; advancing past continuations leaves "b" (1 byte).
        buf_mid.push("a🦀b".as_bytes());
        assert_eq!(buf_mid.snapshot(), ("b".to_string(), true));
    }

    #[test]
    fn output_buffer_preserves_multibyte_char_split_across_reads() {
        let mut buf = OutputBuffer::new(64);
        let crab = "🦀".as_bytes();
        buf.push(&crab[..2]);
        buf.push(&crab[2..]);
        assert_eq!(buf.snapshot(), ("🦀".to_string(), false));
    }

    #[test]
    fn output_buffer_zero_limit_marks_truncated_and_stays_empty() {
        let mut buf = OutputBuffer::new(0);
        buf.push(b"hello");
        assert_eq!(buf.snapshot(), (String::new(), true));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn create_wait_output_and_release_lifecycle() {
        let dir = tempdir().expect("temp dir");
        let (registry, _rx) = test_registry(dir.path().to_path_buf());
        let session = acp::SessionId::new("sess-1");

        let created = registry
            .create(
                acp::CreateTerminalRequest::new(session.clone(), "sh")
                    .args(vec![
                        "-c".into(),
                        "printf 'out:%s' \"$FOO\"; printf 'err' >&2".into(),
                    ])
                    .env(vec![acp::EnvVariable::new("FOO", "bar")]),
            )
            .expect("create terminal");

        let entry = registry
            .get(&session, &created.terminal_id)
            .expect("lookup terminal");
        let status = entry.wait_for_exit().await;
        assert_eq!(status.exit_code, Some(0));
        assert_eq!(status.signal, None);

        let out = registry
            .output(&acp::TerminalOutputRequest::new(
                session.clone(),
                created.terminal_id.clone(),
            ))
            .expect("terminal output");
        assert!(out.output.contains("out:bar"));
        assert!(out.output.contains("err"));
        assert!(!out.truncated);
        assert_eq!(out.exit_status, Some(status));

        registry
            .release(&acp::ReleaseTerminalRequest::new(
                session.clone(),
                created.terminal_id.clone(),
            ))
            .expect("release terminal");

        let err = registry
            .output(&acp::TerminalOutputRequest::new(
                session,
                created.terminal_id,
            ))
            .expect_err("released terminal must not be accessible");
        assert_eq!(i32::from(err.code), -32002);
    }

    #[cfg(unix)]
    async fn run_to_exit(
        registry: &TerminalRegistry,
        request: acp::CreateTerminalRequest,
    ) -> (String, Option<u32>) {
        let session = request.session_id.clone();
        let created = registry.create(request).expect("create terminal");
        let entry = registry
            .get(&session, &created.terminal_id)
            .expect("lookup terminal");
        let status = entry.wait_for_exit().await;
        (entry.output_snapshot().output, status.exit_code)
    }

    /// Grok Build sends the whole command line in `command`, with no `args`.
    #[cfg(unix)]
    #[tokio::test]
    async fn command_line_without_args_runs_in_a_shell() {
        let dir = tempdir().expect("temp dir");
        let (registry, _rx) = test_registry(dir.path().to_path_buf());
        let session = acp::SessionId::new("sess-line");

        let quoted = run_to_exit(
            &registry,
            acp::CreateTerminalRequest::new(
                session.clone(),
                r#"/bin/sh -c 'printf "%s\n" "two words" | tr a-z A-Z; exit 3'"#,
            ),
        )
        .await;
        assert_eq!(quoted, ("TWO WORDS\n".to_string(), Some(3)));

        // Longer than any path or file name the system accepts.
        let long = "x".repeat(8192);
        let long_line = run_to_exit(
            &registry,
            acp::CreateTerminalRequest::new(session, format!("printf %s {long}")),
        )
        .await;
        assert_eq!(long_line, (long, Some(0)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn program_path_with_spaces_and_no_args_runs_directly() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().expect("temp dir");
        let program = dir.path().join("my tool");
        std::fs::write(&program, "#!/bin/sh\nprintf ran\n").expect("write program");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("make executable");
        let (registry, _rx) = test_registry(dir.path().to_path_buf());

        let result = run_to_exit(
            &registry,
            acp::CreateTerminalRequest::new(
                acp::SessionId::new("sess-path"),
                program.display().to_string(),
            ),
        )
        .await;
        assert_eq!(result, ("ran".to_string(), Some(0)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn explicit_args_are_never_reinterpreted_by_a_shell() {
        let dir = tempdir().expect("temp dir");
        let (registry, _rx) = test_registry(dir.path().to_path_buf());

        let result = run_to_exit(
            &registry,
            acp::CreateTerminalRequest::new(acp::SessionId::new("sess-args"), "printf")
                .args(vec!["%s".into(), "$HOME; echo no".into()]),
        )
        .await;
        assert_eq!(result, ("$HOME; echo no".to_string(), Some(0)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn kill_terminates_process_without_releasing_terminal_id() {
        let dir = tempdir().expect("temp dir");
        let (registry, _rx) = test_registry(dir.path().to_path_buf());
        let session = acp::SessionId::new("sess-kill");

        let created = registry
            .create(
                acp::CreateTerminalRequest::new(session.clone(), "sh")
                    .args(vec!["-c".into(), "echo started; sleep 30".into()]),
            )
            .expect("create terminal");

        // Wait briefly for initial output before killing.
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let snap = registry
                    .output(&acp::TerminalOutputRequest::new(
                        session.clone(),
                        created.terminal_id.clone(),
                    ))
                    .expect("output");
                if snap.output.contains("started") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("initial output should appear");

        registry
            .kill(&acp::KillTerminalRequest::new(
                session.clone(),
                created.terminal_id.clone(),
            ))
            .expect("kill terminal");

        let entry = registry
            .get(&session, &created.terminal_id)
            .expect("terminal should stay valid after kill");
        let status = tokio::time::timeout(Duration::from_secs(3), entry.wait_for_exit())
            .await
            .expect("killed process should exit promptly");
        assert_eq!(status.exit_code, None);
        assert_eq!(status.signal.as_deref(), Some("SIGKILL"));

        let out = registry
            .output(&acp::TerminalOutputRequest::new(
                session.clone(),
                created.terminal_id.clone(),
            ))
            .expect("output remains readable after kill");
        assert!(out.output.contains("started"));
        assert_eq!(out.exit_status, Some(status));

        registry
            .release(&acp::ReleaseTerminalRequest::new(
                session,
                created.terminal_id,
            ))
            .expect("release after kill");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_relative_cwd_and_mismatched_session_id() {
        let dir = tempdir().expect("temp dir");
        let (registry, _rx) = test_registry(dir.path().to_path_buf());
        let session_a = acp::SessionId::new("sess-a");
        let session_b = acp::SessionId::new("sess-b");

        let bad_cwd = registry
            .create(
                acp::CreateTerminalRequest::new(session_a.clone(), "true")
                    .cwd(PathBuf::from("relative/path")),
            )
            .expect_err("relative cwd must be rejected");
        assert_eq!(i32::from(bad_cwd.code), -32602);

        let created = registry
            .create(acp::CreateTerminalRequest::new(session_a.clone(), "true"))
            .expect("create terminal");
        let wrong_session = registry
            .output(&acp::TerminalOutputRequest::new(
                session_b,
                created.terminal_id.clone(),
            ))
            .expect_err("other session must not access terminal");
        assert_eq!(i32::from(wrong_session.code), -32002);

        registry.release_session("sess-a");
        let gone = registry
            .output(&acp::TerminalOutputRequest::new(
                session_a,
                created.terminal_id,
            ))
            .expect_err("release_session must drop session terminals");
        assert_eq!(i32::from(gone.code), -32002);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn enrich_notification_inlines_output_and_retains_after_release() {
        let dir = tempdir().expect("temp dir");
        let (registry, _rx) = test_registry(dir.path().to_path_buf());
        let session = acp::SessionId::new("sess-embed");

        let created = registry
            .create(
                acp::CreateTerminalRequest::new(session.clone(), "sh")
                    .args(vec!["-c".into(), "printf 'embedded-ok'".into()]),
            )
            .expect("create terminal");
        registry
            .get(&session, &created.terminal_id)
            .expect("entry")
            .wait_for_exit()
            .await;

        let mut start_note = acp::SessionNotification::new(
            session.clone(),
            acp::SessionUpdate::ToolCall(
                acp::ToolCall::new("call-1", "Run command")
                    .status(acp::ToolCallStatus::InProgress)
                    .content(vec![acp::ToolCallContent::Terminal(acp::Terminal::new(
                        created.terminal_id.clone(),
                    ))]),
            ),
        );
        registry.enrich_notification(&mut start_note);
        let acp::SessionUpdate::ToolCall(tc) = &start_note.update else {
            panic!("expected ToolCall");
        };
        assert_eq!(tc.content.len(), 2);
        assert!(matches!(
            &tc.content[1],
            acp::ToolCallContent::Content(acp::Content {
                content: acp::ContentBlock::Text(t),
                ..
            }) if t.text == "embedded-ok"
        ));

        registry
            .release(&acp::ReleaseTerminalRequest::new(
                session.clone(),
                created.terminal_id.clone(),
            ))
            .expect("release");

        let mut after_release = acp::SessionNotification::new(
            session,
            acp::SessionUpdate::ToolCallUpdate(acp::ToolCallUpdate::new(
                "call-1",
                acp::ToolCallUpdateFields::new()
                    .status(acp::ToolCallStatus::Completed)
                    .content(vec![acp::ToolCallContent::Terminal(acp::Terminal::new(
                        created.terminal_id,
                    ))]),
            )),
        );
        registry.enrich_notification(&mut after_release);
        let acp::SessionUpdate::ToolCallUpdate(upd) = &after_release.update else {
            panic!("expected ToolCallUpdate");
        };
        let items = upd.fields.content.as_ref().expect("content");
        assert!(matches!(
            &items[1],
            acp::ToolCallContent::Content(acp::Content {
                content: acp::ContentBlock::Text(t),
                ..
            }) if t.text == "embedded-ok"
        ));
    }
}
