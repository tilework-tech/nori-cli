use strum::IntoEnumIterator;
use strum_macros::AsRefStr;
use strum_macros::EnumIter;
use strum_macros::EnumString;
use strum_macros::IntoStaticStr;

/// Where a builtin command can run: on the local machine only, only against a
/// cloud (remote-VM) session, or anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandScope {
    /// Operates on the local machine; meaningless when the agent runs on a
    /// remote VM (cloud session).
    LocalOnly,
    /// Only meaningful against a cloud session (needs `session/close`).
    CloudOnly,
    /// Meaningful for every session type.
    Universal,
}

/// Commands that can be invoked by starting a message with a leading slash.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, EnumIter, AsRefStr, IntoStaticStr,
)]
#[strum(serialize_all = "kebab-case")]
pub enum SlashCommand {
    // DO NOT ALPHA-SORT! Enum order is presentation order in the popup, so
    // more frequently used commands should be listed first.
    Agent,
    Model,
    Config,
    Approvals,
    Settings,
    Vim,
    Goal,
    New,
    Sessions,
    Delegate,
    Resume,
    ResumeViewonly,
    Close,
    Init,
    Compact,
    Undo,
    Browse,
    Diff,
    Mention,
    Status,
    Context,
    Memory,
    FirstPrompt,
    Mcp,
    Login,
    Logout,
    ApiKey,
    Quit,
    Exit,
    SwitchSkillset,
    Worktree,
    Fork,
    Browser,
    Screen,
    InstallNoriTv,
    UpdateNoriTv,
}

