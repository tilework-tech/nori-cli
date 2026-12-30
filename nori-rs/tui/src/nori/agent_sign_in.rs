//! `/login` for an agent whose own command signs in by printing a link and
//! asking for the code the browser shows, such as `agy login --no-browser`.
//!
//! The panel relays the command: it shows what the command last printed and
//! sends one typed or pasted line at a time. It does not interpret the
//! questions, so a later question, such as which plan to use, works like the
//! first. Links go to the transcript, each on a line of its own, where the
//! terminal can open or copy them whole.
//!
//! The command runs only as long as the panel is open. What the user enters
//! goes to the command and nowhere else.

use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use nori_harness::connection::AgentProcess;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::text::Text;
use ratatui::widgets::Block;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::mpsc::unbounded_channel;
use unicode_width::UnicodeWidthChar;

use crate::app_event::AppEvent;
use crate::app_event_sender::AppEventSender;
use crate::bottom_pane::BottomPaneView;
use crate::bottom_pane::CancellationEvent;
use crate::history_cell::PlainHistoryCell;
use crate::render::Insets;
use crate::render::RectExt as _;
use crate::render::renderable::Renderable;
use crate::style::user_message_style;
use crate::tui::FrameRequester;

const PROMPT: &str = "〉";
const PROMPT_WIDTH: u16 = 2;
const CURSOR: &str = "│";
/// Border and padding on each side of the panel.
const FRAME_ROWS: u16 = 1;
const FRAME_COLUMNS: u16 = 2;

/// How the agent's sign-in command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SignInOutcome {
    /// It succeeded, with the last line it printed.
    Finished(String),
    /// It failed, with the reason it gave.
    Failed(String),
    /// The user closed the panel.
    Cancelled,
}

/// What the running command shares with the panel.
#[derive(Default)]
struct Progress {
    /// Printed since the last answer. Empty while the command is busy.
    printed: Vec<u8>,
    ended: bool,
}

fn lock(progress: &Mutex<Progress>) -> MutexGuard<'_, Progress> {
    progress.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct AgentSignInView {
    agent: String,
    input: String,
    progress: Arc<Mutex<Progress>>,
    /// Lines for the command. Dropping it stops the command.
    answers: Option<UnboundedSender<String>>,
}

impl AgentSignInView {
    /// Run `command`, the sign-in of `agent`, for as long as the view is open.
    pub(crate) fn start(
        mut command: tokio::process::Command,
        agent: String,
        app_event_tx: AppEventSender,
        frame_requester: FrameRequester,
    ) -> anyhow::Result<Self> {
        command.stderr(Stdio::piped());
        let process = AgentProcess::spawn(command)?;
        let (answers, answers_rx) = unbounded_channel();
        let progress = Arc::new(Mutex::new(Progress::default()));
        let view = Self {
            agent: agent.clone(),
            input: String::new(),
            progress: progress.clone(),
            answers: Some(answers),
        };
        tokio::spawn(async move {
            let outcome = relay(
                process,
                answers_rx,
                &progress,
                &agent,
                &app_event_tx,
                &frame_requester,
            )
            .await;
            lock(&progress).ended = true;
            app_event_tx.send(AppEvent::AgentSignInEnded { agent, outcome });
        });
        Ok(view)
    }

    fn submit(&mut self) {
        let answer = self.input.trim().to_string();
        let mut progress = lock(&self.progress);
        if answer.is_empty() || progress.printed.is_empty() {
            return;
        }
        progress.printed.clear();
        self.input.clear();
        if let Some(answers) = &self.answers {
            // A command that already ended reports its own outcome.
            let _ = answers.send(answer);
        }
    }

    fn insert(&mut self, text: &str) {
        self.input
            .extend(text.chars().filter(|character| !character.is_control()));
    }

    /// The panel's rows for `width` columns.
    fn lines(&self, width: u16) -> Vec<Line<'static>> {
        let width = usize::from(width.max(1));
        let printed = printed_text(&lock(&self.progress).printed);
        let mut lines: Vec<Line<'static>> = if printed.trim().is_empty() {
            vec![format!("Waiting for {}…", self.agent).dim().into()]
        } else {
            printed
                .trim_matches('\n')
                .lines()
                .map(|line| {
                    if is_link(line) {
                        "  (the link printed above)"
                    } else {
                        line
                    }
                })
                .flat_map(|line| textwrap::wrap(line, width))
                .map(|line| Line::from(line.into_owned()))
                .collect()
        };
        let room = width.saturating_sub(usize::from(PROMPT_WIDTH) + 1);
        lines.extend([
            Line::default(),
            vec![
                PROMPT.into(),
                end_of(&self.input, room).into(),
                CURSOR.dim(),
            ]
            .into(),
            Line::default(),
            "Enter to send · Esc to cancel".dim().into(),
        ]);
        lines
    }
}

