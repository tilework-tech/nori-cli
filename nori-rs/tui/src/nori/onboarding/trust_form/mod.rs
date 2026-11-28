//! The folder prompt, drawn under the onigiri welcome: the permission mode
//! for this folder, asked exactly as the setup form asks it (Ask, Agent,
//! Approve all, prefilled with Agent), and (when Nori would otherwise show
//! full tool output) whether to use compact tool output here. One Enter
//! accepts the prefilled answers and saves them for the project.
//!
//! Ask marks the project untrusted; Agent marks it trusted; Approve all marks
//! it trusted and saves `approval_policy = "never"` for it. Tool output shows
//! Full until changed and is saved only once the user picks a value, so an
//! untouched answer keeps following the global setting.

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use nori_config::AskForApproval;
use nori_config::NoriConfigEdits;
use nori_config::ToolOutput;
use nori_config::TrustLevel;
use nori_config::resolve_root_git_project_for_trust;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;

use super::KeyboardHandler;
use super::StepState;
use super::StepStateProvider;
use super::TrustDirectorySelection;
use super::setup_form::LABEL_W;
use super::setup_form::Permission;
use super::welcome_step::Density;
use super::welcome_step::Welcome;
use super::welcome_step::WelcomeForm;
use super::welcome_step::WelcomeStep;

/// The trust prompt under the welcome.
pub(crate) type NoriTrustStep = WelcomeStep<TrustForm>;

impl NoriTrustStep {
    /// `follows` is set when the trust prompt comes after the setup form,
    /// so it unrolls as soon as it takes over.
    pub(crate) fn trust(
        nori_home: PathBuf,
        cwd: PathBuf,
        is_git_repo: bool,
        ask_tool_output: bool,
        welcome: Welcome,
        follows: bool,
    ) -> Self {
        WelcomeStep::new(
            TrustForm::new(nori_home, cwd, is_git_repo, ask_tool_output),
            welcome,
            follows,
        )
    }

    pub(crate) fn selection(&self) -> Option<TrustDirectorySelection> {
        self.form.selection()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Permission,
    ToolOutput,
}

pub(crate) struct TrustForm {
    nori_home: PathBuf,
    /// The project the answers are saved for: the git root, else the folder.
    target: PathBuf,
    /// `target` as shown, relative to the home directory when inside it.
    label: String,
    is_git_repo: bool,
    permission: Permission,
    ask_tool_output: bool,
    /// The tool output the user picked; `None` until they pick one.
    tool_output: Option<ToolOutput>,
    cursor: Row,
    done: Option<TrustDirectorySelection>,
}

impl TrustForm {
    pub(crate) fn new(
        nori_home: PathBuf,
        cwd: PathBuf,
        is_git_repo: bool,
        ask_tool_output: bool,
    ) -> Self {
        let target = resolve_root_git_project_for_trust(&cwd).unwrap_or(cwd);
        let label = crate::exec_command::relativize_to_home(&target)
            .map(|p| format!("~/{}", p.display()))
            .unwrap_or_else(|| target.display().to_string());
        Self {
            nori_home,
            target,
            label,
            is_git_repo,
            permission: Permission::Agent,
            ask_tool_output,
            tool_output: None,
            cursor: Row::Permission,
            done: None,
        }
    }

    /// The trust answer, once the form is submitted.
    pub(crate) fn selection(&self) -> Option<TrustDirectorySelection> {
        self.done
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows = vec![Row::Permission];
        if self.ask_tool_output {
            rows.push(Row::ToolOutput);
        }
        rows
    }

    fn step(&mut self, by: i32) {
        let rows = self.rows();
        let at = rows.iter().position(|r| *r == self.cursor).unwrap_or(0) as i32;
        self.cursor = rows[(at + by).clamp(0, rows.len() as i32 - 1) as usize];
    }

    fn change(&mut self, by: i32) {
        match self.cursor {
            Row::Permission => self.permission = self.permission.cycled(by),
            Row::ToolOutput => {
                self.tool_output = Some(match self.shown_tool_output() {
                    ToolOutput::Full => ToolOutput::Compact,
                    ToolOutput::Compact => ToolOutput::Full,
                });
            }
        }
    }