impl SlashCommand {
    /// User-visible description shown in the popup.
    pub fn description(self) -> &'static str {
        match self {
            SlashCommand::Agent => "switch between available ACP agents",
            SlashCommand::New => "start a new chat during a conversation",
            SlashCommand::Sessions => "list sessions and move between them",
            SlashCommand::Delegate => "delegate a task: /delegate <agent> <task>",
            SlashCommand::Resume => "resume a previous session",
            SlashCommand::ResumeViewonly => "view a previous session transcript (read-only)",
            SlashCommand::Close => "close (release) the current session and start a fresh chat",
            SlashCommand::Init => "create an AGENTS.md file with instructions for Nori",
            SlashCommand::Compact => "summarize conversation to prevent hitting the context limit",
            SlashCommand::Undo => "ask Nori to undo a turn",
            SlashCommand::Quit | SlashCommand::Exit => "exit Nori",
            SlashCommand::Browse => "open a file manager to browse and edit files",
            SlashCommand::Diff => "show git diff (including untracked files)",
            SlashCommand::Mention => "mention a file",
            SlashCommand::Status => "show current session configuration and context window usage",
            SlashCommand::Context => "visualize context usage and inspect local instructions",
            SlashCommand::Memory => "show the contents of all active instruction files",
            SlashCommand::FirstPrompt => "show the first prompt from this session",
            SlashCommand::Model => "choose what model and reasoning effort to use",
            SlashCommand::Config => "configure ACP agent settings (if exposed by the agent)",
            SlashCommand::Approvals => "set how this session asks for approval",
            SlashCommand::Settings => "configure nori CLI settings (theme, hotkeys, layout, …)",
            SlashCommand::Vim => "configure Vim mode and Enter key behavior",
            SlashCommand::Goal => "set or view the goal for a long-running task",
            SlashCommand::Mcp => "manage MCP server connections",
            SlashCommand::Login => "log in to the current agent",
            SlashCommand::Logout => "show logout instructions",
            SlashCommand::ApiKey => {
                "choose whether the agent uses its own login or a saved API key"
            }
            SlashCommand::SwitchSkillset => "switch between available skillsets",
            SlashCommand::Fork => "branch at a completed turn or resume a related chat",
            SlashCommand::Worktree => "move this chat to a new git worktree at HEAD",
            SlashCommand::Browser => "open a Chrome browser the agent can control via CDP",
            SlashCommand::Screen => "switch between the inline and the full-screen view",
            SlashCommand::InstallNoriTv => "install Nori TV on a TV and choose who can send to it",
            SlashCommand::UpdateNoriTv => "update Nori TV on a TV to the latest release",
        }
    }

    /// Command string without the leading '/'. Provided for compatibility with
    /// existing code that expects a method named `command()`.
    pub fn command(self) -> &'static str {
        self.into()
    }

    /// Whether this command can be run while a task is in progress.
    pub fn available_during_task(self) -> bool {
        match self {
            SlashCommand::Agent
            | SlashCommand::New
            | SlashCommand::Resume
            | SlashCommand::ResumeViewonly
            | SlashCommand::Init
            | SlashCommand::Compact
            | SlashCommand::Undo
            | SlashCommand::Model
            | SlashCommand::Config
            | SlashCommand::Approvals
            | SlashCommand::Vim
            | SlashCommand::Mcp
            | SlashCommand::Login
            | SlashCommand::Logout
            | SlashCommand::ApiKey
            | SlashCommand::SwitchSkillset
            | SlashCommand::Fork
            | SlashCommand::Close
            | SlashCommand::Worktree
            | SlashCommand::Browser
            | SlashCommand::InstallNoriTv
            | SlashCommand::UpdateNoriTv => false,
            SlashCommand::Browse
            | SlashCommand::Settings
            | SlashCommand::Sessions
            | SlashCommand::Delegate
            | SlashCommand::Diff
            | SlashCommand::Mention
            | SlashCommand::Status
            | SlashCommand::Context
            | SlashCommand::Memory
            | SlashCommand::FirstPrompt
            | SlashCommand::Goal
            | SlashCommand::Quit
            | SlashCommand::Exit
            | SlashCommand::Screen => true,
        }
    }

    /// Session-type scope of this command. LocalOnly commands are unavailable
    /// on cloud sessions; CloudOnly commands are unavailable elsewhere.
    /// `/quit` and `/exit` must stay Universal — they are never disabled.
    pub fn scope(self) -> CommandScope {
        match self {
            SlashCommand::Close => CommandScope::CloudOnly,
            SlashCommand::SwitchSkillset
            | SlashCommand::Browse
            | SlashCommand::Diff
            | SlashCommand::ApiKey
            | SlashCommand::Worktree
            | SlashCommand::Browser
            | SlashCommand::InstallNoriTv
            | SlashCommand::UpdateNoriTv => CommandScope::LocalOnly,
            SlashCommand::Agent
            | SlashCommand::Model
            | SlashCommand::Config
            | SlashCommand::Approvals
            | SlashCommand::Settings
            | SlashCommand::Vim
            | SlashCommand::Goal
            | SlashCommand::New
            | SlashCommand::Sessions
            | SlashCommand::Delegate
            | SlashCommand::Resume
            | SlashCommand::ResumeViewonly
            | SlashCommand::Init
            | SlashCommand::Compact
            | SlashCommand::Undo
            | SlashCommand::Mention
            | SlashCommand::Status
            | SlashCommand::Context
            | SlashCommand::Memory
            | SlashCommand::FirstPrompt
            | SlashCommand::Mcp
            | SlashCommand::Login
            | SlashCommand::Logout
            | SlashCommand::Quit
            | SlashCommand::Exit
            | SlashCommand::Fork
            | SlashCommand::Screen => CommandScope::Universal,
        }
    }

    fn is_visible(self) -> bool {
        match self {
            #[cfg(not(feature = "login"))]
            SlashCommand::Logout => false,
            SlashCommand::InstallNoriTv | SlashCommand::UpdateNoriTv => {
                nori_installed::nori_tv_offered()
            }
            _ => true,
        }
    }
}

/// Return all built-in commands in a Vec paired with their command string.
pub fn built_in_slash_commands() -> Vec<(&'static str, SlashCommand)> {
    SlashCommand::iter()
        .filter(|command| command.is_visible())
        .map(|c| (c.command(), c))
        .collect()
}

/// Other names builtins answer to when typed. The menu lists each builtin
/// once, under its own name.
const ALIASES: [(&str, SlashCommand); 1] = [("agents", SlashCommand::Agent)];

/// The visible builtin typed as `name`, by its own name or an alias.
pub fn builtin_named(name: &str) -> Option<SlashCommand> {
    built_in_slash_commands()
        .into_iter()
        .chain(ALIASES)
        .find(|(command_name, command)| *command_name == name && command.is_visible())
        .map(|(_, command)| command)
}

/// The aliases `command` answers to.
pub fn aliases_of(command: SlashCommand) -> impl Iterator<Item = &'static str> {
    ALIASES
        .into_iter()
        .filter(move |(_, aliased)| *aliased == command)
        .map(|(alias, _)| alias)
}

