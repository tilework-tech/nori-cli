//! Run one non-interactive command and stream what it prints.
//!
//! Shared by the ACP `terminal/*` client methods and the user's `!` commands.
//! The command gets no stdin and its own process group. Its output is always
//! read to the end, whatever the caller keeps, so a noisy command never blocks.

use std::process::ExitStatus;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

use crate::connection::ChildHandle;
use crate::connection::configure_process_group;

const READ_CHUNK_BYTES: usize = 8192;

/// How long output is still read after the command exits. Its process group is
/// swept at exit, so only a process that left the group can hold a pipe open.
const DRAIN_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

#[derive(Debug)]
pub enum CommandEvent {
    Output {
        stream: OutputStream,
        bytes: Vec<u8>,
    },
    /// Always the last event. `None` when the exit could not be observed.
    Exited(Option<ExitStatus>),
}

/// Spawn `command`. Dropping the handle, or calling
/// [`ChildHandle::request_kill`], kills the command and its process group.
pub fn spawn(
    mut command: tokio::process::Command,
) -> anyhow::Result<(ChildHandle, mpsc::Receiver<CommandEvent>)> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_process_group(&mut command);
    let mut child = command.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let handle = ChildHandle::monitor(child, ())?;

    let (events_tx, events) = mpsc::channel(16);
    let mut exit = handle.exit_receiver();
    tokio::spawn(async move {
        let drained = async {
            tokio::join!(
                forward(stdout, OutputStream::Stdout, &events_tx),
                forward(stderr, OutputStream::Stderr, &events_tx),
            )
        };
        tokio::pin!(drained);
        let exited = async {
            let _ = exit.wait_for(Option::is_some).await;
        };
        tokio::select! {
            _ = &mut drained => {
                let _ = exit.wait_for(Option::is_some).await;
            }
            () = exited => {
                let _ = tokio::time::timeout(DRAIN_GRACE, drained).await;
            }
        }
        let status = *exit.borrow();
        let _ = events_tx.send(CommandEvent::Exited(status)).await;
    });
    Ok((handle, events))
}

async fn forward<R: AsyncRead + Unpin>(
    reader: Option<R>,
    stream: OutputStream,
    events: &mpsc::Sender<CommandEvent>,
) {
    let Some(mut reader) = reader else { return };
    let mut buffer = [0u8; READ_CHUNK_BYTES];
    while let Ok(read @ 1..) = reader.read(&mut buffer).await {
        let bytes = buffer[..read].to_vec();
        // A dropped receiver only means nobody is watching; keep reading so
        // the command does not stall or die on a closed pipe.
        let _ = events.send(CommandEvent::Output { stream, bytes }).await;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn shell(line: &str) -> tokio::process::Command {
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args(["-c", line]);
        command
    }

    async fn collect(mut events: mpsc::Receiver<CommandEvent>) -> (String, Option<i32>) {
        let mut output = Vec::new();
        while let Some(event) = events.recv().await {
            match event {
                CommandEvent::Output { bytes, .. } => output.extend(bytes),
                CommandEvent::Exited(status) => {
                    return (
                        String::from_utf8_lossy(&output).into_owned(),
                        status.and_then(|status| status.code()),
                    );
                }
            }
        }
        panic!("the command never reported its exit");
    }

    #[tokio::test]
    async fn output_arrives_before_the_command_ends() {
        let (_handle, mut events) = spawn(shell("echo early; sleep 30")).expect("spawn");
        let first = tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("output should not wait for the exit");
        assert!(
            matches!(&first, Some(CommandEvent::Output { stream: OutputStream::Stdout, bytes }) if bytes == b"early\n"),
            "{first:?}"
        );
    }

    #[tokio::test]
    async fn a_background_process_does_not_keep_the_command_open() {
        // `setsid` leaves the process group, so the sweep at exit misses it.
        let (_handle, events) = spawn(shell("setsid sleep 30 & echo done; exit 4")).expect("spawn");
        let result = tokio::time::timeout(Duration::from_secs(10), collect(events))
            .await
            .expect("the exit should be reported while the pipe is still open");
        assert_eq!(result, ("done\n".to_string(), Some(4)));
    }

    #[tokio::test]
    async fn killing_the_command_kills_its_children() {
        let dir = tempfile::tempdir().expect("temp dir");
        let marker = dir.path().join("survived");
        let line = format!("(sleep 2; touch '{}') & echo up; wait", marker.display());
        let (handle, mut events) = spawn(shell(&line)).expect("spawn");
        assert!(matches!(
            events.recv().await,
            Some(CommandEvent::Output { .. })
        ));
        handle.request_kill();
        assert_eq!(collect(events).await, (String::new(), None));
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(!marker.exists(), "a child outlived the killed command");
    }
}
