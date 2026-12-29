//! The user's own copy of a catalog agent, looked up on `PATH`.

use std::ffi::OsStr;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;
use std::path::Path;
use std::path::PathBuf;

use super::CatalogAgent;

/// Text in every form of the archived Python Kimi CLI (its launcher scripts
/// and its single-file builds) and in no form of Kimi Code.
const PYTHON_KIMI: &[&[u8]] = &[b"kimi_cli"];

/// Text in Go programs: a section name on Linux and macOS, the build ID on
/// macOS and Windows.
const GO_PROGRAM: &[&[u8]] = &[b"gopclntab", b"Go build ID: "];

/// Names an archive may use for its program that say nothing about which agent
/// it is. A program on `PATH` with such a name is left alone.
const COMMON_NAMES: &[&str] = &[
    "acp", "agent", "bash", "bun", "cli", "code", "deno", "launcher", "main", "node", "python",
    "python3", "run", "server", "sh", "start",
];

/// How much of each end of a program is searched for a marker.
const MARKER_WINDOW: u64 = 1024 * 1024;

/// Which programs on `PATH` are an agent.
struct LocalProgram {
    id: &'static str,
    commands: &'static [&'static str],
    /// For a name another program shares: texts of which the program must
    /// contain one (`true`) or must contain none (`false`).
    marker: Option<(&'static [&'static [u8]], bool)>,
}

const fn named(id: &'static str, commands: &'static [&'static str]) -> LocalProgram {
    LocalProgram {
        id,
        commands,
        marker: None,
    }
}

/// Agents whose program name does not follow from their registry entry. An
/// archive entry names its program; an npm or PyPI package name does not. The
/// names below are the packages' own. Left out are programs whose name is too
/// common to trust, such as IBM Bob's `bob` and Nova's `nova`: those agents
/// always run from their package.
const LOCAL_PROGRAMS: &[LocalProgram] = &[
    // The database migration tool `goose` is written in Go, the agent in Rust.
    LocalProgram {
        id: "goose",
        commands: &["goose"],
        marker: Some((GO_PROGRAM, false)),
    },
    LocalProgram {
        id: "kimi-code",
        commands: &["kimi"],
        marker: Some((PYTHON_KIMI, false)),
    },
    LocalProgram {
        id: "kimi",
        commands: &["kimi", "kimi-legacy"],
        marker: Some((PYTHON_KIMI, true)),
    },
    named("auggie", &["auggie"]),
    named("bob", &[]),
    named("cline", &["cline"]),
    named("codebuddy-code", &["codebuddy"]),
    named("deepagents", &["deepagents-acp"]),
    named("dimcode", &["dimcode"]),
    named("factory-droid", &["droid"]),
    named("fast-agent", &["fast-agent-acp"]),
    named("gemini-cli", &["gemini"]),
    named("github-copilot-cli", &["copilot"]),
    named("glm-acp-agent", &["glm-acp-agent"]),
    named("minion-code", &["minion-code"]),
    named("nova", &[]),
    named("qoder", &["qodercli", "qoder"]),
    named("qwen-code", &["qwen"]),
];

/// The program names `agent` may have on `PATH`, best first.
pub(super) fn commands(agent: &CatalogAgent) -> Vec<String> {
    if let Some(known) = known(agent) {
        return known.commands.iter().map(ToString::to_string).collect();
    }
    let mut names: Vec<String> = agent
        .distribution
        .binary
        .values()
        .filter_map(|target| super::archive::program_path(&target.cmd).ok())
        .filter_map(|cmd| Some(cmd.file_name()?.to_str()?.to_owned()))
        .map(|name| match name.rsplit_once('.') {
            Some((stem, "exe" | "cmd" | "bat")) => stem.to_owned(),
            _ => name,
        })
        .filter(|name| !COMMON_NAMES.contains(&name.as_str()))
        .collect();
    names.dedup();
    names
}

/// The first program on `path` that is `agent`.
pub(super) fn find(agent: &CatalogAgent, path: &OsStr) -> Option<PathBuf> {
    let marker = known(agent).and_then(|known| known.marker);
    let cwd = std::env::current_dir().unwrap_or_default();
    commands(agent).into_iter().find_map(|command| {
        which::which_in_all(command, Some(path), &cwd)
            .ok()?
            .find(|program| {
                marker.is_none_or(|(texts, expected)| {
                    contains_any(program, texts).is_ok_and(|found| found == expected)
                })
            })
    })
}

fn known(agent: &CatalogAgent) -> Option<&'static LocalProgram> {
    LOCAL_PROGRAMS.iter().find(|known| known.id == agent.id)
}

/// Whether the start or the end of `program` contains one of `texts`. That is
/// where a program keeps its section names, and a single-file build its table
/// of contents.
fn contains_any(program: &Path, texts: &[&[u8]]) -> std::io::Result<bool> {
    let mut file = std::fs::File::open(program)?;
    let length = file.metadata()?.len();
    let mut searched = Vec::new();
    file.by_ref()
        .take(MARKER_WINDOW)
        .read_to_end(&mut searched)?;
    if length > MARKER_WINDOW {
        let start = length.saturating_sub(MARKER_WINDOW).max(MARKER_WINDOW);
        file.seek(SeekFrom::Start(start))?;
        file.take(MARKER_WINDOW).read_to_end(&mut searched)?;
    }
    Ok(texts
        .iter()
        .any(|text| searched.windows(text.len()).any(|window| window == *text)))
}
