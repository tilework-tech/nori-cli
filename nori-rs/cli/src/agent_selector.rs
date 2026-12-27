//! Which agent selectors may be combined on one command line.
//!
//! Clap rejects `--agent` with `--agent-command` within one command. The root
//! command and a subcommand each parse their own, so this checks across both.

use clap::CommandFactory;
use clap::error::ErrorKind;
use nori_tui::Cli as TuiCli;

use crate::MultitoolCli;
use crate::Subcommand;

/// Reject `--agent-command` beside `--agent`, and on a subcommand that would
/// not run it.
pub(crate) fn check(root: &TuiCli, subcommand: Option<&Subcommand>) -> Result<(), clap::Error> {
    let conflict =
        |message: &str| Err(MultitoolCli::command().error(ErrorKind::ArgumentConflict, message));
    let (runs_command, agent, agent_command) = match subcommand {
        None => (true, false, false),
        Some(Subcommand::Resume(resume)) => (
            true,
            resume.config_overrides.agent.is_some(),
            resume.config_overrides.agent_command.is_some(),
        ),
        Some(Subcommand::Exec(exec)) => (true, exec.agent.is_some(), exec.agent_command.is_some()),
        Some(Subcommand::Cloud(cloud)) => {
            (false, false, cloud.config_overrides.agent_command.is_some())
        }
        Some(
            Subcommand::Host(_)
            | Subcommand::Attach(_)
            | Subcommand::Sandbox(_)
            | Subcommand::Skillsets(_)
            | Subcommand::Auth(_)
            | Subcommand::Execpolicy(_)
            | Subcommand::StdioToUds(_)
            | Subcommand::Completions(_),
        ) => (false, false, false),
    };
    if !(root.agent_command.is_some() || agent_command) {
        return Ok(());
    }
    if !runs_command {
        return conflict(
            "--agent-command works only with `nori`, `nori -p`, `nori exec`, and `nori resume`",
        );
    }
    if root.agent.is_some() || agent {
        return conflict(
            "the argument '--agent <AGENT>' cannot be used with '--agent-command <COMMAND>'",
        );
    }
    Ok(())
}