#[cfg(test)]
mod tests {
    #[test]
    fn descriptions_use_the_lowercase_nori_cli_wordmark() {
        for command in super::SlashCommand::iter() {
            assert!(
                !command.description().contains("Nori CLI"),
                "/{} description: {}",
                command.command(),
                command.description()
            );
        }
    }

    use super::*;

    #[test]
    #[cfg(not(feature = "login"))]
    fn logout_hidden_when_login_feature_disabled() {
        let commands = built_in_slash_commands();
        let has_logout = commands.iter().any(|(_, cmd)| *cmd == SlashCommand::Logout);
        assert!(
            !has_logout,
            "/logout should be hidden when login feature is disabled"
        );
    }

    #[test]
    #[cfg(feature = "login")]
    fn logout_visible_when_login_feature_enabled() {
        let commands = built_in_slash_commands();
        let has_logout = commands.iter().any(|(_, cmd)| *cmd == SlashCommand::Logout);
        assert!(
            has_logout,
            "/logout should be visible when login feature is enabled"
        );
    }

    #[test]
    fn nori_tv_commands_are_hidden_until_an_organization_offers_them() {
        for (name, command) in [
            ("install-nori-tv", SlashCommand::InstallNoriTv),
            ("update-nori-tv", SlashCommand::UpdateNoriTv),
        ] {
            assert_eq!(command.command(), name);
            assert_eq!(builtin_named(name), None);
            assert!(
                built_in_slash_commands()
                    .iter()
                    .all(|(_, visible)| *visible != command)
            );
            assert_eq!(command.scope(), CommandScope::LocalOnly);
            assert!(!command.available_during_task());
        }
    }

    #[test]
    fn login_visible_in_commands() {
        let commands = built_in_slash_commands();
        let has_login = commands.iter().any(|(_, cmd)| *cmd == SlashCommand::Login);
        assert!(has_login, "/login should be visible in commands list");
    }

    #[test]
    fn login_has_description() {
        let desc = SlashCommand::Login.description();
        assert!(!desc.is_empty(), "/login should have a description");
    }

    #[test]
    fn login_not_available_during_task() {
        assert!(
            !SlashCommand::Login.available_during_task(),
            "/login should not be available while task is running"
        );
    }

    #[test]
    fn config_visible_in_commands() {
        let commands = built_in_slash_commands();
        let has_config = commands.iter().any(|(_, cmd)| *cmd == SlashCommand::Config);
        assert!(has_config, "/config should be visible in commands list");
    }

    #[test]
    fn config_has_description() {
        let desc = SlashCommand::Config.description();
        assert!(!desc.is_empty(), "/config should have a description");
    }

    #[test]
    fn config_not_available_during_task() {
        assert!(
            !SlashCommand::Config.available_during_task(),
            "/config should not be available while task is running"
        );
    }

    #[test]
    fn settings_visible_in_commands() {
        let commands = built_in_slash_commands();
        let has_settings = commands
            .iter()
            .any(|(_, cmd)| *cmd == SlashCommand::Settings);
        assert!(has_settings, "/settings should be visible in commands list");
    }

    #[test]
    fn settings_has_description() {
        let desc = SlashCommand::Settings.description();
        assert!(!desc.is_empty(), "/settings should have a description");
    }

    #[test]
    fn thought_settings_available_during_task() {
        assert!(SlashCommand::Settings.available_during_task());
    }

    #[test]
    fn config_serializes_to_kebab_config() {
        assert_eq!(SlashCommand::Config.command(), "config");
    }

    #[test]
    fn settings_serializes_to_kebab_settings() {
        assert_eq!(SlashCommand::Settings.command(), "settings");
    }

    #[test]
    fn vim_command_is_available_as_a_settings_shortcut() {
        assert_eq!(SlashCommand::Vim.command(), "vim");
        assert!(
            built_in_slash_commands()
                .iter()
                .any(|(_, command)| *command == SlashCommand::Vim)
        );
        assert!(!SlashCommand::Vim.available_during_task());
        assert_eq!(SlashCommand::Vim.scope(), CommandScope::Universal);
    }

    #[test]
    fn legacy_session_config_string_is_not_a_command() {
        // Guards the rename: the live ACP picker is now `/config`, not `/session-config`.
        assert!("session-config".parse::<SlashCommand>().is_err());
    }

    #[test]
    fn first_prompt_visible_in_commands() {
        let commands = built_in_slash_commands();
        let has_first_prompt = commands
            .iter()
            .any(|(_, cmd)| *cmd == SlashCommand::FirstPrompt);
        assert!(
            has_first_prompt,
            "/first-prompt should be visible in commands list"
        );
    }

