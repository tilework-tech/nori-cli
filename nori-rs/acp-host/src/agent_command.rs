//! A local ACP agent given as a command line (`--agent-command`) instead of an
//! `[[agents]]` entry.
//!
//! The command becomes an ordinary `distribution.local` entry, so it launches
//! like any other custom agent. Its slug is derived from the program and
//! arguments: the same command always gets the same slug, which lets a resumed
//! session find its agent, and the slug cannot be that of a built-in agent.

use std::path::Path;

use nori_config::AgentConfigToml;
use nori_config::AgentDistributionToml;
use nori_config::LocalDistribution;
use nori_config::ResolvedDistribution;
use sha2::Digest;
use sha2::Sha256;

use crate::adapter_launch::split_command;
use crate::registry::get_registry;

/// Split `command` into a program and arguments with POSIX shell quoting and
/// build its agent entry. Nothing is expanded and no shell runs it.
pub fn parse_agent_command(command: &str) -> Result<AgentConfigToml, String> {
    let (program, args) =
        split_command(command).map_err(|reason| format!("the command {reason}"))?;
    if program.is_empty() {
        return Err("the command has an empty program name".to_string());
    }
    Ok(AgentConfigToml {
        name: program_name(&program),
        slug: command_slug(&program, &args),
        distribution: AgentDistributionToml {
            local: Some(LocalDistribution {
                launch: Default::default(),
                command: program,
                args,
                env: Default::default(),
            }),
            ..Default::default()
        },
        context_window_size: None,
        auth_hint: None,
        transcript_base_dir: None,
        loading_message: None,
        model_override: None,
    })
}

/// The command line behind `slug` when that agent came from
/// [`parse_agent_command`], quoted so that it parses back to the same agent.
/// None for every built-in or configured agent.
pub fn agent_command_line(slug: &str) -> Option<String> {
    let registered = get_registry()
        .into_iter()
        .find(|agent| agent.slug == slug)?;
    let Some(ResolvedDistribution::Local { command, args, .. }) = registered.distribution else {
        return None;
    };
    if command_slug(&command, &args) != slug {
        return None;
    }
    shlex::try_join(std::iter::once(command.as_str()).chain(args.iter().map(String::as_str))).ok()
}

fn program_name(program: &str) -> String {
    Path::new(program).file_name().map_or_else(
        || program.to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `<program>-<hash of the program and arguments>`. The arguments stay out of
/// the slug because transcripts record it and an argument can be a secret.
fn command_slug(program: &str, args: &[String]) -> String {
    let name: String = program_name(program)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let mut hasher = Sha256::new();
    for word in std::iter::once(program).chain(args.iter().map(String::as_str)) {
        hasher.update(word.as_bytes());
        hasher.update([0]);
    }
    let hash: String = hasher
        .finalize()
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{name}-{hash}")
}