impl BottomPaneView for AgentSignInView {
    fn handle_key_event(&mut self, key_event: KeyEvent) {
        if key_event.kind == KeyEventKind::Release {
            return;
        }
        match key_event.code {
            KeyCode::Enter => self.submit(),
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Char(character)
                if !key_event
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.input.push(character);
            }
            _ => {}
        }
    }

    fn is_complete(&self) -> bool {
        self.answers.is_none() || lock(&self.progress).ended
    }

    fn on_ctrl_c(&mut self) -> CancellationEvent {
        self.answers = None;
        CancellationEvent::Handled
    }

    fn handle_paste(&mut self, pasted: String) -> bool {
        self.insert(&pasted);
        true
    }
}

impl Renderable for AgentSignInView {
    fn desired_height(&self, width: u16) -> u16 {
        let rows = self.lines(width.saturating_sub(2 * FRAME_COLUMNS)).len();
        u16::try_from(rows)
            .unwrap_or(u16::MAX)
            .saturating_add(2 * FRAME_ROWS)
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        let inner = area.inset(Insets::vh(FRAME_ROWS, FRAME_COLUMNS));
        Block::bordered()
            .title(format!(" Sign in to {} ", self.agent))
            .border_style(user_message_style())
            .render(area, buf);
        // On a short terminal the input row matters more than the question.
        let mut lines = self.lines(inner.width);
        lines.drain(..lines.len().saturating_sub(usize::from(inner.height)));
        Paragraph::new(Text::from(lines)).render(inner, buf);
    }
}

/// Carry the command's output to the panel and the user's lines to the
/// command until it exits or the panel closes.
async fn relay(
    process: AgentProcess,
    mut answers: UnboundedReceiver<String>,
    progress: &Mutex<Progress>,
    agent: &str,
    app_event_tx: &AppEventSender,
    frame_requester: &FrameRequester,
) -> SignInOutcome {
    let AgentProcess {
        mut stdin,
        mut stdout,
        stderr,
        handle,
    } = process;
    let errors = tokio::spawn(async move {
        let mut text = Vec::new();
        if let Some(mut stderr) = stderr {
            // What arrived before a read error is still worth showing.
            let _ = stderr.read_to_end(&mut text).await;
        }
        printed_text(&text)
    });

    let mut printed_links = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        tokio::select! {
            read = stdout.read(&mut chunk) => {
                let Ok(count @ 1..) = read else { break };
                let mut progress = lock(progress);
                progress.printed.extend_from_slice(&chunk[..count]);
                for link in links(&progress.printed) {
                    if printed_links.contains(&link) {
                        continue;
                    }
                    printed_links.push(link.clone());
                    app_event_tx.send(AppEvent::InsertHistoryCell(Box::new(
                        PlainHistoryCell::new(vec![
                            vec!["• ".dim(), format!("Open this link to sign in to {agent}:").into()].into(),
                            link.cyan().underlined().into(),
                        ]),
                    )));
                }
                frame_requester.schedule_frame();
            }
            answer = answers.recv() => {
                let Some(answer) = answer else {
                    handle.stop().await;
                    return SignInOutcome::Cancelled;
                };
                // A command that stopped reading reports its own outcome.
                let _ = stdin.write_all(format!("{answer}\n").as_bytes()).await;
            }
        }
    }
    drop(stdin);
    tokio::select! {
        () = handle.wait_for_exit() => {}
        None = answers.recv() => {
            handle.stop().await;
            return SignInOutcome::Cancelled;
        }
    }

    let errors = errors.await.unwrap_or_default();
    if handle.exit_code() == Some(0) {
        let printed = printed_text(&lock(progress).printed);
        return SignInOutcome::Finished(
            last_line(&printed).unwrap_or_else(|| "Sign-in finished.".to_string()),
        );
    }
    // The command may log before the line that says what went wrong.
    let reason = errors
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("Error: "))
        .map(str::to_string)
        .or_else(|| last_line(&errors))
        .unwrap_or_else(|| match handle.exit_code() {
            Some(code) => format!("the command exited with code {code}"),
            None => "the command was stopped".to_string(),
        });
    SignInOutcome::Failed(reason.trim_end_matches('.').to_string())
}

fn printed_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .filter(|character| *character == '\n' || !character.is_control())
        .collect()
}

fn last_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map(str::to_string)
}

fn is_link(line: &str) -> bool {
    line.trim_start().starts_with("https://")
}

/// The links whose whole line has arrived.
fn links(printed: &[u8]) -> Vec<String> {
    printed_text(printed)
        .split_inclusive('\n')
        .filter(|line| line.ends_with('\n') && is_link(line))
        .map(|line| line.trim().to_string())
        .collect()
}

/// The end of `text` that fits in `width` columns.
fn end_of(text: &str, width: usize) -> String {
    let mut used = 0;
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, character)| {
            used += character.width().unwrap_or(0);
            used <= width
        })
        .last()
        .map_or(text.len(), |(index, _)| index);
    text[start..].to_string()
}

#[cfg(test)]
#[cfg(unix)]
#[path = "agent_sign_in_tests.rs"]
mod tests;