    #[test]
    fn first_prompt_has_description() {
        let desc = SlashCommand::FirstPrompt.description();
        assert!(!desc.is_empty(), "/first-prompt should have a description");
    }

    #[test]
    fn first_prompt_available_during_task() {
        assert!(
            SlashCommand::FirstPrompt.available_during_task(),
            "/first-prompt should be available while task is running"
        );
    }

    #[test]
    fn switch_skillset_visible_in_commands() {
        let commands = built_in_slash_commands();
        let has_switch_skillset = commands
            .iter()
            .any(|(_, cmd)| *cmd == SlashCommand::SwitchSkillset);
        assert!(
            has_switch_skillset,
            "/switch-skillset should be visible in commands list"
        );
    }

    #[test]
    fn switch_skillset_has_description() {
        let desc = SlashCommand::SwitchSkillset.description();
        assert!(
            !desc.is_empty(),
            "/switch-skillset should have a description"
        );
    }

    #[test]
    fn switch_skillset_not_available_during_task() {
        assert!(
            !SlashCommand::SwitchSkillset.available_during_task(),
            "/switch-skillset should not be available while task is running"
        );
    }

    #[test]
    fn resume_visible_in_commands() {
        let commands = built_in_slash_commands();
        let has_resume = commands.iter().any(|(_, cmd)| *cmd == SlashCommand::Resume);
        assert!(has_resume, "/resume should be visible in commands list");
    }

    #[test]
    fn resume_has_description() {
        let desc = SlashCommand::Resume.description();
        assert!(!desc.is_empty(), "/resume should have a description");
    }

    #[test]
    fn resume_not_available_during_task() {
        assert!(
            !SlashCommand::Resume.available_during_task(),
            "/resume should not be available while task is running"
        );
    }

    #[test]
    fn browse_visible_in_commands() {
        let commands = built_in_slash_commands();
        let has_browse = commands.iter().any(|(_, cmd)| *cmd == SlashCommand::Browse);
        assert!(has_browse, "/browse should be visible in commands list");
    }

    #[test]
    fn browse_has_description() {
        let desc = SlashCommand::Browse.description();
        assert!(!desc.is_empty(), "/browse should have a description");
    }

    #[test]
    fn browse_available_during_task() {
        assert!(
            SlashCommand::Browse.available_during_task(),
            "/browse should be available while task is running"
        );
    }

    #[test]
    fn legacy_debug_commands_are_not_exposed() {
        let commands = built_in_slash_commands();

        assert!(
            commands.iter().all(|(name, _)| *name != "rollout"),
            "/rollout should not be visible in commands list"
        );
        assert!(
            commands.iter().all(|(name, _)| *name != "test-approval"),
            "/test-approval should not be visible in commands list"
        );
        assert!(
            "rollout".parse::<SlashCommand>().is_err(),
            "/rollout should not parse as a slash command"
        );
        assert!(
            "test-approval".parse::<SlashCommand>().is_err(),
            "/test-approval should not parse as a slash command"
        );
    }

    #[test]
    fn browse_parses_from_string() {
        let cmd: SlashCommand = "browse".parse().expect("/browse should parse from string");
        assert_eq!(cmd, SlashCommand::Browse);
    }

    #[test]
    fn resume_parses_from_string() {
        let cmd: SlashCommand = "resume".parse().expect("/resume should parse from string");
        assert_eq!(cmd, SlashCommand::Resume);
    }

    #[test]
    fn mcp_not_available_during_task() {
        assert!(
            !SlashCommand::Mcp.available_during_task(),
            "/mcp should not be available while task is running"
        );
    }

    #[test]
    fn browser_parses_from_string() {
        let cmd: SlashCommand = "browser"
            .parse()
            .expect("/browser should parse from string");
        assert_eq!(cmd, SlashCommand::Browser);
    }

    #[test]
    fn browser_visible_in_commands() {
        let commands = built_in_slash_commands();
        let has_browser = commands
            .iter()
            .any(|(_, cmd)| *cmd == SlashCommand::Browser);
        assert!(has_browser, "/browser should be visible in commands list");
    }

    #[test]
    fn browser_not_available_during_task() {
        assert!(
            !SlashCommand::Browser.available_during_task(),
            "/browser should not be available while task is running"
        );
    }
}