    fn shown_tool_output(&self) -> ToolOutput {
        self.tool_output.unwrap_or(ToolOutput::Full)
    }

    fn submit(&mut self) {
        let (level, selection) = match self.permission {
            Permission::Ask => (TrustLevel::Untrusted, TrustDirectorySelection::DontTrust),
            Permission::Agent | Permission::ApproveAll => {
                (TrustLevel::Trusted, TrustDirectorySelection::Trust)
            }
        };
        let mut edits =
            NoriConfigEdits::new(&self.nori_home).set_project_trust_level(&self.target, level);
        if self.permission == Permission::ApproveAll {
            edits = edits.set_project_approval_policy(&self.target, AskForApproval::Never);
        }
        if let Some(tool_output) = self.tool_output {
            edits = edits.set_project_tool_output(&self.target, tool_output);
        }
        if let Err(e) = edits.apply_blocking() {
            tracing::error!("Failed to save folder permissions: {e:?}");
        }
        self.done = Some(selection);
    }

    fn pointer(&self, row: Row) -> Span<'static> {
        if self.cursor == row {
            "› ".green().bold()
        } else {
            "  ".into()
        }
    }

    fn lines(&self, density: Density) -> Vec<Line<'static>> {
        let gap = density != Density::Tight;
        let note = if self.is_git_repo {
            "in git, so changes can be undone"
        } else {
            "not in git, so changes can't be undone"
        };
        let choice = |text: &str| format!("‹ {text} ›");
        let mut lines = vec![
            Line::from(vec![
                "  ".into(),
                format!("Working in {}", self.label).bold(),
                format!("   {note}").dim(),
            ]),
            Line::from(vec![
                self.pointer(Row::Permission),
                format!("  {:LABEL_W$}", "Permissions").bold(),
                choice(self.permission.label()).green(),
                format!("   {}", self.permission.note()).dim(),
            ]),
        ];
        if self.ask_tool_output {
            if gap {
                lines.push(Line::from(""));
            }
            let (label, note) = match self.shown_tool_output() {
                ToolOutput::Full => ("Full", "every command with all of its output"),
                ToolOutput::Compact => ("Compact", "one line per tool call; Ctrl+O shows all"),
            };
            lines.push(Line::from(vec![
                self.pointer(Row::ToolOutput),
                format!("  {:LABEL_W$}", "Tool output").bold(),
                choice(label).green(),
                format!("   {note}").dim(),
            ]));
        }
        if gap {
            lines.push(Line::from(""));
        }
        lines.push(Line::from(vec![
            "  ".into(),
            "Enter".bold(),
            " start   ".dim(),
            "↑↓".bold(),
            " move   ".dim(),
            "←→".bold(),
            " change   ".dim(),
            "q".bold(),
            " quit".dim(),
        ]));
        lines
    }
}

impl KeyboardHandler for TrustForm {
    fn handle_key_event(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release || self.done.is_some() {
            return;
        }
        match key.code {
            KeyCode::Up | KeyCode::BackTab => self.step(-1),
            KeyCode::Down | KeyCode::Tab => self.step(1),
            KeyCode::Left => self.change(-1),
            KeyCode::Right | KeyCode::Char(' ') => self.change(1),
            KeyCode::Char('c') if self.ask_tool_output => {
                self.tool_output = Some(ToolOutput::Compact);
            }
            KeyCode::Char('f') if self.ask_tool_output => {
                self.tool_output = Some(ToolOutput::Full);
            }
            KeyCode::Enter => self.submit(),
            _ => {}
        }
    }
}

impl StepStateProvider for TrustForm {
    fn get_step_state(&self) -> StepState {
        if self.done.is_some() {
            StepState::Complete
        } else {
            StepState::InProgress
        }
    }
}

impl WelcomeForm for TrustForm {
    fn height(&self, density: Density) -> u16 {
        let tool = u16::from(self.ask_tool_output);
        let gaps = match density {
            Density::Full | Density::Compact => 1 + tool,
            Density::Tight => 0,
        };
        3 + tool + gaps
    }

    fn render_with(&self, density: Density, area: Rect, buf: &mut Buffer) {
        Paragraph::new(self.lines(density)).render(area, buf);
    }
}
